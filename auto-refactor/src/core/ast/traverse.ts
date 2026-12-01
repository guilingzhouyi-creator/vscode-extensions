/**
 * Module: Core Engine — Multiplexed AST Traversal and Projection Routing
 * File Path: src/core/ast/traverse.ts
 * Architecture Role: language-agnostic orchestration layer between adapters/projectors and
 *   streaming analyzers; owns the one shared descent and the lazy-projection fast-path gate.
 * Dependencies & Triggers: imports AnalyzerContext/Issue/FileMetric from ./types and NodeKind/
 *   NormalizedNode/LanguageAdapter/NodeProjector/ProjectionPolicy from ./multilang; called per
 *   file by analyzer.ts/worker.ts, keyed by cacheKey.ts, and reused by complexity/constants/
 *   governance/largeFile legacy analyze paths.
 * Responsibilities: runStreaming dispatches visit/finalize and isolates analyzer errors;
 *   FileMetricCollector derives line/nesting/function/top-level/export counts;
 *   runStreamingProjected mirrors the contract over NodeProjector; FAST_PATH_ANALYZERS,
 *   fastPathEnabled, getPolicyFromAnalyzers, and tryCreateProjector build the lazy path; both entry
 *   points prune out-of-window subtrees through sparse-ast-hopper when a line span is supplied.
 * Exit Semantics & Design Rationale: analyzer exceptions become one core:analyzer-error issue
 *   (error severity only under failOnAnalyzerError) instead of aborting the scan;
 *   tryCreateProjector returns null on an ineligible gate or projector failure so the caller
 *   falls back to materialized traversal. One descent replaces N re-walks, inlined scope
 *   frames avoid per-node allocation, and staying TypeScript-free preserves oxc byte parity.
 *   Subtree pruning is limited to nodes whose whole extent lies outside the audited span, so a
 *   pruned branch can never have carried an in-window finding.
 */

import type { AnalyzerContext, Issue, FileMetric } from '../types';
import type { NormalizedNode, LanguageAdapter, NodeProjector, ProjectionPolicy } from './multilang';
import { NodeKind, OTHER_PLACEHOLDER } from './multilang';
import {
    BUILTIN_ANALYZERS,
    ANALYZER_COMPLEXITY,
    ANALYZER_CONSTANTS,
    ANALYZER_GOVERNANCE,
    ANALYZER_LARGE_FILE,
    ANALYZER_SIMPLIFY,
} from '../constants/rule-codes';
import { computeEffectiveCodeDensity } from '../scoring/effective-density';
import type { SparseHopperStats } from './sparse-ast-hopper';
import {
    createSparseHopperStats,
    isSubtreePrunable,
    shouldDispatchNode,
} from './sparse-ast-hopper';

const SEVERITY_ERROR = 'error';
const SEVERITY_INFO = 'info';
const RULE_ANALYZER_ERROR = 'analyzer-error';

/**
 * Signature for streaming visit and leave AST hooks.
 */
export type StreamingVisitHook = (
    node: NormalizedNode,
    ctx: AnalyzerContext,
    parent: NormalizedNode | undefined,
    grandparent: NormalizedNode | undefined,
    depth: number,
    className: string | null,
    binding: string | null,
) => void;

/** An analyzer + its per-file merged context, participating in the shared pass. */
export interface StreamingEntry {
    analyzer: {
        name: string;
        visit?: StreamingVisitHook;
        /** Optional NodeKind allow-list restricting `visit` dispatch for O(1) bucket routing. */
        readonly visitKinds?: readonly NodeKind[];
        /**
         * When true, dispatch `visit` when `node.functionLike` is true (or `visitKinds` matches).
         */
        readonly visitFunctionLikeOnly?: boolean;
        /** When true, skip `visit` on `OTHER_PLACEHOLDER` nodes. */
        readonly skipOtherPlaceholder?: boolean;
        /**
         * Post-order hook: called after recursing into children (reverse order of visit).
         * Optional — analyzers that don't need post-order traversal skip it (zero overhead).
         */
        leave?: StreamingVisitHook;
        finalize?(ctx: AnalyzerContext): Issue[];
        /** When true, the analyzer is exempt from window-based pruning and observes all nodes. */
        exemptFromPruning?: boolean;
    };
    ctx: AnalyzerContext;
    /** Optional entry-level exemption flag from window-based pruning. */
    exemptFromPruning?: boolean;
}

