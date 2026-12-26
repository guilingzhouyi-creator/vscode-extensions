/**
 * Module: Unit Tests — Shannon Entropy Native Rust Parity & Guards
 * File Path: tests/unit/math/information-entropy-native.test.ts
 * Architecture Role: Verifies ASCII length threshold, UTF-16 surrogate/non-ASCII isolation,
 *   deterministic frequency-order/rounding parity with Rust ops-math, and fail-safe JS fallback.
 * Dependencies & Triggers: Imports calculateShannonEntropy and nativeCore;
 *   executed under vitest (`npm run test:unit` or `npm test`).
 * Responsibilities:
 *   1. Assert short strings (< 24 chars), non-ASCII BMP, and UTF-16 surrogates remain on JS.
 *   2. Assert >= 24-char ASCII inputs (anti-gaming identifiers, long code, varied distributions)
 *      delegate to nativeCore.computeShannonEntropy with exact 2-decimal parity.
 *   3. Assert clean fallback to JS when nativeCore.computeShannonEntropy throws or returns NaN.
 * Exit Semantics & Design Rationale: Deterministic seeded parity checks; no external fixture I/O.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import { calculateShannonEntropy } from '../../../src/core/math/information-entropy';
import { nativeCore } from '../../../src/core/native';

function referenceShannonEntropyJs(text: string): number {
    if (!text || text.length === 0) {
        return 0.0;
    }
    const freqMap = new Map<string, number>();
    for (let i = 0; i < text.length; i += 1) {
        const ch = text[i];
        freqMap.set(ch, (freqMap.get(ch) ?? 0) + 1);
    }
    let entropy = 0.0;
    for (const count of freqMap.values()) {
        const probability = count / text.length;
        entropy -= probability * Math.log2(probability);
    }
    return Math.round(entropy * 100) / 100;
}

function makeSeededRng(seed: number): () => number {
    let state = seed >>> 0;
    return () => {
        state = (state + 0x6d2b79f5) >>> 0;
        let t = Math.imul(state ^ (state >>> 15), 1 | state);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

function makeAntiGamingIdentifierStream(varCount: number, rng: () => number): string {
    const stems = [
        'user',
        'Order',
        'Service',
        'Cache',
        'Buffer',
        'Metric',
        'Policy',
        'Token',
        'Entropy',
        'Index',
    ];
    const parts: string[] = [];
    for (let i = 0; i < varCount; i++) {
        const left = stems[Math.floor(rng() * stems.length)];
        const right = stems[Math.floor(rng() * stems.length)];
        parts.push(`${left.toLowerCase()}${right}${i % 7}`);
    }
    return parts.join('');
}

describe('calculateShannonEntropy native ops-math parity and fallback', () => {
    afterEach(() => {
        vi.restoreAllMocks();
    });

    it('keeps short strings, non-ASCII BMP, and UTF-16 surrogate pairs on pure JS', () => {
        const nativeSpy = vi.spyOn(nativeCore, 'computeShannonEntropy');
        const samples = [
            '',
            'short_ascii_23_chars_ok',
            '你好你好'.repeat(10),
            'αβγδ'.repeat(10),
            '😀😀ab'.repeat(8),
        ];

        for (const sample of samples) {
            expect(calculateShannonEntropy(sample)).toBe(referenceShannonEntropyJs(sample));
        }
        expect(nativeSpy).not.toHaveBeenCalled();
    });

    it('delegates >= 24-char ASCII streams to nativeCore and matches JS reference across edge distributions', () => {
        const rng = makeSeededRng(20261121);
        const samples: string[] = [
            makeAntiGamingIdentifierStream(12, rng),
            makeAntiGamingIdentifierStream(80, rng),
            Array.from({ length: 4096 }, (_, i) =>
                String.fromCharCode(33 + ((i * 37 + (i >> 5)) % 90)),
            ).join(''),
            'z'.repeat(16) + 'm'.repeat(8) + 'a'.repeat(8),
            'a'.repeat(8) + 'm'.repeat(8) + 'z'.repeat(16),
        ];

        for (let caseIdx = 0; caseIdx < 40; caseIdx++) {
            const len = 24 + Math.floor(rng() * 480);
            const alphaSize = 2 + Math.floor(rng() * 90);
            let chars = '';
            for (let i = 0; i < len; i++) {
                chars += String.fromCharCode(32 + Math.floor(rng() * alphaSize));
            }
            samples.push(chars);
        }

        const nativeSpy = vi.spyOn(nativeCore, 'computeShannonEntropy');
        for (const sample of samples) {
            expect(calculateShannonEntropy(sample)).toBe(referenceShannonEntropyJs(sample));
        }
        expect(nativeSpy).toHaveBeenCalledTimes(samples.length);
    });

    it('falls back cleanly to pure JS when nativeCore throws or returns non-finite value', () => {
        const sample = 'userOrderServiceCacheMetricEntropyPolicyTokenBufferGate';
        const expected = referenceShannonEntropyJs(sample);

        const throwSpy = vi
            .spyOn(nativeCore, 'computeShannonEntropy')
            .mockImplementationOnce(() => {
                throw new Error('simulated native entropy fault');
            });
        expect(calculateShannonEntropy(sample)).toBe(expected);
        expect(throwSpy).toHaveBeenCalledTimes(1);
        throwSpy.mockRestore();

        const nanSpy = vi
            .spyOn(nativeCore, 'computeShannonEntropy')
            .mockImplementationOnce(() => Number.NaN);
        expect(calculateShannonEntropy(sample)).toBe(expected);
        expect(nanSpy).toHaveBeenCalledTimes(1);
    });
});
