/**
 * Module: Core Engine — Per-File Analyzer Runner
 * File Path: src/core/scanner/analyzer-runner.ts
 * Architecture Role: Single-source per-file parse + analyzer execution stage shared by in-process
 *   scans and worker threads.
 * Dependencies & Triggers: ../adapters, ../languageSupport, ../multilang, ../traverse,
 *   ../dependencyGraph, ../intelligence/symbolIndex, ../intelligence/literalIndex,
 *   ../../utils/linestats; invoked by Scanner.runAnalyzers and worker.ts for every file.
 * Responsibilities: Partition the resolved plan into streaming and batch analyzers, prepare the
 *   lazy projector or the materialized AST, build per-file analyzer contexts, run the shared
 *   traversal with a materialized fallback, run batch analyzers, and seed the dependency,
 *   symbol, and literal stores.
 * Exit Semantics & Design Rationale: Projector failures degrade to the materialized path (same
 *   output, only a performance regression) and analyzer errors become issues instead of aborting
 *   the scan; index seeding stays best-effort so it does not abort a scan.
 */

import type * as ts from 'typescript';
import type { Analyzer, AnalyzerContext, FileMetric, Issue, ScanConfig } from '../types';
import type { ResolvedAnalyzer } from '../analyzer-registry';
import type { IncrementalFileState } from '../diff/incremental-state';
import type { Logger } from '../logger';
import type { ModuleDependencyGraph, ModuleGraphFileSummary } from '../dependency-graph';
import { extractModuleGraphSummary } from '../dependency-graph';
import type { SymbolIndex, SymbolDefinition, SymbolReference } from '../intelligence/symbol-index';
import { collectSymbols } from '../intelligence/symbol-index';
import { LiteralIndex, type LiteralOccurrence } from '../intelligence/literal-index';
import type { LoopSite } from '../intelligence/semantic-complexity';
import {
    NodeKind,
    OTHER_PLACEHOLDER,
    type LanguageAdapter,
    type NodeProjector,
    type NormalizedAst,
    type NormalizedNode,
} from '../ast/multilang';
import { adapterFor, hasAdapterFor } from '../ast/adapters';
import { FileExecutionObserver, type FileExecutionObservation } from '../review/analyzer-execution';
import { unsupportedLanguageDiagnostic } from '../ast/language-support';
import {
    getLanguageIdFromPath,
    getMaskedSource,
    computeLineFeatureTape,
    type MaskedSource,
    type LineFeatureTape,
} from '../policy/source-mask';
import type { StreamingEntry } from '../ast/traverse';
import {
    FileMetricCollector,
    runStreaming,
    runStreamingProjected,
    tryCreateProjector,
} from '../ast/traverse';
import { materializeSourceFile, runBatchPhase } from './batch-analyzer-runner';
import { evaluateFilePreflightWithStats, isFileAnalyzerActive } from './file-preflight-gate';

/** `typeof` tag for callable visit/finalize analyzer methods (streaming vs batch). */
const TYPEOF_FUNCTION = 'function';

export type { FileContextBase, ParseState, StreamingOutcome };

/** Minimal logger surface required by per-file runner stages. */
export type RunnerLogger = Pick<Logger, 'warn' | 'error'>;

/**
 * Host surface the runner needs from the Scanner or worker isolate: the resolved plan plus the
 * cross-file stores it seeds while the file content is in hand.
 *
 * The stores are passed in rather than imported so this stage stays free of the concrete
 * Scanner class and of any import cycle back into analyzer.ts.
 */