/** `typeof` tag detecting analyzer visit()/finalize() methods on entries/projections. */
const TYPEOF_FUNCTION = 'function';

/**
 * Narrow an optional hook to its callable type. Control-flow analysis only narrows a direct
 * `typeof x === 'function'` comparison, so the named tag above needs this explicit predicate.
 */
function isCallable<T extends (...args: never[]) => unknown>(
    candidateFn: T | undefined,
): candidateFn is T {
    return typeof candidateFn === TYPEOF_FUNCTION;
}

function resolveChildScopeName(node: NormalizedNode, className: string | null): string | null {
    return node.isClassDefining ? (node.name ?? className) : className;
}

function resolveChildScopeBinding(node: NormalizedNode, binding: string | null): string | null {
    if (node.isClassDefining || node.functionLike) {
        return null;
    }
    return node.introducesBinding ? (node.bindingName ?? binding) : binding;
}

type NodeHookFn = NonNullable<StreamingEntry['analyzer']['visit']>;
type ErrorReporter = (analyzerName: string, err: unknown, ctx: AnalyzerContext) => void;

interface ActiveHook {
    fn: NodeHookFn;
    target: StreamingEntry['analyzer'];
    ctx: AnalyzerContext;
    name: string;
    visitKinds?: readonly NodeKind[];
    wantsFunctionLike: boolean;
    skipPlaceholder: boolean;
}

interface CompiledDispatchGroup {
    readonly allEmpty: boolean;
    readonly wildcard: readonly ActiveHook[];
    readonly wildcardNonPlaceholder: readonly ActiveHook[];
    readonly wildcardPlusFn: readonly ActiveHook[];
    readonly forNonFnKind: Record<string, readonly ActiveHook[]>;
    readonly forFnKind: Record<string, readonly ActiveHook[]>;
}

/** Mutable traversal scope reused per file pass to avoid per-node allocations. */
interface MutableTraversalScope {
    depth: number;
    className: string | null;
    binding: string | null;
    parent: NormalizedNode | undefined;
    grandparent: NormalizedNode | undefined;
}

type TraversalScope = MutableTraversalScope;

interface TraversalDispatchContext {
    readonly active: CompiledDispatchGroup;
    readonly exempt: CompiledDispatchGroup;
    readonly pushError: ErrorReporter;
}

const EMPTY_HOOKS: readonly ActiveHook[] = [];
const ALL_NODE_KINDS: readonly NodeKind[] = Object.values(NodeKind);

function buildActiveHook(entry: StreamingEntry, hookFn: NodeHookFn, isVisit: boolean): ActiveHook {
    const analyzer = entry.analyzer;
    return {
        fn: hookFn,
        target: analyzer,
        ctx: entry.ctx,
        name: analyzer.name,
        visitKinds: isVisit ? analyzer.visitKinds : undefined,
        wantsFunctionLike: isVisit && Boolean(analyzer.visitFunctionLikeOnly),
        skipPlaceholder:
            isVisit &&
            Boolean(
                analyzer.skipOtherPlaceholder ||
                    analyzer.visitFunctionLikeOnly ||
                    (analyzer.visitKinds && analyzer.visitKinds.length > 0),
            ),
    };
}

function hookMatchesBucket(hook: ActiveHook, kind: NodeKind, isFnLike: boolean): boolean {
    const hasFilter = Boolean(
        hook.wantsFunctionLike || (hook.visitKinds && hook.visitKinds.length > 0),
    );
    if (!hasFilter) return true;
    if (isFnLike && hook.wantsFunctionLike) return true;
    if (hook.visitKinds) {
        for (let i = 0; i < hook.visitKinds.length; i++) {
            if (hook.visitKinds[i] === kind) return true;
        }
    }
    return false;
}

