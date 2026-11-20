/**
 * Module: Core Intelligence — 3-gram Semantic Vector & SWAR SimHash Engine
 * File Path: src/core/intelligence/semantic-vector.ts
 * Architecture Role: High-level semantic similarity facade delegating SimHash-64 and
 *   token-array trigram cosine similarity to nativeCore, sharing pure trigram map helpers
 *   from native-shims-clone, and evaluating orphan inlining utility.
 * Dependencies & Triggers: Delegates to ../native/native-bridge and ../native/native-shims-clone;
 *   utilized by semantic similarity analyzers and refactoring recommendation engines.
 * Responsibilities: Re-export 3-gram feature extraction; delegate SimHash-64, Hamming similarity,
 *   and token-array trigram cosine similarity to nativeCore; evaluate single-use orphan function
 *   inlining payoff utility.
 * Exit Semantics & Design Rationale: Single-source delegation avoids triple implementations
 *   while preserving BigInt SimHash and Map-based trigram APIs; never throws on empty inputs;
 *   strictly conforms to algebraic inlining utility specification.
 */

import { nativeCore } from '../native/native-bridge';
import {
    extractTokenTrigrams,
    calculateTrigramMapCosineSimilarity,
} from '../native/native-shims-clone';

export { extractTokenTrigrams };

/**
 * Parameters for calculating orphan inline utility payoff.
 */
export interface InliningUtilityParams {
    readonly cosSim: number;
    readonly childEloc: number;
    readonly sharedScopeVarsCount: number;
    readonly childParamCount: number;
}

/** 64-bit bitmask. */
const MASK_64 = 0xffffffffffffffffn;
const HEX_WIDTH_64 = 16;

function formatSimHash64Hex(hash: bigint): string {
    return `0x${(hash & MASK_64).toString(16).padStart(HEX_WIDTH_64, '0')}`;
}

/**
 * Calculate cosine similarity between two 3-gram frequency vectors or token sequences.
 *
 * CosSim(A, B) = (A \cdot B) / (||A|| * ||B||)
 *
 * @param vecA First frequency vector or token sequence.
 * @param vecB Second frequency vector or token sequence.
 * @returns Cosine similarity in [0.0, 1.0].
 */
export function calculateTrigramCosineSimilarity(
    vecA: ReadonlyMap<string, number>,
    vecB: ReadonlyMap<string, number>,
): number;
/**
 * Calculate cosine similarity between two 3-gram token sequences.
 *
 * @param tokensA First token sequence.
 * @param tokensB Second token sequence.
 * @returns Cosine similarity in [0.0, 1.0].
 */
export function calculateTrigramCosineSimilarity(
    tokensA: readonly string[],
    tokensB: readonly string[],
): number;
/**
 * Calculate cosine similarity between two 3-gram frequency vectors or token sequences.
 *
 * @param inputA First frequency vector or token sequence.
 * @param inputB Second frequency vector or token sequence.
 * @returns Cosine similarity in [0.0, 1.0].
 */
export function calculateTrigramCosineSimilarity(
    inputA: ReadonlyMap<string, number> | readonly string[],
    inputB: ReadonlyMap<string, number> | readonly string[],
): number {
    if (Array.isArray(inputA) && Array.isArray(inputB)) {
        return nativeCore.calculateTrigramCosineSimilarity(inputA, inputB);
    }
    return calculateTrigramMapCosineSimilarity(
        inputA as ReadonlyMap<string, number>,
        inputB as ReadonlyMap<string, number>,
    );
}

/**
 * Compute 64-bit SimHash fingerprint from tokens via nativeCore.
 *
 * @param tokens Array of token strings.
 * @returns 64-bit BigInt SimHash fingerprint.
 */
export function computeSimHash64(tokens: readonly string[]): bigint {
    if (tokens.length === 0) {
        return 0n;
    }
    return BigInt(`0x${nativeCore.computeSimHash64(tokens)}`);
}

/**
 * Calculate SimHash Hamming similarity via nativeCore.
 *
 * Similarity = 1.0 - popcount(hashA ^ hashB) / 64.0
 *
 * @param hashA First 64-bit SimHash.
 * @param hashB Second 64-bit SimHash.
 * @returns Hamming similarity score in [0.0, 1.0].
 */
export function calculateSimHashHammingSimilarity(hashA: bigint, hashB: bigint): number {
    if (((hashA ^ hashB) & MASK_64) === 0n) {
        return 1.0;
    }
    return nativeCore.calculateSimHashHammingSimilarity(
        formatSimHash64Hex(hashA),
        formatSimHash64Hex(hashB),
    );
}

/**
 * Calculate single-use orphan function inlining payoff utility.
 *
 * Strict Formula:
 *   U_{inline} = CosSim * (1 - childEloc / 8) * ((sharedVars + 1) / (childParams + 1))
 *
 * @param params Inlining parameters (cosSim, childEloc, sharedScopeVarsCount, childParamCount).
 * @returns Algebraic inlining utility value (positive = beneficial, negative = unfavorable).
 */
export function calculateInliningUtility(params: InliningUtilityParams): number {
    const cosSim = Math.min(1.0, Math.max(0.0, Number.isFinite(params.cosSim) ? params.cosSim : 0));
    const childEloc = Math.max(0, Number.isFinite(params.childEloc) ? params.childEloc : 0);
    const sharedVars = Math.max(
        0,
        Number.isFinite(params.sharedScopeVarsCount) ? params.sharedScopeVarsCount : 0,
    );
    const childParams = Math.max(
        0,
        Number.isFinite(params.childParamCount) ? params.childParamCount : 0,
    );

    const sizeFactor = 1.0 - childEloc / 8.0;
    const scopeRatio = (sharedVars + 1.0) / (childParams + 1.0);
    const utility = cosSim * sizeFactor * scopeRatio;

    return Math.round(utility * 1e6) / 1e6;
}
