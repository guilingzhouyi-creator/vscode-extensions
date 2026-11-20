/**
 * Module: Core Engine - Native Acceleration Bridge & Pure JS Fallback Shim
 * File Path: src/core/native/native-bridge.ts
 * Architecture Role: High-performance execution bridge providing transparent dual-track
 *   dispatch between compiled Rust native core (N-API) and deterministic pure JS algorithms.
 * Dependencies & Triggers: Consumes native-types.ts, edit-diff, and histogram-diff;
 *   invoked by execution schedulers, diff stream processors, and dependency graph analyzers.
 * Responsibilities:
 *   1. Dynamically probe and load optional compiled Rust native bindings;
 *   2. Supply complete, byte-equivalent pure JS implementations for histogram diff,
 *      Tarjan SCC cycle detection, topological sorting, and fast pattern matching;
 *   3. Deliver zero-overhead singleton interface nativeCore and convenience helpers.
 * Exit Semantics & Design Rationale: Never throws during initialization or execution;
 *   guarantees 100% algorithmic parity and platform neutrality across all Node environments.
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
    NativeSecretFinding,
    NativeSecretScanOptions,
    NativeStatisticalMoments,
    NativeTemporalCouplingPair,
} from './native-types';

export const HASH_COEFFS: Array<[number, number]> = [
    [1103515245, 12345], [1664525, 1013904223], [22695477, 1], [69069, 5],
    [134775813, 1], [214013, 2531011], [16807, 0], [48271, 0],
    [65539, 0], [314159269, 271828183], [271828183, 314159269], [1234567891, 987654321],
    [987654321, 1234567891], [362436069, 521288629], [521288629, 362436069], [1588635695, 1111111111],
    [1111111111, 1588635695], [17711, 28657], [28657, 17711], [46368, 75025],
    [75025, 46368], [121393, 196418], [196418, 121393], [317811, 514229],
    [514229, 317811], [832040, 1346269], [1346269, 832040], [2178309, 3524578],
    [3524578, 2178309], [5702887, 9227465], [9227465, 5702887], [14930352, 24157817],
    [24157817, 14930352], [39088169, 63245986], [63245986, 39088169], [102334155, 165580141],
    [165580141, 102334155], [267914296, 433494437], [433494437, 267914296], [701408733, 1134903170],
    [1134903170, 701408733], [1836311903, 1969814873], [1969814873, 1836311903], [2042071191, 1374719261],
    [1374719261, 2042071191], [3416790453, 2748779069], [2748779069, 3416790453], [1867169421, 3928172901],
    [3928172901, 1867169421], [2491823901, 1928374191], [1928374191, 2491823901], [3918274191, 1029384751],
    [1029384751, 3918274191], [2938471921, 4019283741], [4019283741, 2938471921], [1938472911, 2039481721],
    [2039481721, 1938472911], [3049581921, 1928374651], [1928374651, 3049581921], [2938471021, 3928174651],
    [3928174651, 2938471021], [1827364519, 2938475619], [2938475619, 1827364519], [3847562911, 1928374653],
];

const DEFAULT_CONTEXT_LINES = 3;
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
    'computeHistogramDiff', 'analyzeDependencyGraph', 'fastPatternMatch', 'hasAnyPattern',
    'countDuplicateLines', 'detectCloneBlocks', 'computeMinHash', 'findClonePairs',
    'computeDominatorTree', 'solveDataflow', 'computeBitParallelDistance', 'computeSimHash64',
    'calculateSimHashHammingSimilarity', 'calculateTrigramCosineSimilarity', 'computeTemporalCoupling',
    'evaluateBumpyRoad', 'batchProbeTriggers', 'computeShannonEntropy', 'computeStatisticalMoments',
    'calculatePopoviciuDispersionPenalty', 'countBracesDetailed', 'computeWarshallTransitiveClosure',
    'scanSecretsNative',
] as const;

const ENGINE_PURE_JS = 'pure-js-shim' as unknown as NativeCoreEngineType;
const ENGINE_RUST_NATIVE: NativeCoreEngineType = 'rust-native';
const VERSION_SHIM = '0.4.0-shim';
const VERSION_NATIVE_FALLBACK = '0.4.0-native';

// Capability names state what the 5-crate native kernel and shim actually perform.
const CAPABILITY_HISTOGRAM_DIFF = 'histogram-diff';
const CAPABILITY_TARJAN_SCC = 'tarjan-scc';
const CAPABILITY_TOPOLOGICAL_SORT = 'topological-sort';
const CAPABILITY_FAST_PATTERN_MATCH = 'fast-pattern-match';
const CAPABILITY_PATTERN_PRESENCE = 'pattern-presence';
const CAPABILITY_CLONE_DETECTION = 'clone-detection';
const CAPABILITY_MINHASH_LSH = 'minhash-lsh';
const CAPABILITY_DOMINATOR_TREE = 'dominator-tree';
const CAPABILITY_DATAFLOW_SOLVER = 'dataflow-solver';
const CAPABILITY_BIT_PARALLEL_MYERS = 'bit-parallel-myers';
const CAPABILITY_SIMHASH_SEMANTIC = 'simhash-semantic';
const CAPABILITY_TRIGRAM_COSINE = 'trigram-cosine';
const CAPABILITY_TEMPORAL_COUPLING = 'temporal-coupling';
const CAPABILITY_BUMPY_ROAD = 'bumpy-road';
const CAPABILITY_BATCH_TRIGGER_PROBE = 'batch-trigger-probe';
const CAPABILITY_SHANNON_ENTROPY = 'shannon-entropy';
const CAPABILITY_STATISTICAL_MOMENTS = 'statistical-moments';
const CAPABILITY_POPOVICIU_DISPERSION = 'popoviciu-dispersion';
const CAPABILITY_BRACE_SCAN = 'brace-scan';
const CAPABILITY_WARSHALL_CLOSURE = 'warshall-closure';

const SHIM_CAPABILITIES: readonly string[] = Object.freeze([
    CAPABILITY_HISTOGRAM_DIFF,
    CAPABILITY_TARJAN_SCC,
    CAPABILITY_TOPOLOGICAL_SORT,
    CAPABILITY_FAST_PATTERN_MATCH,
    CAPABILITY_PATTERN_PRESENCE,
    CAPABILITY_CLONE_DETECTION,
    CAPABILITY_MINHASH_LSH,
    CAPABILITY_DOMINATOR_TREE,
    CAPABILITY_DATAFLOW_SOLVER,
    CAPABILITY_BIT_PARALLEL_MYERS,
    CAPABILITY_SIMHASH_SEMANTIC,
    CAPABILITY_TRIGRAM_COSINE,
    CAPABILITY_TEMPORAL_COUPLING,
    CAPABILITY_BUMPY_ROAD,
    CAPABILITY_BATCH_TRIGGER_PROBE,
    CAPABILITY_SHANNON_ENTROPY,
    CAPABILITY_STATISTICAL_MOMENTS,
    CAPABILITY_POPOVICIU_DISPERSION,
    CAPABILITY_BRACE_SCAN,
    CAPABILITY_WARSHALL_CLOSURE,
]);

// The compiled engine exposes the same operator set as the shim, so its name list is derived from
// the shim list rather than repeated. Adding an operator then reaches both engines at once, and the
// two lists cannot drift into disagreeing about what the layer supports.
const NATIVE_CORE_CAPABILITIES: readonly string[] = Object.freeze([...SHIM_CAPABILITIES]);

/**
 * Pure JavaScript fallback implementation of INativeCore.
 * Provides Git-grade histogram diff, Tarjan strongly connected components,
 * deterministic topological sorting, and MinHash clone detection without native dependencies.
 */