function compileDispatchGroup(hooks: readonly ActiveHook[]): CompiledDispatchGroup {
    if (hooks.length === 0) {
        return {
            allEmpty: true,
            wildcard: EMPTY_HOOKS,
            wildcardNonPlaceholder: EMPTY_HOOKS,
            wildcardPlusFn: EMPTY_HOOKS,
            forNonFnKind: Object.create(null) as Record<string, readonly ActiveHook[]>,
            forFnKind: Object.create(null) as Record<string, readonly ActiveHook[]>,
        };
    }
    const wildcard: ActiveHook[] = [];
    const wildcardNonPlaceholder: ActiveHook[] = [];
    const wildcardPlusFn: ActiveHook[] = [];
    for (let i = 0; i < hooks.length; i++) {
        const h = hooks[i];
        const hasFilter = Boolean(h.wantsFunctionLike || (h.visitKinds && h.visitKinds.length > 0));
        if (!hasFilter) {
            if (h.skipPlaceholder) {
                wildcardNonPlaceholder.push(h);
            } else {
                wildcard.push(h);
                wildcardNonPlaceholder.push(h);
            }
            wildcardPlusFn.push(h);
        } else if (h.wantsFunctionLike) {
            wildcardPlusFn.push(h);
        }
    }
    const forNonFnKind = Object.create(null) as Record<string, readonly ActiveHook[]>;
    const forFnKind = Object.create(null) as Record<string, readonly ActiveHook[]>;
    for (let k = 0; k < ALL_NODE_KINDS.length; k++) {
        const kind = ALL_NODE_KINDS[k];
        const nonFn: ActiveHook[] = [];
        const fn: ActiveHook[] = [];
        for (let i = 0; i < hooks.length; i++) {
            const h = hooks[i];
            if (hookMatchesBucket(h, kind, false)) nonFn.push(h);
            if (hookMatchesBucket(h, kind, true)) fn.push(h);
        }
        forNonFnKind[kind] = nonFn;
        forFnKind[kind] = fn;
    }
    return {
        allEmpty: false,
        wildcard,
        wildcardNonPlaceholder,
        wildcardPlusFn,
        forNonFnKind,
        forFnKind,
    };
}

function selectHooks(group: CompiledDispatchGroup, node: NormalizedNode): readonly ActiveHook[] {
    if (node === OTHER_PLACEHOLDER) return group.wildcard;
    if (node.kind === NodeKind.Other && !node.functionLike) return group.wildcardNonPlaceholder;
    if (node.functionLike) return group.forFnKind[node.kind] ?? group.wildcardPlusFn;
    return group.forNonFnKind[node.kind] ?? group.wildcardNonPlaceholder;
}

function dispatchHooks(
    active: readonly ActiveHook[],
    node: NormalizedNode,
    scope: TraversalScope,
    pushError: ErrorReporter,
): void {
    for (let i = 0; i < active.length; i++) {
        const hook = active[i];
        try {
            hook.fn.call(
                hook.target,
                node,
                hook.ctx,
                scope.parent,
                scope.grandparent,
                scope.depth,
                scope.className,
                scope.binding,
            );
        } catch (error) {
            pushError(hook.name, error, hook.ctx);
        }
    }
}

function dispatchNodeHooks(
    dispatchCtx: TraversalDispatchContext,
    node: NormalizedNode,
    scope: TraversalScope,
    shouldDispatch: boolean,
): void {
    if (shouldDispatch && !dispatchCtx.active.allEmpty) {
        const hooks = selectHooks(dispatchCtx.active, node);
        if (hooks.length > 0) {
            dispatchHooks(hooks, node, scope, dispatchCtx.pushError);
        }
    }
    if (!dispatchCtx.exempt.allEmpty) {
        const exemptHooks = selectHooks(dispatchCtx.exempt, node);
        if (exemptHooks.length > 0) {
            dispatchHooks(exemptHooks, node, scope, dispatchCtx.pushError);
        }
    }
}

function advanceScope(scope: MutableTraversalScope, node: NormalizedNode): void {
    const prevParent = scope.parent;
    scope.depth += node.increasesNesting ? 1 : 0;
    scope.className = resolveChildScopeName(node, scope.className);
    scope.binding = resolveChildScopeBinding(node, scope.binding);
    scope.parent = node;
    scope.grandparent = prevParent;
}

