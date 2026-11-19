/**
 * Module: Core Engine — Cross-file Symbol Index (Repository Intelligence foundation)
 * File Path: src/core/intelligence/symbol-index.ts
 * Architecture Role: The first shared repository-intelligence store: every scan collects the
 *     declarations and call sites its single traversal already visits, and reviewers query this
 *     index instead of re-reading or re-parsing files to answer "where is X defined / used"
 * Dependencies & Triggers: `NormalizedNode`/`NodeKind` from ../../multilang; filled by
 *     `collectSymbols()` inside `Scanner.runAnalyzers` (one pass per file), read by
 *     `api.querySymbols`, the dependency-graph unused-export pass and future reviewers
 * Responsibilities: Aggregate per-file declarations (function/method/class/struct/interface/
 *     trait/impl/variable/constant/field) and call references into by-name maps; answer
 *     `resolve()`, `crossFileReferencesTo()` and `stats()`; keep the maps copy-free for readers;
 *     hand out a bounded `createSlidingView()` for repositories whose call edges would not fit
 * Exit Semantics & Design Rationale: Pure in-memory aggregation — no I/O, no throwing. The index
 *     is only as complete as the tree the adapter materialized, so `stats().builtFrom` records
 *     which path produced it (a lazy-projection scan reports `projection` and a reduced index
 *     instead of pretending to be complete). Declarations without a position keep `line: null`
 *     rather than inventing one, because callers use the line to jump into source. The sliding view
 *     keeps declarations and bounds only call edges, so a dropped edge surfaces as an evicted file
 *     instead of masquerading as "nobody calls this".
 */
import type { NormalizedNode } from '../ast/multilang';
import { NodeKind } from '../ast/multilang';
import { DEFAULT_MAX_ACTIVE_FILES, SlidingSymbolStream } from './sliding-symbol-stream';

/** Kinds of declarations the index records, derived from the language-neutral node kinds. */
export type SymbolKind =
    | 'function'
    | 'method'
    | 'class'
    | 'struct'
    | 'interface'
    | 'trait'
    | 'impl'
    | 'variable'
    | 'constant'
    | 'field';

/** One declaration site. */
export interface SymbolDefinition {
    /** Declared name as written in source. */
    name: string;
    /** Declaration kind, normalized across languages. */
    kind: SymbolKind;
    /** Repository-relative file path (POSIX separators). */
    file: string;
    /** 1-based declaration line, or null when the adapter did not materialize a position. */
    line: number | null;
    /** Parameter names for function or method declarations. */
    parameters?: string[];
}

/** One call site referencing a name. */
export interface SymbolReference {
    /** Referenced (callee) name, reduced to its final segment (`a.b.c()` → `c`). */
    name: string;
    /** Repository-relative file path (POSIX separators). */
    file: string;
    /** 1-based call line, or null when the adapter did not materialize a position. */
    line: number | null;
    /** Reference flavour; only direct calls are collected today. */
    kind: 'call';

    /** Enclosing declaration of the call site, or null when it could not be attributed. */
    caller?: string | null;

    /** 1-based call column, or null when no position was materialized. */
    column?: number | null;

    /** Callee qualifier/receiver, if available (`a.b()` → `a`, `pkg::fn()` → `pkg`). */
    calleeReceiver?: string | null;
}

/** Aggregate counters used by the report summary and by callers that assert coverage. */
export interface SymbolIndexStats {
    /** Files whose tree contributed symbols. */
    files: number;
    /** Recorded declaration sites. */
    definitions: number;
    /** Distinct declared names. */
    definitionNames: number;
    /** Recorded call sites. */
    references: number;
    /** Call sites whose name resolves to a declaration in a DIFFERENT file. */
    crossFileReferences: number;
    /** How the underlying tree was produced: materialized tree, or a reduced projection. */
    builtFrom: 'materialized' | 'projection';
}

/** Mapping of AST NodeKind to SymbolKind for declaration extraction. */
export const DECLARATION_KIND_MAP: ReadonlyMap<NodeKind, SymbolKind> = new Map([
    [NodeKind.Function, 'function'],
    [NodeKind.Method, 'method'],
    [NodeKind.Class, 'class'],
    [NodeKind.Struct, 'struct'],
    [NodeKind.Interface, 'interface'],
    [NodeKind.Trait, 'trait'],
    [NodeKind.Impl, 'impl'],
    [NodeKind.Variable, 'variable'],
    [NodeKind.Constant, 'constant'],
    [NodeKind.Field, 'field'],
]);

/** Map a language-neutral node kind to a declaration kind, or null when it declares nothing. */
function _declarationKindOf(kind: NodeKind): SymbolKind | null {
    return DECLARATION_KIND_MAP.get(kind) ?? null;
}