export interface AnalyzerHost {
    config: ScanConfig;
    plan: ResolvedAnalyzer[];
    /** Record actual calls only when explicitly requested by a review consumer. */
    observeExecution?: boolean;
    logger: RunnerLogger;
    /** Import graph seeded on the in-process path; null when graph seeding is disabled. */
    graph: ModuleDependencyGraph | null;
    symbolIndex: SymbolIndex | null;
    literalIndex: LiteralIndex | null;
    /** When true, omits symbol projection and collection for scans without a symbol index. */
    skipSymbolIndexing?: boolean;
    /** Optional fail-closed guard override; defaults to `unsupportedLanguageDiagnostic`. */
    unsupportedLanguageGuard?: (filePath: string, cfg: ScanConfig) => Issue | null;
}

/** Streaming/batch split of the resolved plan for one file. */
interface PlanPartition {
    streaming: ResolvedAnalyzer[];
    batch: ResolvedAnalyzer[];
}

/** Parse artifacts shared by the streaming and batch analyzer phases. */
interface ParseState {
    proj: NodeProjector | null;
    ast: NormalizedAst | null;
    rootForCtx: NormalizedNode;
}

/** Per-file values every analyzer context of this file shares. */
interface FileContextBase {
    rel: string;
    content: string;
    adapter: LanguageAdapter;
    sourceFile: ts.SourceFile | undefined;
    config: ScanConfig;
    lineStats: { lines: number; nonBlankLines: number };
    seed?: IncrementalFileState;
    preflightMask: number;
    maskedSource?: MaskedSource;
    featureTape?: LineFeatureTape;
    lazySourceFileResolved?: boolean;
    execution?: FileExecutionObserver;
}

/** Outcome of the streaming phase, including the state the batch phase must reuse. */
interface StreamingOutcome {
    issues: Issue[];
    metric: FileMetricCollector;
    /** Materialized AST; the fallback replaces it so batch analyzers see the same tree. */
    ast: NormalizedAst | null;
    /** Active complexity analyzer instance from the completed streaming run, if present. */
    complexityInstance?: { getCurrentFileLoopSites?: () => LoopSite[] };
}

/**
 * Decide whether an analyzer instance participates in the shared streaming traversal.
 *
 * @param instance - Resolved analyzer instance from the plan.
 * @returns True when the instance implements `visit` or `finalize`.
 */
function hasStreamingHooks(instance: Analyzer): boolean {
    const hooks: { visit?: unknown; finalize?: unknown } = instance;
    return typeof hooks.visit === TYPEOF_FUNCTION || typeof hooks.finalize === TYPEOF_FUNCTION;
}

/**
 * Split the resolved plan into streaming and batch analyzers, honouring an optional allow-list.
 *
 * @param plan - Resolved analyzer plan of the scanner.
 * @param activeAnalyzers - Optional allow-list of analyzer names; omitted means the full plan.
 * @returns Streaming and batch subsets, each preserving the original plan order.
 */
function partitionPlan(plan: ResolvedAnalyzer[], activeAnalyzers?: Set<string>): PlanPartition {
    const allowed = plan.filter(
        (planItem) => !activeAnalyzers || activeAnalyzers.has(planItem.name),
    );
    return {
        streaming: allowed.filter((planItem) => hasStreamingHooks(planItem.instance)),
        batch: allowed.filter((planItem) => !hasStreamingHooks(planItem.instance)),
    };
}

/**
 * Seed the dependency graph while the file content is in hand, so the api-level post-scan
 * cycle/unused pass can reuse the edges without a second disk read.
 *
 * @param host - Runner host carrying the dependency graph.
 * @param rel - Repository-relative POSIX path of the file.
 * @param content - Raw file content already read by the caller.
 */
function seedDependencyGraph(host: AnalyzerHost, rel: string, content: string): void {
    if (!host.graph) return;
    try {
        host.graph.registerFromContent(rel, content);
    } catch {
        /* Best-effort: a seeding failure must not abort the analysis */
    }
}

/** Inputs for preparing the lazy projector or materialized AST of one file. */
interface PrepareParseOptions {
    adapter: LanguageAdapter;
    content: string;
    rel: string;
    seed: IncrementalFileState | undefined;
    activeStreamingNames: string[];
    legacyCount: number;
    needSymbols: boolean;
}