/**
 * Partition and compile streaming visit hooks into O(1) NodeKind buckets.
 *
 * @param entries - Analyzer plus context entries participating in this pass.
 * @returns Compiled active and exempt visit hook groups.
 */
function collectVisitHooks(entries: readonly StreamingEntry[]): {
    active: CompiledDispatchGroup;
    exempt: CompiledDispatchGroup;
} {
    const active: ActiveHook[] = [];
    const exempt: ActiveHook[] = [];
    for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        if (!isCallable(entry.analyzer.visit)) continue;
        const hook = buildActiveHook(entry, entry.analyzer.visit, true);
        if (entry.exemptFromPruning || entry.analyzer.exemptFromPruning) {
            exempt.push(hook);
        } else {
            active.push(hook);
        }
    }
    return {
        active: compileDispatchGroup(active),
        exempt: compileDispatchGroup(exempt),
    };
}

/**
 * Partition and compile streaming leave hooks in reverse array order.
 *
 * @param entries - Analyzer plus context entries participating in this pass.
 * @returns Compiled active and exempt leave hook groups.
 */
function collectLeaveHooks(entries: readonly StreamingEntry[]): {
    active: CompiledDispatchGroup;
    exempt: CompiledDispatchGroup;
} {
    const active: ActiveHook[] = [];
    const exempt: ActiveHook[] = [];
    for (let i = entries.length - 1; i >= 0; i--) {
        const entry = entries[i];
        if (!isCallable(entry.analyzer.leave)) continue;
        const hook = buildActiveHook(entry, entry.analyzer.leave, false);
        if (entry.exemptFromPruning || entry.analyzer.exemptFromPruning) {
            exempt.push(hook);
        } else {
            active.push(hook);
        }
    }
    return {
        active: compileDispatchGroup(active),
        exempt: compileDispatchGroup(exempt),
    };
}

/**
 * Invoke finalize on each participating analyzer, accumulating issues and capturing exceptions.
 *
 * @param entries - Participating streaming entries.
 * @param issues - Target issues array.
 * @param pushError - Sink for analyzer exceptions.
 */
function finalizeStreamingEntries(
    entries: readonly StreamingEntry[],
    issues: Issue[],
    pushError: ErrorReporter,
): void {
    for (const entry of entries) {
        if (!isCallable(entry.analyzer.finalize)) continue;
        try {
            issues.push(...entry.analyzer.finalize(entry.ctx));
        } catch (error) {
            pushError(entry.analyzer.name, error, entry.ctx);
        }
    }
}

/**
 * Create a single analyzer error issue when a visit or finalize hook throws.
 *
 * @param name - Analyzer name.
 * @param error - Caught exception.
 * @param ctx - Active analyzer context.
 * @returns Diagnostic Issue record.
 */
function createAnalyzerErrorIssue(name: string, error: unknown, ctx: AnalyzerContext): Issue {
    const sev = ctx.config.failOnAnalyzerError ? SEVERITY_ERROR : SEVERITY_INFO;
    return {
        id: `core:analyzer-error:${ctx.filePath}:1`,
        analyzer: name,
        rule: RULE_ANALYZER_ERROR,
        severity: sev,
        message: `Analyzer "${name}" threw: ${(error as Error).message}`,
        location: {
            file: ctx.filePath,
            start: { line: 1, column: 1 },
            end: { line: 1, column: 1 },
        },
        detail: { error: String(error) },
    };
}

/** Options for configuring the streaming AST traversal pass. */
export interface RunStreamingOptions {
    readonly lineBounds?: readonly [number, number];
    readonly hopperStats?: SparseHopperStats;
}

