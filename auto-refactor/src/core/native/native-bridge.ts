/**
 * Module: Core Engine - Fail-Closed Rust N-API Kernel Facade
 * File Path: src/core/native/native-bridge.ts
 * Architecture Role: Mandatory fail-closed execution bridge binding INativeCore directly
 *   to the compiled Rust N-API addon (crates/auto-refactor-core/index.node).
 * Dependencies & Triggers: Consumes native-types.ts; invoked by execution schedulers,
 *   diff stream processors, secret scanners, and dependency graph analyzers.
 * Responsibilities:
 *   1. Dynamically probe and load the required compiled Rust N-API native addon fail-closed;
 *   2. Verify every required N-API binding field and version contract before admission;
 *   3. Deliver zero-overhead singleton interface nativeCore and convenience helpers.
 * Exit Semantics & Design Rationale: Fails closed by throwing an explicit build instruction
 *   error if index.node is missing, incomplete, or mismatched; zero JS fallback shims.
 */

import type {
    INativeCore,
    NativeBraceBalance,
    NativeBumpyRoadResult,
    NativeCloneBlock,
    NativeClonePair,
    NativeCoreEngineType,
    NativeCoreStatus,
    NativeDataflowParams,
    NativeDataflowResult,
    NativeDiffHunk,
    NativeDominatorTreeResult,
    NativeGraphAnalysis,
    NativePatternMatch,
    NativePreflightSummary,
    NativeSecretFinding,
    NativeSecretScanOptions,
    NativeStatisticalMoments,
    NativeTemporalCouplingPair,
} from './native-types';

const DEFAULT_MINHASH_PERMUTATIONS = 64;

const NATIVE_BINDING_PATH = '../../../crates/auto-refactor-core/index.node';

/**
 * Binding members the assembly layer calls without a shim fallback.
 *
 * Each name here is assigned straight through to the compiled module (no `selectBinding` guard,
 * no size gate, no shim override), so a module that lacks it would hand callers `undefined` and
 * fail only at the first invocation. The list is therefore the contract the loader must verify
 * before accepting a binding: a present-but-incomplete addon has to be refused up front, not
 * discovered later as a `TypeError` on a specific operator.
 */
const REQUIRED_BINDING_FIELDS = [
    'computeHistogramDiff',
    'analyzeDependencyGraph',
    'fastPatternMatch',
    'hasAnyPattern',
    'countDuplicateLines',
    'detectCloneBlocks',
    'computeMinHash',
    'findClonePairs',
    'computeDominatorTree',
    'solveDataflow',
    'computeBitParallelDistance',
    'computeSimHash64',
    'calculateSimHashHammingSimilarity',
    'calculateTrigramCosineSimilarity',
    'computeTemporalCoupling',
    'evaluateBumpyRoad',
    'batchProbeTriggers',
    'scanBuiltinPreflight',
    'computeShannonEntropy',
    'computeStatisticalMoments',
    'calculatePopoviciuDispersionPenalty',
    'countBracesDetailed',
    'computeWarshallTransitiveClosure',
    'scanSecretsNative',
] as const;

const ENGINE_RUST_NATIVE: NativeCoreEngineType = 'rust-native';
const VERSION_NATIVE_FALLBACK = '0.4.0-native';

// Capability names state what the 6-crate native kernel actually performs.

const NATIVE_CORE_CAPABILITIES: readonly string[] = Object.freeze([
    'histogram-diff',
    'tarjan-scc',
    'topological-sort',
    'fast-pattern-match',
    'pattern-presence',
    'clone-detection',
    'minhash-lsh',
    'dominator-tree',
    'dataflow-solver',
    'bit-parallel-myers',
    'simhash-semantic',
    'trigram-cosine',
    'temporal-coupling',
    'bumpy-road',
    'batch-trigger-probe',
    'shannon-entropy',
    'statistical-moments',
    'popoviciu-dispersion',
    'brace-scan',
    'warshall-closure',
    'fused-preflight',
    'secret-scan',
]);

/** Raw N-API export surface expected from compiled `crates/auto-refactor-core/index.node`. */

