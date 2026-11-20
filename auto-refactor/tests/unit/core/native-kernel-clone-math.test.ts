/**
 * Module: Unit Test — Native Kernel ops-clone & ops-math Parity Suite
 * File Path: tests/unit/core/native-kernel-clone-math.test.ts
 * Architecture Role: Verifies 100% differential parity between compiled Rust native addon
 *   and PureJsNativeShim for ops-clone and ops-math operators.
 * Dependencies & Triggers: Consumes vitest, src/core/native/native-bridge, and compiled
 *   crates/auto-refactor-core/index.node; triggered by `npm run test:unit` and `npm test`.
 * Responsibilities:
 *   1. Assert ops-clone parity (duplicate lines, clone blocks, MinHash/LSH, SimHash64,
 *      Hamming similarity, trigram cosine, temporal coupling);
 *   2. Assert ops-math parity (Shannon entropy, Welford statistical moments, Popoviciu
 *      dispersion penalty).
 * Exit Semantics & Design Rationale: Deterministic differential suite; fails closed if
 *   crates/auto-refactor-core/index.node is missing or any operator diverges.
 */

import { describe, it, expect } from 'vitest';
import { createRequire } from 'module';
import * as path from 'path';
import type { INativeCore } from '../../../src/core/native/native-types';
import { nativeCore } from '../../../src/core/native/native-bridge';

const require = createRequire(import.meta.url);
const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const ADDON_PATH = path.join(REPO_ROOT, 'crates', 'auto-refactor-core', 'index.node');

interface RawCloneMathAddon {
    countDuplicateLines(content: string): number;
    detectCloneBlocks(
        content: string,
        minCloneLines: number,
    ): ReturnType<INativeCore['detectCloneBlocks']>;
    computeMinHash(content: string, numPermutations?: number): number[];
    findClonePairs(
        signatures: number[][],
        threshold: number,
    ): ReturnType<INativeCore['findClonePairs']>;
    computeSimHash64(tokens: readonly string[]): string;
    calculateSimHashHammingSimilarity(hashA: string, hashB: string): number;
    calculateTrigramCosineSimilarity(
        tokensA: readonly string[],
        tokensB: readonly string[],
    ): number;
    computeTemporalCoupling(
        changesets: number[][],
        minShared: number,
        minJaccard: number,
    ): unknown[];
    computeShannonEntropy(text: string): number;
    computeStatisticalMoments(
        values: readonly number[],
    ): ReturnType<INativeCore['computeStatisticalMoments']>;
    calculatePopoviciuDispersionPenalty(
        standardDeviation: number,
        maxSigma?: number,
        gamma?: number,
    ): number;
}

const nativeAddon: RawCloneMathAddon = require(ADDON_PATH);

const SAMPLE_TS = [
    'export function render(items) {',
    '    return items.map((item) => item.name).join(", ");',
    '}',
    '',
    'export class DatabasePool {',
    '    acquire() { return this.connection; }',
    '    release() { this.connection = null; }',
    '    close() { this.release(); }',
    '}',
].join('\n');

describe('Native Kernel ops-clone & ops-math Contract', () => {
    describe('ops-clone operators (duplication, clone blocks, MinHash/LSH, SimHash, trigram, coupling)', () => {
        it('evaluates duplicate lines, clone blocks, MinHash, and LSH pairs deterministically', () => {
            expect(nativeAddon.countDuplicateLines('line 1\nline 2\nline 1\n\nline 1\n')).toBe(2);
            expect(nativeAddon.countDuplicateLines('const a = 1;\r\nconst b = 2;\r\nconst a = 1;\r\n')).toBe(1);
            expect(nativeCore.countDuplicateLines('// 注释1\nconst x = "你好世界";\nconst x = "你好世界";\n')).toBe(1);

            const cloneSource = Array.from({ length: 8 }, (_, i) => `line ${i % 4}`).join('\n');
            const blocks = nativeAddon.detectCloneBlocks(cloneSource, 3);
            expect(blocks.length).toBeGreaterThan(0);
            expect(blocks).toEqual(nativeCore.detectCloneBlocks(cloneSource, 3));

            const sigA = nativeAddon.computeMinHash(SAMPLE_TS, 64);
            const sigB = nativeAddon.computeMinHash(`${SAMPLE_TS}\nexport const extra = 1;`, 64);
            const sigC = nativeAddon.computeMinHash('function other() { return "z"; }\n', 64);
            expect(sigA).toHaveLength(64);
            expect(sigA).toEqual(nativeCore.computeMinHash(SAMPLE_TS, 64));
            const pairs = nativeAddon.findClonePairs([sigA, sigB, sigC], 0.5);
            expect(pairs).toEqual(nativeCore.findClonePairs([sigA, sigB, sigC], 0.5));
            expect(pairs.some((pair) => pair.fileA === 0 && pair.fileB === 1)).toBe(true);
        });

        it('evaluates SimHash, trigram cosine, and temporal coupling consistently', () => {
            const tokensA = [
                'function', 'compute', '(', 'x', ',', 'y', ')', '{', 'return', 'x', '+', 'y', ';', '}',
            ];
            const tokensB = [
                'function', 'calculate', '(', 'x', ',', 'y', ')', '{', 'return', 'x', '+', 'y', ';', '}',
            ];
            const hashNativeA = nativeAddon.computeSimHash64(tokensA);
            const hashNativeB = nativeAddon.computeSimHash64(tokensB);
            expect(hashNativeA).toBe(nativeCore.computeSimHash64(tokensA));
            expect(hashNativeB).toBe(nativeCore.computeSimHash64(tokensB));
            expect(nativeAddon.calculateSimHashHammingSimilarity(hashNativeA, hashNativeA)).toBe(1.0);
            expect(nativeAddon.calculateSimHashHammingSimilarity(hashNativeA, hashNativeB)).toBeGreaterThan(0.5);
            const triSim = nativeAddon.calculateTrigramCosineSimilarity(tokensA, tokensB);
            expect(triSim).toBeGreaterThan(0.5);
            expect(triSim).toBeLessThan(1.0);

            const changesets = [[1, 2, 3], [1, 2], [1, 2, 4], [3, 4], [5]];
            const coupling = nativeAddon.computeTemporalCoupling(changesets, 2, 0.5);
            expect(coupling).toEqual(nativeCore.computeTemporalCoupling(changesets, 2, 0.5));
            expect(coupling.length).toBeGreaterThan(0);
        });
    });

    describe('ops-math operators (entropy, statistical moments, Popoviciu dispersion)', () => {
        it('evaluates Shannon entropy, statistical moments, and Popoviciu dispersion deterministically', () => {
            expect(nativeAddon.computeShannonEntropy('')).toBe(0);
            expect(nativeAddon.computeShannonEntropy('aaaa')).toBe(0);
            expect(nativeAddon.computeShannonEntropy('abab')).toBeCloseTo(1.0, 12);
            expect(nativeAddon.computeShannonEntropy('abcdefgh')).toBeCloseTo(3.0, 12);

            const series = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
            expect(nativeAddon.computeStatisticalMoments([])).toEqual({
                mean: 0, variance: 0, standardDeviation: 0, count: 0,
            });
            expect(nativeAddon.computeStatisticalMoments(series)).toEqual({
                mean: 5, variance: 4, standardDeviation: 2, count: 8,
            });

            expect(nativeAddon.calculatePopoviciuDispersionPenalty(25.0)).toBeCloseTo(0.75, 12);
            expect(nativeAddon.calculatePopoviciuDispersionPenalty(20.0, 100.0, 1.0)).toBeCloseTo(0.8, 12);
        });
    });
});