/**
 * Run the single shared traversal over the normalized tree, dispatching to each entry's
 * `visit` (per node) and `finalize` (once). Analyzers without `visit`/`finalize` are skipped
 * (they are handled by the legacy `analyze` path elsewhere). Per-analyzer errors during
 * `visit`/`finalize` become a single `core:analyzer-error` Issue per analyzer.
 *
 * When `lineBounds` is supplied the sparse hopper prunes every subtree whose complete extent sits
 * outside the window: such a subtree cannot contain a finding inside the audited span, so skipping
 * it removes work without removing evidence. Nodes without materialized positions are never
 * pruned, and nodes that merely wrap the window are still dispatched so scope context survives.
 * @param adapter - Language adapter supplying `children()` over the normalized tree.
 * @param root - Normalized SourceFile root; its children are visited but the root itself is
 *   not dispatched.
 * @param entries - Analyzer plus merged-context pairs participating in this pass, dispatched
 *   in array order.
 * @param options - Optional 1-based [first, last] audited span or structured traversal options.
 * @returns Issues emitted by each analyzer's `finalize`, plus at most one analyzer-error issue
 *   per analyzer that threw during `visit` or `finalize`; direct `visit` output is discarded.
 */
export function runStreaming(
    adapter: LanguageAdapter,
    root: NormalizedNode,
    entries: StreamingEntry[],
    options?: readonly [number, number] | RunStreamingOptions,
): Issue[] {
    const issues: Issue[] = [];
    const errored = new Set<string>();
    const isOptionsObject = Boolean(options && !Array.isArray(options));
    const structuredOpts = isOptionsObject ? (options as RunStreamingOptions) : undefined;
    const lineBounds = Array.isArray(options) ? options : structuredOpts?.lineBounds;
    const stats = structuredOpts?.hopperStats ?? createSparseHopperStats();
    const window = lineBounds ? { startLine: lineBounds[0], endLine: lineBounds[1] } : undefined;

    const { active: activeVisits, exempt: exemptVisits } = collectVisitHooks(entries);
    const { active: activeLeaves, exempt: exemptLeaves } = collectLeaveHooks(entries);

    const pushError = (name: string, error: unknown, ctx: AnalyzerContext) => {
        if (errored.has(name)) return;
        errored.add(name);
        issues.push(createAnalyzerErrorIssue(name, error, ctx));
    };

    const visitDispatch: TraversalDispatchContext = {
        active: activeVisits,
        exempt: exemptVisits,
        pushError,
    };
    const leaveDispatch: TraversalDispatchContext = {
        active: activeLeaves,
        exempt: exemptLeaves,
        pushError,
    };
    const hasWindow = window !== undefined;
    const hasExemptVisits = !exemptVisits.allEmpty;
    const hasLeaves = !activeLeaves.allEmpty || !exemptLeaves.allEmpty;
    const scope: MutableTraversalScope = {
        depth: 0,
        className: null,
        binding: null,
        parent: root,
        grandparent: undefined,
    };

    const visitNode = (node: NormalizedNode): void => {
        const prunable = hasWindow && isSubtreePrunable(node, window);
        if (prunable) {
            stats.pruned += 1;
            if (!hasExemptVisits) return;
        }

        const shouldDispatch = !prunable && (!hasWindow || shouldDispatchNode(node, window));
        if (shouldDispatch) {
            stats.visited += 1;
        }

        dispatchNodeHooks(visitDispatch, node, scope, shouldDispatch);

        const prevDepth = scope.depth;
        const prevClass = scope.className;
        const prevBinding = scope.binding;
        const prevParent = scope.parent;
        const prevGrandparent = scope.grandparent;
        advanceScope(scope, node);

        for (const childNode of adapter.children(node)) {
            visitNode(childNode);
        }

        scope.depth = prevDepth;
        scope.className = prevClass;
        scope.binding = prevBinding;
        scope.parent = prevParent;
        scope.grandparent = prevGrandparent;

        if (hasLeaves) {
            dispatchNodeHooks(leaveDispatch, node, scope, shouldDispatch);
        }
    };

    for (const childNode of adapter.children(root)) {
        visitNode(childNode);
    }

    finalizeStreamingEntries(entries, issues, pushError);
    return issues;
}

/**
 * Structural-metric collector that runs inside the shared pass and produces the per-file
 * `FileMetric`. Top-level detection uses the adapter-precomputed `node.topLevel` flag plus the
 * threaded `parent` (kind === SourceFile), so no explicit source-file reference is needed.
 */
export class FileMetricCollector {
    name = '__metric__' as const;
    exemptFromPruning = true;
    functions = 0;
    maxNesting = 0;
    topLevelDeclarations = 0;
    exportedSymbols = 0;
    metric: FileMetric | null = null;