/**
 * Prepare the lazy projector or the materialized AST for one file.
 *
 * When eligible, a NodeProjector is built (no normalized tree) and the shared traversal runs
 * over it; on ANY projector failure the caller falls back to the materialized path. The fast path
 * is enabled by default (`AR_FASTPATH !== '0'`; set `AR_FASTPATH=0` to force materialized oracle).
 * A line-level incremental seed FORCES the materialized
 * path: subtree reuse happens inside `adapter.parse(content, rel, seed)`, which the raw-driven
 * projector cannot do cross-parse (new raw nodes have no identity across scans).
 *
 * @param opts - Parse inputs including adapter, source text, active streaming names, and policy.
 * @returns Projector (or null), materialized AST (or null), and the context root node.
 */
function prepareParse(opts: PrepareParseOptions): ParseState {
    const { adapter, content, rel, seed, activeStreamingNames, legacyCount, needSymbols } = opts;
    const proj = seed
        ? null
        : tryCreateProjector(adapter, content, rel, activeStreamingNames, legacyCount, needSymbols);
    if (proj) {
        // ctx.root must be the REAL SourceFile projection (L/M detect top-level children via
        // parent.kind === SourceFile) — never the placeholder.
        return { proj, ast: null, rootForCtx: proj.project(proj.root, undefined, undefined) };
    }
    const ast = adapter.parse(content, rel, seed);
    return { proj: null, ast, rootForCtx: ast.root };
}

function ensureMaskedSource(base: FileContextBase): MaskedSource {
    if (!base.maskedSource) {
        base.maskedSource = getMaskedSource(base.content, getLanguageIdFromPath(base.rel));
    }
    return base.maskedSource;
}

function ensureFeatureTape(base: FileContextBase): LineFeatureTape {
    if (!base.featureTape) {
        const ms = ensureMaskedSource(base);
        base.featureTape = computeLineFeatureTape(ms.raw, ms.masked);
    }
    return base.featureTape;
}

function ensureSourceFile(base: FileContextBase): ts.SourceFile | undefined {
    if (base.sourceFile !== undefined || base.lazySourceFileResolved) {
        return base.sourceFile;
    }
    base.lazySourceFileResolved = true;
    const isTsFamily = base.adapter.id === 'typescript' || base.adapter.id === 'oxc';
    if (isTsFamily) {
        const astModule = require('../../utils/ast') as {
            createSourceFile: (filePath: string, text: string) => ts.SourceFile;
        }; // @lazy deferred load so oxc-only scans never load typescript
        base.sourceFile = astModule.createSourceFile(base.rel, base.content);
    }
    return base.sourceFile;
}

/**
 * Build one analyzer context from the shared per-file values.
 *
 * @param base - Shared per-file context values.
 * @param root - Root node this context exposes to its analyzer.
 * @param options - Analyzer-specific options resolved from the plan.
 * @returns A context whose streaming fields match the pipeline contract exactly.
 */
export function makeContext(
    base: FileContextBase,
    root: NormalizedNode,
    options: Record<string, unknown>,
): AnalyzerContext {
    return {
        filePath: base.rel,
        content: base.content,
        root,
        adapter: base.adapter,
        get sourceFile(): ts.SourceFile | undefined {
            return ensureSourceFile(base);
        },
        get lines(): readonly string[] {
            return ensureMaskedSource(base).raw;
        },
        get maskedLines(): readonly string[] {
            return ensureMaskedSource(base).masked;
        },
        get lineFlags(): Uint32Array {
            return ensureFeatureTape(base).lineFlags;
        },
        get lineIndents(): Uint16Array {
            return ensureFeatureTape(base).lineIndents;
        },
        config: base.config,
        options,
        lineStats: base.lineStats,
        incremental: base.seed,
    };
}