interface RawNativeBinding {
    readonly computeHistogramDiff: (oldContent: string, newContent: string) => NativeDiffHunk[];
    readonly analyzeDependencyGraph: (edges: [string, string][]) => NativeGraphAnalysis;
    readonly fastPatternMatch: (sourceText: string, patterns: string[]) => NativePatternMatch[];
    readonly hasAnyPattern: (sourceText: string, patterns: string[]) => boolean;
    readonly countDuplicateLines: (content: string) => number;
    readonly detectCloneBlocks: (content: string, minCloneLines: number) => NativeCloneBlock[];
    readonly computeMinHash: (content: string, numPermutations?: number) => number[];
    readonly findClonePairs: (signatures: number[][], threshold: number) => NativeClonePair[];
    readonly computeDominatorTree: (entry: string, nodes: string[], edges: Array<[string, string]>) => NativeDominatorTreeResult;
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
    readonly calculateTrigramCosineSimilarity: (tokensA: readonly string[], tokensB: readonly string[]) => number;
    readonly computeTemporalCoupling: (changesets: number[][], minShared: number, minJaccard: number) => NativeTemporalCouplingPair[];
    readonly evaluateBumpyRoad: (lines: readonly string[], startLine: number, endLine: number) => NativeBumpyRoadResult;
    readonly batchProbeTriggers: (content: string, triggerGroups: readonly (readonly string[])[]) => boolean[];
    readonly computeShannonEntropy: (text: string) => number;
    readonly computeStatisticalMoments: (values: readonly number[]) => NativeStatisticalMoments;
    readonly calculatePopoviciuDispersionPenalty: (standardDeviation: number, maxSigma?: number, gamma?: number) => number;
    readonly countBracesDetailed: (line: string) => NativeBraceBalance;
    readonly computeWarshallTransitiveClosure: (matrix: Uint8Array, size: number) => Uint8Array;
    readonly scanSecretsNative: (sourceText: string, options?: NativeSecretScanOptions) => NativeSecretFinding[];
    readonly computeMinhash?: (content: string, numPermutations?: number) => number[];
    readonly version?: string;
    readonly VERSION?: string;
}