    visit(
        node: NormalizedNode,
        _ctx: AnalyzerContext,
        parent?: NormalizedNode,
        _grandparent?: NormalizedNode,
        depth?: number,
        _className?: string | null,
        _binding?: string | null,
    ): void {
        const currentDepth = depth ?? 0;
        if (node.functionLike) this.functions++;
        if (currentDepth > this.maxNesting) this.maxNesting = currentDepth;
        if (parent && parent.kind === NodeKind.SourceFile && node.topLevel) {
            this.topLevelDeclarations++;
            if (node.exported) this.exportedSymbols++;
        }
    }

    finalize(ctx: AnalyzerContext): Issue[] {
        // The engine precomputes line stats once per file (ctx.lineStats); fall back to
        // the old split-based counting only for contexts built outside the pipeline (direct
        // `analyze()` calls), keeping the produced values byte-identical either way.
        let lines: number;
        let nonBlankLines: number;
        if (ctx.lineStats) {
            lines = ctx.lineStats.lines;
            nonBlankLines = ctx.lineStats.nonBlankLines;
        } else {
            lines = 0;
            nonBlankLines = 0;
            for (const lineText of ctx.content.split(/\r\n|\n/)) {
                lines++;
                if (lineText.trim().length > 0) nonBlankLines++;
            }
        }
        const density = ctx.content ? computeEffectiveCodeDensity(ctx.content) : null;
        this.metric = {
            file: ctx.filePath,
            lines,
            nonBlankLines,
            functions: this.functions,
            maxNestingDepth: this.maxNesting,
            topLevelDeclarations: this.topLevelDeclarations,
            exportedSymbols: this.exportedSymbols,
            effectiveDensity: density ? density.effectiveDensity : undefined,
            tspr: density?.tspr,
            por: density?.por,
            columnDensity: density?.columnDensity,
            compositeDensity: density?.compositeDensity,
            tokensPerEloc: density?.tokensPerEloc,
        };
        return [];
    }
}

// ---------------------------------------------------------------------------
// Lazy-projection fast path (see docs/02-parsers-and-ast/03-lazy-projection.md §2.3, §2.6).
// traverse.ts stays ts-free: it drives the projector through the language-agnostic
// NodeProjector interface only, so the oxc worker's lazy-typescript benefit is preserved.
// ---------------------------------------------------------------------------

/**
 * Resolve the effective caller identifier when descending into a child scope.
 *
 * @param node - Normalized node whose scope is being entered.
 * @param fallbackCaller - Current enclosing caller if the node does not establish a function scope.
 * @returns Updated function name or fallback.
 */
function resolveChildCaller(node: NormalizedNode, fallbackCaller: string | null): string | null {
    if (node.functionLike && typeof node.name === 'string') {
        return node.name;
    }
    return fallbackCaller;
}

/**
 * Run the shared traversal over a LAZY projection source (no materialized normalized tree).
 *
 * Mirrors `runStreaming` exactly: identical visit dispatch (per analyzer, errors become a
 * single core:analyzer-error Issue), identical threaded scope derivation
 * (isClassDefining/functionLike/introducesBinding → className/binding) and identical
 * finalize phase. The ONLY difference is the descent source:
 *   - runStreaming:        adapter.children(normalizedNode)   (materialized children arrays)
 *   - runStreamingProjected: projector.forEachChild(raw)      (raw-driven lazy/subtree descent)
 *
 * Contract (docs/02-parsers-and-ast/03-lazy-projection.md §2.3):
 *   - `projector.project(raw, parentRaw, grandparentRaw)` is called ONCE per visit and may
 *     return the shared OTHER_PLACEHOLDER singleton (or, in Mode B, a cached subtree node).
 *   - `projector.forEachChild(raw)` yields raw children in materialized order with the same
 *     skip rules; for Mode B function-like nodes it yields the subtree's raw children, so the
 *     engine's visit and complexity's re-walk share the SAME projected objects.
 *   - The root raw node is projected once (real SourceFile projection) and handed to
 *     top-level children as `parent` — L/M detect top-level via parent.kind === SourceFile.
 *
 * Any projector exception propagates to the caller, which falls back to parse()+runStreaming()
 * (never crashes — the routing gate in analyzer.ts/worker.ts owns that fallback).
 * @param projector - Lazy projection source built by `tryCreateProjector`; supplies `root`,
 *   `project` and `forEachChild` for raw-driven descent.
 * @param entries - Analyzer plus merged-context pairs participating in this pass, dispatched
 *   in array order.
 * @param onNode - Optional index observer receiving each visited node and its enclosing names.
 * @param lineBounds - Optional 1-based [first, last] audited span enabling subtree pruning.
 * @param hopperStats - Optional counters receiving visited/pruned node totals for this pass.
 * @returns Issues emitted by each analyzer's `finalize`, plus at most one analyzer-error issue
 *   per analyzer that threw during `visit` or `finalize`; projector exceptions propagate to
 *   the caller so it can fall back to the materialized path.
 */