/**
 * Obtain an analyzer instance for a streaming entry. Reuses the pre-instantiated planItem.instance
 * when stateless or when it implements resetState() (eliminating 25,000+ transient heap
 * allocations across repository scans under ADV-PRF-002), falling back to planItem.factory() when
 * fresh isolation is explicitly requested (e.g. after a projector failure).
 *
 * @param planItem - Resolved analyzer metadata and factory.
 * @param forceFresh - When true, bypasses instance reuse and forces fresh factory instantiation.
 * @returns Analyzer instance ready for streaming traversal.
 */
function resolveStreamingAnalyzer(planItem: ResolvedAnalyzer, forceFresh = false): Analyzer {
    if (forceFresh) {
        return planItem.factory();
    }
    const inst = planItem.instance as Analyzer & { resetState?: () => void; visit?: unknown };
    if (typeof inst.resetState === 'function') {
        inst.resetState();
        return inst;
    }
    if (typeof inst.visit !== 'function') {
        return inst;
    }
    return planItem.factory();
}

/**
 * Build the streaming entries: one reusable or fresh analyzer instance per streaming analyzer,
 * plus the per-run metric collector as the final entry.
 *
 * @param partition - Streaming/batch split; only streaming analyzers get entries.
 * @param metric - Per-run metric collector appended as the last entry.
 * @param root - Root node the entries traverse.
 * @param base - Shared per-file context values.
 * @param forceFresh - When true, forces fresh factory instantiation.
 * @returns Entries and active complexity instance; state never leaks between files.
 */
function buildStreamingEntries(
    partition: PlanPartition,
    metric: FileMetricCollector,
    root: NormalizedNode,
    base: FileContextBase,
    forceFresh = false,
): {
    entries: StreamingEntry[];
    complexityInstance?: { getCurrentFileLoopSites?: () => LoopSite[] };
} {
    const entries: StreamingEntry[] = [];
    let complexityInstance: { getCurrentFileLoopSites?: () => LoopSite[] } | undefined;
    for (const planItem of partition.streaming) {
        if (!isFileAnalyzerActive(base.preflightMask, planItem.name)) {
            base.execution?.skip(planItem.name, 'file-preflight');
            continue;
        }
        const instance = resolveStreamingAnalyzer(planItem, forceFresh);
        if (planItem.name === 'complexity') {
            complexityInstance = instance as { getCurrentFileLoopSites?: () => LoopSite[] };
        }
        entries.push({
            analyzer: base.execution?.streaming(planItem.name, instance) ?? instance,
            ctx: makeContext(base, root, planItem.options),
        });
    }
    entries.push({ analyzer: metric, ctx: makeContext(base, root, {}), exemptFromPruning: true });
    return { entries, complexityInstance };
}

/**
 * Collect symbol definitions and references from a projected node.
 *
 * @param host - Runner host carrying the cross-file symbol store.
 * @param rel - Repository-relative POSIX path of the file being analyzed.
 * @param node - Node visited by the projected traversal.
 * @param caller - Enclosing function name reported by the traversal, when known.
 * @param fileSymbols - Per-file symbol accumulator for worker and cache results.
 * @param fileSymbols.definitions - Definitions observed in the file.
 * @param fileSymbols.references - References observed in the file.
 */
function indexProjectedNode(
    host: AnalyzerHost,
    rel: string,
    node: NormalizedNode,
    caller: string | null,
    fileSymbols?: { definitions: SymbolDefinition[]; references: SymbolReference[] },
): void {
    if (node === OTHER_PLACEHOLDER || (!node.functionLike && node.children !== undefined)) {
        return;
    }
    try {
        const collected = collectSymbols(node, rel, caller);
        if (host.symbolIndex) {
            host.symbolIndex.addDefinitions(collected.definitions);
            host.symbolIndex.addReferences(collected.references);
            host.symbolIndex.markBuiltFrom('projection');
        }
        if (fileSymbols) {
            fileSymbols.definitions.push(...collected.definitions);
            fileSymbols.references.push(...collected.references);
        }
    } catch {
        /* Best-effort: index building must not abort the scan */
    }
}

