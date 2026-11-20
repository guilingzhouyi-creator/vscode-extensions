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
import { PureJsNativeShim } from '../../../src/core/native/native-bridge';

const require = createRequire(import.meta.url);
const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const ADDON_PATH = path.join(REPO_ROOT, 'crates', 'auto-refactor-core', 'index.node');

interface RawCloneMathAddon {
    countDuplicateLines(content: string): number;
    detectCloneBlocks(
        content: string,
        minCloneLines: number,
    ): ReturnType<PureJsNativeShim['detectCloneBlocks']>;
    computeMinHash(content: string, numPermutations?: number): number[];
    findClonePairs(
        signatures: number[][],
        threshold: number,
    ): ReturnType<PureJsNativeShim['findClonePairs']>;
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
    ): ReturnType<PureJsNativeShim['computeStatisticalMoments']>;
    calculatePopoviciuDispersionPenalty(
        standardDeviation: number,
        maxSigma?: number,
        gamma?: number,
    ): number;
}

const shim = new PureJsNativeShim();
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

describe('Native Kernel ops-clone & ops-math Differential Parity', () => {
    describe('ops-clone parity (duplication, clone blocks, MinHash/LSH, SimHash, trigram, coupling)', () => {
        it('matches PureJsNativeShim on duplicate lines, clone blocks, MinHash, and LSH pairs', () => {
            const dupSamples = [
                'line 1\nline 2\nline 1\n\nline 1\n',
                'const a = 1;\r\nconst b = 2;\r\nconst a = 1;\r\n',
                'function foo() {\n  return 42;\n}\n\nfunction foo() {\n  return 42;\n}\n',
                '// 注释1\nconst x = "你好世界";\nconst x = "你好世界";\n',
            ];
            for (const sample of dupSamples) {
                expect(nativeAddon.countDuplicateLines(sample)).toBe(
                    shim.countDuplicateLines(sample),
                );
            }

            const cloneSource = Array.from({ length: 8 }, (_, i) => `line ${i % 4}`).join('\n');
            expect(nativeAddon.detectCloneBlocks(cloneSource, 3)).toEqual(
                shim.detectCloneBlocks(cloneSource, 3),
            );

            const sigA = nativeAddon.computeMinHash(SAMPLE_TS, 64);
            const sigB = nativeAddon.computeMinHash(`${SAMPLE_TS}\nexport const extra = 1;`, 64);
            const sigC = nativeAddon.computeMinHash('function other() { return "z"; }\n', 64);
            expect(sigA).toEqual(shim.computeMinHash(SAMPLE_TS, 64));
            expect(nativeAddon.findClonePairs([sigA, sigB, sigC], 0.5)).toEqual(
                shim.findClonePairs([sigA, sigB, sigC], 0.5),
            );
        });

        it('matches PureJsNativeShim on SimHash, trigram cosine, and temporal coupling', () => {
            const tokensA = [
                'function',
                'compute',
                '(',
                'x',
                ',',
                'y',
                ')',
                '{',
                'return',
                'x',
                '+',
                'y',
                ';',
                '}',
            ];
            const tokensB = [
                'function',
                'calculate',
                '(',
                'x',
                ',',
                'y',
                ')',
                '{',
                'return',
                'x',
                '+',
                'y',
                ';',
                '}',
            ];
            const hashNativeA = nativeAddon.computeSimHash64(tokensA);
            const hashNativeB = nativeAddon.computeSimHash64(tokensB);
            expect(hashNativeA).toBe(shim.computeSimHash64(tokensA));
            expect(hashNativeB).toBe(shim.computeSimHash64(tokensB));
            expect(nativeAddon.calculateSimHashHammingSimilarity(hashNativeA, hashNativeB)).toBe(
                shim.calculateSimHashHammingSimilarity(hashNativeA, hashNativeB),
            );
            expect(nativeAddon.calculateTrigramCosineSimilarity(tokensA, tokensB)).toBeCloseTo(
                shim.calculateTrigramCosineSimilarity(tokensA, tokensB),
                12,
            );

            const changesets = [[1, 2, 3], [1, 2], [1, 2, 4], [3, 4], [5]];
            expect(nativeAddon.computeTemporalCoupling(changesets, 2, 0.5)).toEqual(
                shim.computeTemporalCoupling(changesets, 2, 0.5),
            );
            expect(nativeAddon.computeTemporalCoupling(changesets, 1, 0.2)).toEqual(
                shim.computeTemporalCoupling(changesets, 1, 0.2),
            );
        });
    });

    describe('ops-math parity (entropy, statistical moments, Popoviciu dispersion)', () => {
        it('matches PureJsNativeShim on all mathematical operators', () => {
            for (const text of ['', 'aaaa', 'abab', 'abcdefgh', SAMPLE_TS.repeat(80)]) {
                expect(nativeAddon.computeShannonEntropy(text)).toBeCloseTo(
                    shim.computeShannonEntropy(text),
                    12,
                );
            }

            const series = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
            expect(nativeAddon.computeStatisticalMoments([])).toEqual(
                shim.computeStatisticalMoments([]),
            );
            expect(nativeAddon.computeStatisticalMoments(series)).toEqual(
                shim.computeStatisticalMoments(series),
            );

            expect(nativeAddon.calculatePopoviciuDispersionPenalty(25.0)).toBeCloseTo(
                shim.calculatePopoviciuDispersionPenalty(25.0),
                12,
            );
            expect(nativeAddon.calculatePopoviciuDispersionPenalty(20.0, 100.0, 1.0)).toBeCloseTo(
                shim.calculatePopoviciuDispersionPenalty(20.0, 100.0, 1.0),
                12,
            );
        });
    });
});