interface RawNativeBinding {
    readonly computeHistogramDiff: (oldContent: string, newContent: string) => NativeDiffHunk[];
    readonly analyzeDependencyGraph: (edges: [string, string][]) => NativeGraphAnalysis;
    readonly fastPatternMatch: (sourceText: string, patterns: string[]) => NativePatternMatch[];
    readonly hasAnyPattern: (sourceText: string, patterns: string[]) => boolean;
    readonly countDuplicateLines: (content: string) => number;
    readonly detectCloneBlocks: (content: string, minCloneLines: number) => NativeCloneBlock[];
    readonly computeMinHash: (content: string, numPermutations?: number) => number[];
    readonly findClonePairs: (signatures: number[][], threshold: number) => NativeClonePair[];
    readonly computeDominatorTree: (
        entry: string,
        nodes: string[],
        edges: Array<[string, string]>,
    ) => NativeDominatorTreeResult;
    readonly solveDataflow: (
        entry: string,
        nodes: string[],
        edges: Array<[string, string]>,
        forward: boolean,
        gen: Record<string, string[]>,
        kill: Record<string, string[]>,
    ) => NativeDataflowResult;
    readonly computeBitParallelDistance: (pattern: Uint32Array, text: Uint32Array) => number;
    readonly computeSimHash64: (tokens: readonly string[]) => string;
    readonly calculateSimHashHammingSimilarity: (hashA: string, hashB: string) => number;
    readonly calculateTrigramCosineSimilarity: (
        tokensA: readonly string[],
        tokensB: readonly string[],
    ) => number;
    readonly computeTemporalCoupling: (
        changesets: number[][],
        minShared: number,
        minJaccard: number,
    ) => NativeTemporalCouplingPair[];
    readonly evaluateBumpyRoad: (
        lines: readonly string[],
        startLine: number,
        endLine: number,
    ) => NativeBumpyRoadResult;
    readonly batchProbeTriggers: (
        content: string,
        triggerGroups: readonly (readonly string[])[],
    ) => boolean[];
    readonly scanBuiltinPreflight: (content: string) => NativePreflightSummary;
    readonly computeShannonEntropy: (text: string) => number;
    readonly computeStatisticalMoments: (values: readonly number[]) => NativeStatisticalMoments;
    readonly calculatePopoviciuDispersionPenalty: (
        standardDeviation: number,
        maxSigma?: number,
        gamma?: number,
    ) => number;
    readonly countBracesDetailed: (line: string) => NativeBraceBalance;
    readonly computeWarshallTransitiveClosure: (matrix: Uint8Array, size: number) => Uint8Array;
    readonly scanSecretsNative: (
        sourceText: string,
        options?: NativeSecretScanOptions,
    ) => NativeSecretFinding[];
    readonly version?: string;
    readonly VERSION?: string;
}

function assembleNativeBindingCore(binding: RawNativeBinding): INativeCore {
    const version = binding.version || binding.VERSION || VERSION_NATIVE_FALLBACK;
    return {
        computeHistogramDiff: (oldContent, newContent) =>
            binding.computeHistogramDiff(oldContent, newContent),
        analyzeDependencyGraph: (edges) =>
            !edges || edges.length === 0
                ? {
                      cycles: [],
                      topologicalOrder: [],
                      stronglyConnectedComponents: [],
                      isAcyclic: true,
                  }
                : binding.analyzeDependencyGraph(edges),
        fastPatternMatch: (sourceText, patterns) =>
            !sourceText || !patterns || patterns.length === 0
                ? []
                : binding.fastPatternMatch(sourceText, patterns),
        hasAnyPattern: (sourceText, patterns) =>
            !sourceText || !patterns || patterns.length === 0
                ? false
                : binding.hasAnyPattern(sourceText, patterns),
        countDuplicateLines: (content) => (!content ? 0 : binding.countDuplicateLines(content)),
        detectCloneBlocks: (content, minCloneLines) =>
            !content || minCloneLines <= 0 ? [] : binding.detectCloneBlocks(content, minCloneLines),
        computeMinHash: (content, numPermutations = DEFAULT_MINHASH_PERMUTATIONS) =>
            !content || numPermutations <= 0
                ? []
                : binding.computeMinHash(content, numPermutations),
        findClonePairs: (signatures, threshold) =>
            !signatures || signatures.length === 0 || threshold < 0
                ? []
                : binding.findClonePairs(signatures, threshold),
        computeDominatorTree: (entry, nodes, edges) =>
            binding.computeDominatorTree(entry, nodes ?? [], edges ?? []),
        solveDataflow: (params: NativeDataflowParams) =>
            !params || !params.entry
                ? { inSets: {}, outSets: {}, iterations: 0 }
                : binding.solveDataflow(
                      params.entry,
                      params.nodes ?? [],
                      params.edges ?? [],
                      params.forward ?? true,
                      params.gen ?? {},
                      params.kill ?? {},
                  ),
        computeBitParallelDistance: (pattern, text) =>
            binding.computeBitParallelDistance(pattern, text),
        computeSimHash64: (tokens) => binding.computeSimHash64(tokens),
        calculateSimHashHammingSimilarity: (hashA, hashB) =>
            binding.calculateSimHashHammingSimilarity(hashA, hashB),
        calculateTrigramCosineSimilarity: (tokensA, tokensB) =>
            binding.calculateTrigramCosineSimilarity(tokensA, tokensB),
        computeTemporalCoupling: (changesets, minShared, minJaccard) =>
            !changesets || changesets.length === 0
                ? []
                : binding.computeTemporalCoupling(changesets, Math.max(0, minShared), minJaccard),
        evaluateBumpyRoad: (lines, startLine, endLine) =>
            binding.evaluateBumpyRoad(lines, Math.max(0, startLine), Math.max(0, endLine)),
        batchProbeTriggers: (content, triggerGroups) =>
            binding.batchProbeTriggers(content, triggerGroups),
        scanBuiltinPreflight: (content) =>
            !content
                ? { lines: 1, nonBlankLines: 0, triggerBits: 0 }
                : binding.scanBuiltinPreflight(content),
        computeShannonEntropy: (text) => (!text ? 0.0 : binding.computeShannonEntropy(text)),
        computeStatisticalMoments: (values) => binding.computeStatisticalMoments(values),
        calculatePopoviciuDispersionPenalty: (standardDeviation, maxSigma, gamma) =>
            binding.calculatePopoviciuDispersionPenalty(standardDeviation, maxSigma, gamma),
        countBracesDetailed: (line) =>
            !line ? { opens: 0, closes: 0, delta: 0 } : binding.countBracesDetailed(line),
        computeWarshallTransitiveClosure: (matrix, size) =>
            binding.computeWarshallTransitiveClosure(matrix, Math.max(0, size)),
        scanSecretsNative: (sourceText, options) =>
            !sourceText ? [] : binding.scanSecretsNative(sourceText, options),
        getStatus: () => ({
            isNativeAvailable: true,
            activeEngine: ENGINE_RUST_NATIVE,
            version,
            capabilities: [...NATIVE_CORE_CAPABILITIES],
        }),
    };
}