/**
 * Run the streaming phase, falling back to the materialized traversal on projector failure.
 *
 * @param host - Runner host carrying the logger.
 * @param literalIndex - Literal index receiving file occurrences.
 * @param adapter - Language adapter selected for the file.
 * @param parse - Parse artifacts prepared for this file.
 * @param partition - Streaming/batch split.
 * @param base - Shared per-file context values.
 * @returns Emitted issues plus the metric collector and AST the batch phase must reuse.
 */
function runStreamingPhase(
    host: AnalyzerHost,
    literalIndex: LiteralIndex,
    adapter: LanguageAdapter,
    parse: ParseState,
    partition: PlanPartition,
    base: FileContextBase,
    lineBounds?: readonly [number, number],
    fileSymbols?: { definitions: SymbolDefinition[]; references: SymbolReference[] },
): StreamingOutcome {
    const issues: Issue[] = [];
    let metric = new FileMetricCollector();
    const { entries, complexityInstance } = buildStreamingEntries(
        partition,
        metric,
        parse.rootForCtx,
        base,
    );
    if (entries.length === 0) return { issues, metric, ast: parse.ast, complexityInstance };
    if (!parse.proj) {
        issues.push(...runStreaming(adapter, parse.ast!.root!, entries, lineBounds));
        return { issues, metric, ast: parse.ast, complexityInstance };
    }
    const projectedLiterals: Array<{ node: NormalizedNode; symbol: string | null }> = [];
    try {
        issues.push(
            ...runStreamingProjected(
                parse.proj,
                entries,
                (node, caller, symbol) => {
                    if (
                        node.kind === NodeKind.NumericLiteral ||
                        node.kind === NodeKind.StringLiteral
                    ) {
                        projectedLiterals.push({ node, symbol });
                    }
                    if (host.skipSymbolIndexing !== true) {
                        indexProjectedNode(host, base.rel, node, caller, fileSymbols);
                    }
                },
                lineBounds,
            ),
        );
        for (const { node, symbol } of projectedLiterals) {
            literalIndex.addLiteral(base.rel, node, symbol);
        }
        return { issues, metric, ast: parse.ast, complexityInstance };
    } catch (error) {
        // Projector failure → materialized fallback (mirrors worker-pool → in-process fallback
        // semantics): same output, only a performance regression.
        host.logger.warn(
            `lazy projection failed on ${base.rel}: ${String(error)}; falling back to materialized path`,
        );
        if (fileSymbols) {
            fileSymbols.definitions.length = 0;
            fileSymbols.references.length = 0;
        }
        // NEVER reuse the outer entries — the interrupted projected traversal has already
        // accumulated state in those analyzer instances (constants' literals, complexity's
        // issues, the metric collector's counters). Rebuild FRESH instances (+ a fresh metric
        // collector) so the fallback runStreaming sees a clean slate.
        const ast = adapter.parse(base.content, base.rel);
        metric = new FileMetricCollector();
        const fresh = buildStreamingEntries(partition, metric, ast.root, base, true);
        issues.push(...runStreaming(adapter, ast.root, fresh.entries, lineBounds));
        return { issues, metric, ast, complexityInstance: fresh.complexityInstance };
    }
}

/**
 * Seed the cross-file symbol and literal indexes after the analyzers have run.
 *
 * Running AFTER the analyzers matters on the lazy-projection path: the tree only materializes
 * its children while the shared traversal walks them, so collecting here sees the same nodes the
 * analyzers did — and still without a second parse. The projection path records its provenance
 * instead of implying the materialized completeness it never had.
 *
 * @param host - Runner host carrying the cross-file symbol store.
 * @param literalIndex - Literal index receiving file occurrences.
 * @param rel - Repository-relative POSIX path of the file.
 * @param rootForCtx - Materialized root node used when no projector ran.
 * @param proj - Projector that ran for this file, or null on the materialized path.
 */