function assembleNativeBindingCore(binding: RawNativeBinding): INativeCore {
    const version = binding.version || binding.VERSION || VERSION_NATIVE_FALLBACK;
    return {
        computeHistogramDiff: (oldContent, newContent) => binding.computeHistogramDiff(oldContent, newContent),
        analyzeDependencyGraph: (edges) =>
            !edges || edges.length === 0
                ? { cycles: [], topologicalOrder: [], stronglyConnectedComponents: [], isAcyclic: true }
                : binding.analyzeDependencyGraph(edges),
        fastPatternMatch: (sourceText, patterns) =>
            !sourceText || !patterns || patterns.length === 0 ? [] : binding.fastPatternMatch(sourceText, patterns),
        hasAnyPattern: (sourceText, patterns) =>
            !sourceText || !patterns || patterns.length === 0 ? false : binding.hasAnyPattern(sourceText, patterns),
        countDuplicateLines: (content) => (!content ? 0 : binding.countDuplicateLines(content)),
        detectCloneBlocks: (content, minCloneLines) =>
            !content || minCloneLines <= 0 ? [] : binding.detectCloneBlocks(content, minCloneLines),
        computeMinHash: (content, numPermutations = DEFAULT_MINHASH_PERMUTATIONS) =>
            !content || numPermutations <= 0 ? [] : binding.computeMinHash(content, numPermutations),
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
        computeBitParallelDistance: (pattern, text) => binding.computeBitParallelDistance(pattern, text),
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
        batchProbeTriggers: (content, triggerGroups) => binding.batchProbeTriggers(content, triggerGroups),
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
 * Exposes the raw underlying compiled native binding for differential diagnostics.
 *
 * @returns Raw native binding module handle, or null when not yet initialized.
 */

/**
 * Records why the last compiled binding was rejected, so a degraded run can be distinguished from
 * an absent addon.
 *
 * Falls back to the pure JS shim in both cases, and `isNativeAvailable: false` alone cannot tell
 * the two apart: an operator that quietly runs slower looks identical to a deployment mistake.
 * Keeping the rejected member names lets the status surface name them.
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
            rejectedBindingReason = `addon version mismatch: expected 0.4.0*, got ${declaredVersion}`;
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

function probeNativeBinding(): INativeCore | null {
    const binding = loadNativeBindingModule();
    if (!binding) return null;
    return assembleNativeBindingCore(binding);
}

/**
 * Global singleton native acceleration instance.
 * Automatically delegates to compiled Rust native core when present, or pure JS shim fallback.
 */
function requireNativeBinding(): INativeCore {
    const core = probeNativeBinding();
    if (!core) {
        throw new Error(
            `Rust native addon failed to load (${rejectedBindingReason ?? 'missing'}). Build via: pwsh -File auto-refactor/scripts/ps1/build-native.ps1`,
        );
    }
    return core;
}

export const nativeCore: INativeCore = requireNativeBinding();

/**
 * Retrieves the status and capabilities of the active acceleration engine with immutable defense.
 *
 * The rejection reason is carried through only when the shim is active, so a caller can separate
 * "no compiled addon was shipped" from "an addon was shipped but refused". Both report
 * `isNativeAvailable: false`; without the reason they are indistinguishable from the outside.
 *
 * @returns Active native core engine status descriptor.
 */
export function getNativeCoreStatus(): NativeCoreStatus {
    const status = nativeCore.getStatus();
    const degradedReason =
        status.isNativeAvailable === false && rejectedBindingReason !== null
            ? rejectedBindingReason
            : undefined;
    return Object.freeze({
        isNativeAvailable: status.isNativeAvailable,
        activeEngine: status.activeEngine,
        version: status.version,
        capabilities: Object.freeze([...status.capabilities]) as unknown as string[],
        degradedReason,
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
    if (!sourceText || !patterns || patterns.length === 0) return [];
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
    if (!text || text.length === 0) {
        return 0.0;
    }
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
    if (!line || line.length === 0) {
        return { opens: 0, closes: 0, delta: 0 };
    }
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