export function runStreamingProjected(
    projector: NodeProjector,
    entries: StreamingEntry[],
    onNode?: (node: NormalizedNode, caller: string | null, symbol: string | null) => void,
    lineBounds?: readonly [number, number],
    hopperStats?: SparseHopperStats,
): Issue[] {
    const issues: Issue[] = [];
    const errored = new Set<string>();
    const stats = hopperStats ?? createSparseHopperStats();
    const window = lineBounds ? { startLine: lineBounds[0], endLine: lineBounds[1] } : undefined;

    const { active: activeVisits, exempt: exemptVisits } = collectVisitHooks(entries);
    const { active: activeLeaves, exempt: exemptLeaves } = collectLeaveHooks(entries);

    const pushError = (name: string, error: unknown, ctx: AnalyzerContext) => {
        if (errored.has(name)) return;
        errored.add(name);
        issues.push(createAnalyzerErrorIssue(name, error, ctx));
    };

    const visitDispatch: TraversalDispatchContext = {
        active: activeVisits,
        exempt: exemptVisits,
        pushError,
    };
    const leaveDispatch: TraversalDispatchContext = {
        active: activeLeaves,
        exempt: exemptLeaves,
        pushError,
    };
    const rootRaw = projector.root;
    // The root is never dispatched to visits; project it once so top-level children receive a
    // REAL SourceFile projection as `parent` (L/M top-level detection) and as ctx.root.
    const rootProj = projector.project(rootRaw, undefined, undefined);
    const hasWindow = window !== undefined;
    const hasExemptVisits = !exemptVisits.allEmpty;
    const hasLeaves = !activeLeaves.allEmpty || !exemptLeaves.allEmpty;
    const scope: MutableTraversalScope = {
        depth: 0,
        className: null,
        binding: null,
        parent: rootProj,
        grandparent: undefined,
    };

    const visitRaw = (
        raw: unknown,
        parentRaw: unknown | undefined,
        grandparentRaw: unknown | undefined,
        caller: string | null,
        symbol: string | null,
    ): void => {
        const node = projector.project(raw, parentRaw, grandparentRaw);
        const prunable = hasWindow && isSubtreePrunable(node, window);
        if (prunable) {
            stats.pruned += 1;
            if (!hasExemptVisits) return;
        }

        const shouldDispatch = !prunable && (!hasWindow || shouldDispatchNode(node, window));
        if (shouldDispatch) {
            stats.visited += 1;
        }

        if (onNode && (shouldDispatch || hasExemptVisits)) {
            onNode(node, caller, symbol);
        }

        dispatchNodeHooks(visitDispatch, node, scope, shouldDispatch);

        const prevDepth = scope.depth;
        const prevClass = scope.className;
        const prevBinding = scope.binding;
        const prevParent = scope.parent;
        const prevGrandparent = scope.grandparent;
        advanceScope(scope, node);
        const childCaller = resolveChildCaller(node, caller);
        const childSymbol = symbol ?? (node.name || null);

        for (const childRaw of projector.forEachChild(raw)) {
            visitRaw(childRaw, raw, parentRaw, childCaller, childSymbol);
        }

        scope.depth = prevDepth;
        scope.className = prevClass;
        scope.binding = prevBinding;
        scope.parent = prevParent;
        scope.grandparent = prevGrandparent;

        if (hasLeaves) {
            dispatchNodeHooks(leaveDispatch, node, scope, shouldDispatch);
        }
    };

    for (const childRaw of projector.forEachChild(rootRaw)) {
        visitRaw(childRaw, rootRaw, undefined, null, null);
    }

    finalizeStreamingEntries(entries, issues, pushError);
    return issues;
}