interface CollectSymbolContext {
    file: string;
    definitions: SymbolDefinition[];
    references: SymbolReference[];
    stack: Array<{ node: NormalizedNode; caller: string | null }>;
}

function pushChildFrames(
    children: NormalizedNode[] | undefined,
    caller: string | null,
    stack: Array<{ node: NormalizedNode; caller: string | null }>,
): void {
    if (!children) return;
    for (let i = 0; i < children.length; i += 1) {
        stack.push({ node: children[i], caller });
    }
}

function processSymbolFrame(
    frame: { node: NormalizedNode; caller: string | null },
    ctx: CollectSymbolContext,
): void {
    const { node, caller } = frame;
    const name = node.name ?? node.bindingName;
    if (!name) {
        pushChildFrames(node.children, caller, ctx.stack);
        return;
    }

    const kind = DECLARATION_KIND_MAP.get(node.kind);
    if (kind) {
        ctx.definitions.push({
            name,
            kind,
            file: ctx.file,
            line: node.start?.line ?? null,
            parameters: node.parameters,
        });
        pushChildFrames(node.children, name, ctx.stack);
        return;
    }

    if (node.kind === NodeKind.Call) {
        ctx.references.push({
            name,
            file: ctx.file,
            line: node.start?.line ?? null,
            column: node.start?.column ?? null,
            kind: 'call',
            caller,
            calleeReceiver: node.calleeReceiver ?? null,
        });
    }

    pushChildFrames(node.children, caller, ctx.stack);
}

/**
 * Collect the declarations and call sites of one file's normalized tree.
 *
 * The walk is iterative (explicit stack) because normalized trees reach tens of thousands of
 * nodes; recursion would trade a stack overflow risk for nothing. A declaration is recorded when
 * the node carries a name (or a `bindingName` for bindings), and a reference when a call node
 * carries a callee name — the two facts the adapters already materialize for their own analyzers.
 *
 * @param root - Normalized AST root for one file.
 * @param filePath - Repository-relative path, normalized to POSIX separators.
 * @param caller - Enclosing declaration name for the first frame, or null at file level.
 * @returns Declarations and call references found in this file.
 */
export function collectSymbols(
    root: NormalizedNode,
    filePath: string,
    caller: string | null = null,
): { definitions: SymbolDefinition[]; references: SymbolReference[] } {
    const file = filePath.replace(/\\/g, '/');
    const definitions: SymbolDefinition[] = [];
    const references: SymbolReference[] = [];
    // Frames carry the nearest enclosing declaration so a call site is attributed to the function
    // it lives in without a second traversal (the projection path passes the caller in directly).
    const stack: Array<{ node: NormalizedNode; caller: string | null }> = [{ node: root, caller }];
    const ctx: CollectSymbolContext = { file, definitions, references, stack };
    while (stack.length > 0) {
        const frame = stack.pop() as { node: NormalizedNode; caller: string | null };
        processSymbolFrame(frame, ctx);
    }
    return { definitions, references };
}

/** Cross-file symbol store: by-name definitions plus by-name call references. */
export class SymbolIndex {
    private readonly definitions = new Map<string, SymbolDefinition[]>();
    private readonly references = new Map<string, SymbolReference[]>();
    private readonly files = new Set<string>();

    // Site keys make the index idempotent: the lazy path observes a projected parent and its
    // materialized children, so the same declaration or call can arrive twice. Without this the
    // published counters (and every cross-file question) would depend on the traversal used.
    private readonly seenDefinitions = new Set<string>();

    private readonly seenReferences = new Set<string>();
    private readonly sortedReferences = new Map<string, SymbolReference[]>();
    private builtFrom: 'materialized' | 'projection' = 'materialized';

    /**
     * Record a batch of declarations (one file's worth from `collectSymbols`).
     *
     * @param definitions - Declaration sites to append; empty batches are ignored.
     */
    addDefinitions(definitions: SymbolDefinition[]): void {
        for (const definition of definitions) {
            const key = `${definition.name}|${definition.kind}|${definition.file}|${definition.line ?? ''}`;
            if (this.seenDefinitions.has(key)) continue;
            this.seenDefinitions.add(key);
            const list = this.definitions.get(definition.name);
            if (list) list.push(definition);
            else this.definitions.set(definition.name, [definition]);
            this.files.add(definition.file);
        }
    }