/**
 * Records why the last compiled binding candidate was rejected during fail-closed admission.
 * Keeping the rejected member names or load error lets requireNativeBinding() report exact
 * remediation diagnostics instead of an opaque failure.
 */
let rejectedBindingReason: string | null = null;

/**
 * Verifies that every member the assembly layer dereferences without a guard is callable.
 *
 * Exported because it is the admission contract itself, not an implementation detail: a deployment
 * check can ask whether a candidate addon satisfies the layer without constructing the bridge, and
 * the unit suite asserts the two outcomes on synthetic candidates rather than relying on whichever
 * binary happens to be present on the machine running the tests.
 *
 * @param binding - Candidate object loaded from the compiled addon.
 * @returns Names of required members that are not callable; empty when the binding is usable.
 */
export function findUnsatisfiedBindingFields(binding: unknown): string[] {
    if (!binding || typeof binding !== 'object') {
        return [...REQUIRED_BINDING_FIELDS];
    }
    const candidate = binding as Record<string, unknown>;
    return REQUIRED_BINDING_FIELDS.filter((name) => typeof candidate[name] !== 'function');
}

function loadNativeBindingModule(): RawNativeBinding | null {
    try {
        const modulePath = NATIVE_BINDING_PATH;
        const dynamicLoader = typeof require === 'function' ? require : undefined;
        if (!dynamicLoader) {
            rejectedBindingReason = 'no dynamic module loader is available in this runtime';
            return null;
        }
        const binding = dynamicLoader(modulePath) as RawNativeBinding;
        if (!binding || typeof binding !== 'object') {
            rejectedBindingReason = 'the addon did not export an object';
            return null;
        }
        const missing = findUnsatisfiedBindingFields(binding);
        if (missing.length > 0) {
            rejectedBindingReason = `addon exports ${missing.join(', ')} as non-callable`;
            return null;
        }
        const declaredVersion = binding.version || binding.VERSION;
        if (typeof declaredVersion === 'string' && !declaredVersion.startsWith('0.4.0')) {
            const detail = `expected 0.4.0*, got ${declaredVersion}`;
            rejectedBindingReason = `addon version mismatch: ${detail}`;
            return null;
        }
        loadedRawBinding = binding;
        return binding;
    } catch (err) {
        rejectedBindingReason = `addon failed to load: ${(err as Error).message}`;
    }
    return null;
}

let loadedRawBinding: RawNativeBinding | null = null;

/**
 * Exposes the raw underlying compiled native binding for differential parity testing and diagnosis.
 * Returns null when the compiled addon is not loaded.
 *
 * @returns Raw native binding module handle, or null when unavailable.
 */
export function getRawNativeBinding(): RawNativeBinding | null {
    return loadedRawBinding;
}

function requireNativeBinding(): INativeCore {
    const binding = loadNativeBindingModule();
    const core = binding ? assembleNativeBindingCore(binding) : null;
    if (!core) {
        const reason = rejectedBindingReason ?? 'missing';
        const hint = 'pwsh -File auto-refactor/scripts/ps1/build-native.ps1';
        throw new Error(`Rust native addon failed to load (${reason}). Build via: ${hint}`);
    }
    return core;
}