/**
 * Built-in streaming analyzers eligible for the lazy-projection fast path
 * (docs/02-parsers-and-ast/03-lazy-projection.md §2.6). Derived from `BUILTIN_ANALYZERS` so
 * every active built-in streaming analyzer supporting `NodeProjector` is included without
 * phantom IDs, while custom/legacy analyzers force the materialized path.
 */
export const FAST_PATH_ANALYZERS: Set<string> = new Set(BUILTIN_ANALYZERS);

/**
 * AR_FASTPATH gate (docs/02-parsers-and-ast/03-lazy-projection.md §2.6; enabled by default).
 * The lazy-projection fast path is the DEFAULT; `AR_FASTPATH=0` remains the explicit
 * safety-valve / A-B-baseline switch back to the materialized path.
 *
 * @returns True unless AR_FASTPATH is exactly the string '0'; an unset or any other value
 *   keeps the lazy-projection fast path enabled.
 */
export function fastPathEnabled(): boolean {
    return process.env.AR_FASTPATH !== '0';
}

/**
 * Derive the projection policy from the ENABLED streaming analyzer names
 * (docs/02-parsers-and-ast/03-lazy-projection.md §2.2 consumption matrix). FileMetricCollector
 * always runs, so topLevel/exported are unconditionally projected by the adapters.
 * @param names - Enabled streaming analyzer names; membership decides which optional
 *   projection flags are requested.
 * @param needSymbols - Request declaration names/positions and call names for symbol indexing
 *   (defaults to true for backward compatibility).
 * @returns A ProjectionPolicy whose flags are the union of the requirements of the named
 *   analyzers: complexity needs complexity/name/position data, constants needs literals and
 *   positions, and large-file needs names only.
 */
export function getPolicyFromAnalyzers(names: string[], needSymbols = true): ProjectionPolicy {
    const set = new Set(names);
    const needComplexity =
        set.has(ANALYZER_COMPLEXITY) || set.has(ANALYZER_SIMPLIFY) || set.has(ANALYZER_GOVERNANCE);
    const needLiterals = set.has(ANALYZER_CONSTANTS);
    const needNames = needComplexity || set.has(ANALYZER_LARGE_FILE);
    const needPositions = needComplexity || needLiterals;
    return { needComplexity, needLiterals, needNames, needPositions, needSymbols };
}

/**
 * Routing gate: build the lazy-projection source for one file, or null when the fast path
 * cannot apply (gate off, ineligible analyzers, adapter without project(), or any projector
 * creation failure → caller falls back to the materialized path).
 * @param adapter - Language adapter that may implement `project()`; adapters without it force
 *   the materialized path.
 * @param content - Full UTF-16 source text to parse lazily.
 * @param filePath - File path passed to the adapter for parser/diagnostic context.
 * @param rest - Tuple carrying streaming analyzer names, legacy count, and optional needSymbols.
 * @returns A projector bound to the content, or null when the gate rejects the file or
 *   `adapter.project` throws; null means the caller must parse and run the materialized path.
 */
export function tryCreateProjector(
    adapter: LanguageAdapter,
    content: string,
    filePath: string,
    ...rest: [streamingNames: string[], legacyCount: number, needSymbols?: boolean]
): NodeProjector | null {
    const [streamingNames, legacyCount, needSymbols = true] = rest;
    if (legacyCount > 0) return null;
    if (streamingNames.some((analyzerName) => !FAST_PATH_ANALYZERS.has(analyzerName))) return null;
    if (!fastPathEnabled()) return null;
    if (!isCallable(adapter.project)) return null;
    try {
        const policy = getPolicyFromAnalyzers(streamingNames, needSymbols);
        return adapter.project(content, filePath, policy);
    } catch {
        return null;
    }
}
