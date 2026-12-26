/**
 * Module: Unit Tests — Semantic ELOC & Block Fingerprint De-duplication
 * File Path: tests/unit/governance/validate-semantic-eloc.test.ts
 * Architecture Role: Verifies AST block fingerprint invariance across comments/whitespace,
 *   unique ELOC deduplication, and semantic delta classification categories.
 * Dependencies & Triggers: Imports BlockFingerprintCache, computeNormalizedFingerprint,
 *   extractBlockFingerprints, and classifySemanticDelta; executed under vitest.
 * Responsibilities:
 *   1. Assert comment and formatting invariance vs semantic logic divergence.
 *   2. Assert BlockFingerprintCache suppresses duplicate unique ELOC on re-scans.
 *   3. Assert pure-relocation, pure-cosmetic, pure-semantic, and mixed delta classification.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic unit tests.
 */

import { describe, expect, it } from 'vitest';
import {
    BlockFingerprintCache,
    computeNormalizedFingerprint,
    extractBlockFingerprints,
} from '../../../src/core/trajectory/block-fingerprint-cache';
import { classifySemanticDelta } from '../../../src/core/diff/semantic-delta-classifier';

const SAMPLE_CODE_A = `
    function calculateTotal(items: number[]): number {
        // Compute the sum of items
        let sum = 0;
        for (const item of items) {
            sum += item;
        }
        return sum;
    }
`;

const SAMPLE_CODE_B = `
    function calculateTotal(items: number[]): number {
        /* Block comment */
        let sum = 0;
        for (const item of items) {
            sum += item;
        }
        return sum;
    }
`;

const SAMPLE_CODE_C = `
    function calculateTotal(items: number[]): number {
        let sum = 0;
        for (const item of items) {
            sum += item * 2; // altered logic
        }
        return sum;
    }
`;

describe('Semantic ELOC & Block Fingerprint Validation', () => {
    it('normalizes block fingerprints invariantly across comments and whitespace', () => {
        const fpA = computeNormalizedFingerprint(SAMPLE_CODE_A);
        const fpB = computeNormalizedFingerprint(SAMPLE_CODE_B);
        const fpC = computeNormalizedFingerprint(SAMPLE_CODE_C);

        expect(fpA).toBe(fpB);
        expect(fpA).not.toBe(fpC);
    });

    it('deduplicates unique ELOC across repeated scans in BlockFingerprintCache', () => {
        const cache = new BlockFingerprintCache();
        const firstScan = cache.recordAndDeduplicate(
            extractBlockFingerprints('src/math.ts', SAMPLE_CODE_A),
        );
        expect(firstScan.newBlocksCount).toBe(1);
        expect(firstScan.duplicateBlocksCount).toBe(0);
        expect(cache.getTotalUniqueEloc()).toBe(firstScan.uniqueElocIncrement);

        const secondScan = cache.recordAndDeduplicate(
            extractBlockFingerprints('src/math.ts', SAMPLE_CODE_A),
        );
        expect(secondScan.newBlocksCount).toBe(0);
        expect(secondScan.duplicateBlocksCount).toBe(1);
        expect(secondScan.uniqueElocIncrement).toBe(0);
    });

    it('classifies pure constant relocation, pure cosmetic, pure semantic, and mixed deltas', () => {
        const reloc = classifySemanticDelta(
            'src/constants.ts',
            'export const MAX_RETRY = 5;\nexport const TIMEOUT_MS = 3000;\nfunction helper() { return 42; }',
            'function helper() { return 42; }\nexport const MAX_RETRY = 5;\nexport const TIMEOUT_MS = 3000;',
        );
        expect(reloc.category).toBe('pure-relocation');
        expect(reloc.counters.semantic).toBe(0);
        expect(reloc.counters.relocated).toBeGreaterThan(0);

        const cosmetic = classifySemanticDelta(
            'src/process.ts',
            'function process(x: number): number {\n    return x * 2;\n}',
            '// Helpful comment\n// Extra note\nfunction process(x: number): number {\n    return x * 2;\n}',
        );
        expect(cosmetic.category).toBe('pure-cosmetic');
        expect(cosmetic.counters.semantic).toBe(0);
        expect(cosmetic.counters.cosmetic).toBeGreaterThan(0);

        const semantic = classifySemanticDelta(
            'src/validate.ts',
            'function validate(num: number): boolean {\n    return num >= 0;\n}',
            'function validate(num: number): boolean {\n    return num >= 0 && num <= 100 && Number.isFinite(num);\n}',
        );
        expect(semantic.category).toBe('pure-semantic');
        expect(semantic.counters.semantic).toBeGreaterThan(0);
        expect(semantic.counters.relocated).toBe(0);

        const mixed = classifySemanticDelta(
            'src/mixed.ts',
            'const LIMIT = 10;\nfunction compute(val: number): number {\n    return val + LIMIT;\n}',
            '// Updated formula\nfunction compute(val: number): number {\n    return val * 2 + LIMIT;\n}\nconst LIMIT = 10;',
        );
        expect(mixed.category).toBe('mixed');
        expect(mixed.counters.semantic).toBeGreaterThan(0);
        expect(mixed.counters.cosmetic > 0 || mixed.counters.relocated > 0).toBe(true);
    });
});