function seedIndexes(
    host: AnalyzerHost,
    literalIndex: LiteralIndex,
    rel: string,
    rootForCtx: NormalizedNode,
    proj: NodeProjector | null,
    fileSymbols?: { definitions: SymbolDefinition[]; references: SymbolReference[] },
): void {
    try {
        const collected =
            proj === null && host.skipSymbolIndexing !== true
                ? collectSymbols(rootForCtx, rel)
                : { definitions: [], references: [] };
        if (host.symbolIndex) {
            host.symbolIndex.addDefinitions(collected.definitions);
            host.symbolIndex.addReferences(collected.references);
            if (proj !== null) host.symbolIndex.markBuiltFrom('projection');
        }
        if (proj === null && fileSymbols) {
            fileSymbols.definitions.push(...collected.definitions);
            fileSymbols.references.push(...collected.references);
        }
        if (proj === null) literalIndex.addTree(rel, rootForCtx);
        literalIndex.markBuiltFrom(proj !== null ? 'projection' : 'materialized');
    } catch {
        /* Best-effort: index building must not abort the scan */
    }
}

function collectCurrentFileLoopSites(
    complexityInstance: { getCurrentFileLoopSites?: () => LoopSite[] } | undefined,
    plan: ResolvedAnalyzer[],
): LoopSite[] {
    if (complexityInstance && typeof complexityInstance.getCurrentFileLoopSites === 'function') {
        return complexityInstance.getCurrentFileLoopSites();
    }
    for (let i = 0; i < plan.length; i++) {
        if (plan[i].name !== 'complexity') continue;
        const inst = plan[i].instance as { getCurrentFileLoopSites?: () => LoopSite[] };
        if (typeof inst.getCurrentFileLoopSites === 'function') {
            return inst.getCurrentFileLoopSites();
        }
    }
    return [];
}

/**
 * Parse+analyze one file via the single-pass multiplexed traversal (language-agnostic).
 *
 * The file's language adapter is selected by extension; the adapter parses the content into a
 * normalized tree and all streaming analyzers share ONE descent over it, together with a
 * `FileMetricCollector` that produces the per-file `FileMetric`. Each streaming analyzer gets a
 * FRESH or `resetState()`-cleared instance so state never leaks across files. Analyzers without
 * `visit`/`finalize` run through `runBatchPhase` (e.g. external plug-ins).
 *
 * @param host - Scanner/worker-provided plan, config, logger, and optional cross-file stores.
 * @param rel - Repository-relative POSIX path that selects the language adapter.
 * @param content - Raw file content already read by the caller; no second disk read happens.
 * @param seed - Previous incremental state for this file; when present it forces the
 *     materialized parse path so unchanged subtrees can be reused.
 * @param activeAnalyzers - Optional allow-list of analyzer names; omitted means the full
 *     resolved plan runs.
 * @param lineBounds - Optional one-based inclusive line window; when present only findings inside
 *     it are reported, which is how slice-scoped audits avoid re-reporting whole-file issues.
 * Concurrency: asynchronous per-file execution; safe for concurrent execution on separate files.
 * @returns The file's issues, metric summary, and cross-file summaries.
 */