/** Global singleton native acceleration instance bound fail-closed to the Rust N-API kernel. */
export const nativeCore: INativeCore = requireNativeBinding();

/**
 * Retrieves the status and capabilities of the active Rust N-API acceleration engine.
 *
 * @returns Active native core engine status descriptor.
 */
export function getNativeCoreStatus(): NativeCoreStatus {
    const status = nativeCore.getStatus();
    return Object.freeze({
        isNativeAvailable: status.isNativeAvailable,
        activeEngine: status.activeEngine,
        version: status.version,
        capabilities: Object.freeze([...status.capabilities]) as unknown as string[],
        degradedReason: undefined,
    });
}

/**
 * Computes line-level histogram diffs with short-circuit optimization.
 * @override interface implementation vtable proxy
 *
 * @param oldContent - Original text content.
 * @param newContent - Updated text content.
 * @returns Array of computed NativeDiffHunk elements.
 */
export function nativeHistogramDiff(oldContent: string, newContent: string): NativeDiffHunk[] {
    return oldContent === newContent ? [] : nativeCore.computeHistogramDiff(oldContent, newContent);
}

/**
 * Analyzes dependency graph topology with empty edge defensive bypass.
 * @override interface implementation vtable proxy
 *
 * @param edges - Array of directed [from, to] dependency edges.
 * @returns Graph analysis result with cycles, topological order, and SCCs.
 */
export function nativeAnalyzeDependencyGraph(edges: [string, string][]): NativeGraphAnalysis {
    return nativeCore.analyzeDependencyGraph(edges);
}

/**
 * Performs fast pattern matching across source text.
 * @override interface implementation vtable proxy
 *
 * @param sourceText - Target text to search.
 * @param patterns - Pattern strings to match against source.
 * @returns Array of pattern matches with offsets and line numbers.
 */
export function nativeFastPatternMatch(
    sourceText: string,
    patterns: string[],
): NativePatternMatch[] {
    return nativeCore.fastPatternMatch(sourceText, patterns);
}

/**
 * Computes Shannon Information Entropy H(X) in bits.
 * @override interface implementation vtable proxy
 *
 * @param text - Input string to measure.
 * @returns Shannon entropy in bits rounded to 2 decimal places.
 */
export function nativeShannonEntropy(text: string): number {
    return nativeCore.computeShannonEntropy(text);
}

/**
 * Computes first and second statistical moments in a single online pass.
 *
 * @param values - Array of numerical values.
 * @returns NativeStatisticalMoments summary descriptor.
 * @override interface implementation vtable proxy
 */
export function nativeStatisticalMoments(values: readonly number[]): NativeStatisticalMoments {
    return nativeCore.computeStatisticalMoments(values);
}

/**
 * Calculates Popoviciu's inequality dispersion discount factor in [0.0, 1.0].
 * @override interface implementation vtable proxy
 *
 * @param standardDeviation - Sample standard deviation.
 * @param maxSigma - Theoretical maximum standard deviation (default 50.0).
 * @param gamma - Penalty elasticity factor (default 0.5).
 * @returns Discount multiplier in [0.0, 1.0].
 */
export function nativePopoviciuPenalty(
    standardDeviation: number,
    maxSigma?: number,
    gamma?: number,
): number {
    return nativeCore.calculatePopoviciuDispersionPenalty(standardDeviation, maxSigma, gamma);
}

/**
 * Counts opening and closing curly braces in a line with detailed breakdown.
 *
 * @param line - Text line to inspect.
 * @returns NativeBraceBalance containing opens, closes, and delta.
 * @override interface implementation vtable proxy
 */
export function nativeCountBracesDetailed(line: string): NativeBraceBalance {
    return nativeCore.countBracesDetailed(line);
}

/**
 * Computes transitive closure over a dense boolean adjacency matrix using Warshall's algorithm.
 *
 * @param matrix - Row-major Uint8Array flat buffer of size * size.
 * @param size - Number of vertices in the square matrix.
 * @returns In-place mutated matrix with full reachability.
 * @override interface implementation vtable proxy
 */
export function nativeWarshallClosure(matrix: Uint8Array, size: number): Uint8Array {
    return nativeCore.computeWarshallTransitiveClosure(matrix, size);
}

/**
 * Scans source code for hardcoded credentials and high-entropy sensitive tokens.
 * @override interface implementation vtable proxy
 *
 * @param sourceText - Target code text.
 * @param options - Scanning options.
 * @returns Array of detected NativeSecretFinding items.
 */
export function scanNativeSecrets(
    sourceText: string,
    options?: NativeSecretScanOptions,
): NativeSecretFinding[] {
    return nativeCore.scanSecretsNative(sourceText, options);
}