    /**
     * Record a batch of call references.
     *
     * @param references - Call sites to append; empty batches are ignored.
     */
    addReferences(references: SymbolReference[]): void {
        for (const reference of references) {
            const key = `${reference.name}|${reference.file}|${reference.line ?? ''}|${reference.column ?? ''}|${reference.caller ?? ''}`;
            if (this.seenReferences.has(key)) continue;
            this.seenReferences.add(key);
            this.sortedReferences.delete(reference.name);
            const list = this.references.get(reference.name);
            if (list) list.push(reference);
            else this.references.set(reference.name, [reference]);
            this.files.add(reference.file);
        }
    }

    /**
     * Record how the underlying trees were produced, so callers can qualify completeness.
     *
     * @param source - `materialized` for a full tree, `projection` for a reduced lazy tree.
     */
    markBuiltFrom(source: 'materialized' | 'projection'): void {
        this.builtFrom = source;
    }

    /**
     * Resolve every declaration of a name together with its call sites.
     *
     * @param name - Declared or called name to look up.
     * @returns The recorded definitions and references (empty arrays when the name is unknown).
     */
    resolve(name: string): { definitions: SymbolDefinition[]; references: SymbolReference[] } {
        return {
            definitions: [...(this.definitions.get(name) ?? [])],
            references: [...(this.references.get(name) ?? [])],
        };
    }

    /**
     * Whether the index holds a declaration for the given symbol name.
     */
    hasDefinition(name: string): boolean {
        return this.definitions.has(name);
    }

    /**
     * Returns all indexed call references across all scanned files.
     */
    getAllReferences(): SymbolReference[] {
        const result: SymbolReference[] = [];
        for (const list of this.references.values()) {
            result.push(...list);
        }
        return result;
    }

    /**
     * List the call sites of a name that sit in a file other than a given declaration's file.
     *
     * This is the cross-file impact question every reviewer asks ("who else calls this?"); a call
     * in the declaration's own file is reported as same-file and filtered out by default.
     *
     * @param name - Declared name to inspect.
     * @param definitionFile - File that owns the declaration being changed.
     * @returns Cross-file call sites, in file/line order.
     */
    crossFileReferencesTo(name: string, definitionFile: string): SymbolReference[] {
        const home = definitionFile.replace(/\\/g, '/');
        let sorted = this.sortedReferences.get(name);
        if (!sorted) {
            const raw = this.references.get(name);
            if (!raw || raw.length === 0) return [];
            sorted = [...raw].sort(
                (refA, refB) =>
                    refA.file.localeCompare(refB.file) || (refA.line ?? 0) - (refB.line ?? 0),
            );
            this.sortedReferences.set(name, sorted);
        }
        return sorted.filter((reference) => reference.file !== home);
    }

    /**
     * List every declared name the index knows.
     *
     * @returns Sorted names; used by diagnostics and by the CLI overview.
     */
    names(): string[] {
        return [...this.definitions.keys()].sort();
    }

    /**
     * List every name that is called anywhere, including unresolved (external) calls.
     *
     * @returns Sorted callee names; the call graph needs these so unresolved calls are not dropped.
     */
    calledNames(): string[] {
        return [...this.references.keys()].sort();
    }

    /**
     * Build a bounded sliding view over this index for very large repositories.
     *
     * The view keeps every declaration in a compact name map and bounds only the call-edge set, so
     * a caller can trade "who calls this?" completeness for a flat memory ceiling.
     *
     * @param maxActiveFiles - Maximum files whose call edges stay resident.
     * @returns Bounded view seeded from this index.
     */
    createSlidingView(maxActiveFiles: number = DEFAULT_MAX_ACTIVE_FILES): SlidingSymbolStream {
        return SlidingSymbolStream.fromIndex(this, maxActiveFiles);
    }

    /**
     * Report coverage counters for the report summary and for validators.
     *
     * @returns Aggregate stats; `crossFileReferences` counts call sites whose name resolves to a
     *   declaration owned by a different file.
     */
    stats(): SymbolIndexStats {
        let definitions = 0;
        for (const list of this.definitions.values()) definitions += list.length;
        let references = 0;
        let crossFileReferences = 0;
        for (const [name, list] of this.references) {
            references += list.length;
            const homes = getDefinitionHomes(this.definitions.get(name));
            if (homes.size === 0) continue;
            for (const reference of list) {
                if (homes.size > 1 || !homes.has(reference.file)) crossFileReferences += 1;
            }
        }
        return {
            files: this.files.size,
            definitions,
            definitionNames: this.definitions.size,
            references,
            crossFileReferences,
            builtFrom: this.builtFrom,
        };
    }
}

function getDefinitionHomes(defs: SymbolDefinition[] | undefined): Set<string> {
    const homes = new Set<string>();
    if (defs) {
        for (let i = 0; i < defs.length; i++) {
            homes.add(defs[i].file);
        }
    }
    return homes;
}