export async function runFileAnalyzers(
    host: AnalyzerHost,
    rel: string,
    content: string,
    seed?: IncrementalFileState,
    activeAnalyzers?: Set<string>,
    lineBounds?: readonly [number, number],
): Promise<{
    issues: Issue[];
    metric: FileMetric | null;
    symbols?: { definitions: SymbolDefinition[]; references: SymbolReference[] };
    literals?: LiteralOccurrence[];
    loopSites?: LoopSite[];
    graphEdges?: ModuleGraphFileSummary;
    execution?: FileExecutionObservation;
}> {
    const cfg = host.config;
    const literalIndex = host.literalIndex ?? new LiteralIndex();
    const execution = host.observeExecution
        ? new FileExecutionObserver(rel, host.plan, { activeAnalyzers, lineBounds })
        : undefined;
    const adapter = adapterFor(rel, cfg.parser);
    const partition = partitionPlan(host.plan, activeAnalyzers);
    seedDependencyGraph(host, rel, content);
    const { mask: preflightMask, lineStats } = evaluateFilePreflightWithStats(content, rel, cfg);
    const activeStreamingNames = partition.streaming
        .filter((planItem) => isFileAnalyzerActive(preflightMask, planItem.name))
        .map((planItem) => planItem.name);
    const needSymbols = host.skipSymbolIndexing !== true;
    const parse = prepareParse({
        adapter,
        content,
        rel,
        seed,
        activeStreamingNames,
        legacyCount: partition.batch.length,
        needSymbols,
    });
    const sourceFile =
        parse.proj?.sourceFile ??
        parse.ast?.sourceFile ??
        materializeSourceFile(rel, content, partition.batch, adapter);
    const base: FileContextBase = {
        rel,
        content,
        adapter,
        sourceFile,
        config: cfg,
        lineStats,
        seed,
        preflightMask,
        execution,
    };

    const issues: Issue[] = [];
    const guard = host.unsupportedLanguageGuard ?? unsupportedLanguageDiagnostic;
    const languageIssue = guard(rel, cfg);
    if (languageIssue) issues.push(languageIssue);

    const fileSymbols: { definitions: SymbolDefinition[]; references: SymbolReference[] } = {
        definitions: [],
        references: [],
    };
    const outcome = runStreamingPhase(
        host,
        literalIndex,
        adapter,
        parse,
        partition,
        base,
        lineBounds,
        fileSymbols,
    );
    issues.push(...outcome.issues);
    issues.push(...runBatchPhase(host, partition.batch, outcome, parse, base));
    seedIndexes(
        host,
        literalIndex,
        rel,
        outcome.ast?.root ?? parse.rootForCtx,
        outcome.ast ? null : parse.proj,
        fileSymbols,
    );

    const literals = literalIndex.extractFileOccurrences(rel);
    const loopSites = collectCurrentFileLoopSites(outcome.complexityInstance, host.plan);
    const graphEdges =
        host.graph?.extractFileSummary(rel) ?? extractModuleGraphSummary(rel, content);

    return assembleFileAnalyzerResult({
        issues,
        metric: outcome.metric.metric,
        execution,
        adapter,
        parsed: outcome.ast ?? parse.proj!,
        rel,
        cfg,
        fileSymbols,
        literals,
        loopSites,
        graphEdges,
    });
}

function assembleFileAnalyzerResult(params: {
    issues: Issue[];
    metric: FileMetric | null;
    execution?: FileExecutionObserver;
    adapter: LanguageAdapter;
    parsed: NormalizedAst | NodeProjector;
    rel: string;
    cfg: ScanConfig;
    fileSymbols: { definitions: SymbolDefinition[]; references: SymbolReference[] };
    literals: LiteralOccurrence[];
    loopSites: LoopSite[];
    graphEdges?: ModuleGraphFileSummary;
}) {
    const {
        issues,
        metric,
        execution,
        adapter,
        parsed,
        rel,
        cfg,
        fileSymbols,
        literals,
        loopSites,
        graphEdges,
    } = params;
    const hasSymbols = fileSymbols.definitions.length > 0 || fileSymbols.references.length > 0;
    return {
        issues,
        metric,
        ...(execution
            ? { execution: execution.finish(adapter, parsed, hasAdapterFor(rel, cfg.parser)) }
            : {}),
        ...(hasSymbols ? { symbols: fileSymbols } : {}),
        ...(literals.length > 0 ? { literals } : {}),
        ...(loopSites.length > 0 ? { loopSites } : {}),
        ...(graphEdges ? { graphEdges } : {}),
    };
}
