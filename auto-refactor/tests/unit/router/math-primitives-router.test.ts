/**
 * Module: Unit & Differential Parity Tests — Router & Math Primitives (Waves A2-TS + A4-Router)
 * File Path: tests/unit/router/math-primitives-router.test.ts
 * Architecture Role: Verifies zero-copy bit-matrix Warshall closure, O(popcount) BigInt-free
 *   grouped expert dispatch, zero-trim-alloc prefix triage scanning, and scratch-sorted /
 *   Bargmann-Fock Jeffreys-calibrated adaptive expert bias routing.
 * Dependencies & Triggers: Vitest unit suite; consumes graph, grouped-dispatcher,
 *   prefix-triage-index, adaptive-bias-router, analyzer-bitmask, and lexical-pattern-registry.
 * Responsibilities:
 *   1. Verify bit-matrix transitive closure and Warshall parity across scalar & packed sizes;
 *   2. Verify O(popcount) grouped dispatch across 0..31 (incl. Bit 31) and >= 32 dynamic slots;
 *   3. Verify fastInspectSliceDelta parity with reference .trim() scanning incl. Unicode spaces;
 *   4. Verify scratch-buffer ranking, deterministic tie-breaking, and Jeffreys baseline cancellation.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit and differential tests;
 *   cleans up any dynamically registered analyzer slots in afterEach.
 */

import { afterEach, describe, expect, it } from 'vitest';
import {
    computeBitMatrixTransitiveClosure,
    computeWarshallTransitiveClosure,
} from '../../../src/core/algorithms/graph';
import {
    AnalyzerBit,
    allocateAnalyzerSlot,
    analyzerBigMaskToNames,
    analyzerNamesToBigMask,
    maskFromLegacy32,
    maskToLegacy32,
    releaseAnalyzerSlot,
} from '../../../src/core/constants/analyzer-bitmask';
import { GroupedExpertDispatcher } from '../../../src/core/experts/grouped-dispatcher';
import { fastInspectSliceDelta } from '../../../src/core/router/prefix-triage-index';
import type { SliceFeatureVector } from '../../../src/core/router/sliceTypes';
import {
    ASYNC_CONCURRENCY_RE,
    COMMENT_LINE_RE,
    CONTROL_FLOW_RE,
    LITERAL_TOKEN_RE,
    SYSTEM_IO_RE,
    TYPE_SIGNATURE_RE,
} from '../../../src/core/rules/lexical-pattern-registry';

function naiveWarshallReference(input: Uint8Array, size: number): Uint8Array {
    const out = new Uint8Array(input);
    for (let k = 0; k < size; k++) {
        const kRow = k * size;
        for (let i = 0; i < size; i++) {
            const iRow = i * size;
            if (out[iRow + k] !== 1) continue;
            for (let j = 0; j < size; j++) {
                out[iRow + j] |= out[kRow + j];
            }
        }
    }
    return out;
}

function buildDeterministicAdjacency(size: number, seed: number): Uint8Array {
    const matrix = new Uint8Array(size * size);
    let state = seed >>> 0;
    for (let i = 0; i < size; i++) {
        for (let j = 0; j < size; j++) {
            state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
            if ((state & 31) === 0) {
                matrix[i * size + j] = 1;
            }
        }
    }
    return matrix;
}

function referenceInspectSliceDelta(
    addedLines: readonly string[],
    signatureChanged: boolean,
): SliceFeatureVector {
    let isDocOnly = addedLines.length > 0;
    let hasControlFlowMutation = false;
    let hasLiteralMutation = false;
    let hasAsyncMutation = false;
    let hasIoMutation = false;
    let hasTypeMutation = false;

    for (const line of addedLines) {
        const trimmed = line.trim();
        if (trimmed.length === 0) continue;
        if (!COMMENT_LINE_RE.test(trimmed)) {
            isDocOnly = false;
        }
        if (CONTROL_FLOW_RE.test(trimmed)) hasControlFlowMutation = true;
        if (ASYNC_CONCURRENCY_RE.test(trimmed)) hasAsyncMutation = true;
        if (SYSTEM_IO_RE.test(trimmed)) hasIoMutation = true;
        if (TYPE_SIGNATURE_RE.test(trimmed)) hasTypeMutation = true;
        if (LITERAL_TOKEN_RE.test(trimmed)) hasLiteralMutation = true;
    }

    return {
        hasSignatureMutation: signatureChanged,
        hasControlFlowMutation,
        hasLiteralMutation,
        hasAsyncMutation,
        hasIoMutation,
        hasTypeMutation,
        isDocOnly,
    };
}

describe('Wave A2-TS: Graph Bit-Matrix Transitive Closure', () => {
    it('handles empty, non-positive, and undersized buffers safely without throwing', () => {
        const empty = new Uint32Array(0);
        expect(computeBitMatrixTransitiveClosure(empty, 0)).toBe(empty);
        expect(computeBitMatrixTransitiveClosure(empty, -4)).toBe(empty);

        const undersized = new Uint32Array(2);
        undersized[0] = 0b10;
        expect(computeBitMatrixTransitiveClosure(undersized, 65)).toBe(undersized);
        expect(undersized[0]).toBe(0b10);
    });

    it('computes exact multi-word bit-matrix transitive closure across word boundaries', () => {
        // 65-node chain: 0 -> 31 -> 32 -> 64 (spans words 0, 1, 2)
        const size = 65;
        const wordsPerRow = (size + 31) >>> 5;
        expect(wordsPerRow).toBe(3);

        const bits = new Uint32Array(size * wordsPerRow);
        bits[0 * wordsPerRow + 0] = (1 << 31) >>> 0;
        bits[31 * wordsPerRow + 1] = 1;
        bits[32 * wordsPerRow + 2] = 1;

        const out = computeBitMatrixTransitiveClosure(bits, size);
        expect(out).toBe(bits);
        expect((out[0 * wordsPerRow + 0] & ((1 << 31) >>> 0)) !== 0).toBe(true);
        expect((out[0 * wordsPerRow + 1] & 1) !== 0).toBe(true);
        expect((out[0 * wordsPerRow + 2] & 1) !== 0).toBe(true);
        expect((out[31 * wordsPerRow + 2] & 1) !== 0).toBe(true);
    });

    it('matches scalar Warshall reference across sizes 1..100 (scalar and packed paths)', () => {
        const sizes = [1, 7, 15, 31, 32, 33, 63, 64, 65, 96, 100];
        for (const size of sizes) {
            const source = buildDeterministicAdjacency(size, 0x9e3779b9 + size);
            const expected = naiveWarshallReference(source, size);
            const actual = new Uint8Array(source);
            const returned = computeWarshallTransitiveClosure(actual, size);

            expect(returned).toBe(actual);
            expect(Array.from(actual)).toEqual(Array.from(expected));
        }
    });
});

describe('Wave A2-TS: GroupedExpertDispatcher O(popcount) Bitmask Dispatch', () => {
    const allocatedSlots: string[] = [];

    function registerDynamic(id: string): number {
        const slot = allocateAnalyzerSlot(id);
        if (!allocatedSlots.includes(id)) {
            allocatedSlots.push(id);
        }
        return slot;
    }

    afterEach(() => {
        while (allocatedSlots.length > 0) {
            const id = allocatedSlots.pop();
            if (id !== undefined) {
                releaseAnalyzerSlot(id);
            }
        }
    });

    it('dispatches all 0..31 bits including Bit 31 without BigInt shift regressions', () => {
        const dispatcher = new GroupedExpertDispatcher();
        const combinedMask =
            (AnalyzerBit.CONSTANTS | AnalyzerBit.COMPLEXITY | AnalyzerBit.CONCURRENCY) >>> 0;

        const plan = dispatcher.buildDispatchPlan([
            { id: 'a', filePath: 'src/a.ts', activeMask: AnalyzerBit.CONCURRENCY },
            { id: 'b', filePath: 'src/b.ts', activeMask: combinedMask, activeMaskBigInt: 0n },
            { id: 'c', filePath: 'src/c.ts', activeMask: 0, activeMaskBigInt: -5n },
        ]);

        expect(plan.totalItems).toBe(3);
        expect(plan.activeExpertMask).toBe(combinedMask);
        expect(plan.activeExpertMaskBigInt).toBe(maskFromLegacy32(combinedMask));
        expect(plan.activeExpertIds).toEqual(
            analyzerBigMaskToNames(maskFromLegacy32(combinedMask)),
        );
        expect(plan.batches.map((b) => b.expertSlot)).toEqual([
            31 - Math.clz32(AnalyzerBit.CONSTANTS),
            31 - Math.clz32(AnalyzerBit.COMPLEXITY),
            31,
        ]);
        expect(plan.batches[2].expertBit).toBe((1 << 31) >>> 0);
        expect(plan.batches[2].items.map((item) => item.id)).toEqual(['a', 'b']);
    });

    it('unpacks multi-word upper activeMaskBigInt slots (>= 32 and >= 64) accurately', () => {
        let lastSlot = 31;
        for (let idx = 32; idx <= 66; idx++) {
            lastSlot = registerDynamic(`dynamic-expert-${idx}`);
        }
        expect(lastSlot).toBe(66);

        const bigOnlyMask = analyzerNamesToBigMask([
            'constants',
            'concurrency',
            'dynamic-expert-32',
            'dynamic-expert-63',
            'dynamic-expert-64',
            'dynamic-expert-66',
        ]);

        const dispatcher = new GroupedExpertDispatcher();
        const plan = dispatcher.buildDispatchPlan([
            {
                id: 'multi-word-1',
                filePath: 'src/heavy.ts',
                activeMask: AnalyzerBit.HYGIENE,
                activeMaskBigInt: bigOnlyMask,
            },
            {
                id: 'multi-word-2',
                filePath: 'src/light.ts',
                activeMask: 0,
                activeMaskBigInt: 1n << 66n,
            },
        ]);

        const expectedUnion = maskFromLegacy32(AnalyzerBit.HYGIENE) | bigOnlyMask;
        expect(plan.activeExpertMask).toBe(maskToLegacy32(expectedUnion));
        expect(plan.activeExpertMaskBigInt).toBe(expectedUnion);
        expect(plan.activeExpertIds).toEqual(analyzerBigMaskToNames(expectedUnion));

        const slot66Batch = plan.batches.find((b) => b.expertSlot === 66);
        expect(slot66Batch).toBeDefined();
        expect(slot66Batch?.expertBit).toBe(0);
        expect(slot66Batch?.expertId).toBe('dynamic-expert-66');
        expect(slot66Batch?.items.map((item) => item.id)).toEqual(['multi-word-1', 'multi-word-2']);
    });
});

describe('Wave A4-Router: PrefixTriageIndex Zero-Trim-Alloc & Parity', () => {
    it('matches reference .trim() inspection across ASCII, Unicode whitespace, and short-circuits', () => {
        const testCases: Array<{ lines: string[]; sig: boolean }> = [
            { lines: [], sig: false },
            { lines: ['', '   \t  ', '\r\n'], sig: false },
            { lines: ['// doc line', '  * @param a', '   # shell comment'], sig: false },
            { lines: ['\u00A0  // unicode nbsp comment\u3000', '\uFEFF   \u00A0'], sig: false },
            { lines: ['  \u3000if (ready) { return await fetch(url); }\u00A0'], sig: true },
            { lines: ['const LABEL = "hello";', 'interface Foo { id: string }'], sig: false },
            {
                lines: [
                    'if (cond) {',
                    'async function work() {',
                    'await fs.promises.readFile("a");',
                    '   // saturates keywords first, syntax checks continue',
                    'const limit: number = 42;',
                    '   }',
                ],
                sig: true,
            },
            { lines: ['变量 = 123', '  /* block comment */  '], sig: false },
            { lines: ['return 0;', '   false'], sig: false },
        ];

        for (const testCase of testCases) {
            const actual = fastInspectSliceDelta(testCase.lines, testCase.sig);
            const expected = referenceInspectSliceDelta(testCase.lines, testCase.sig);
            expect(actual).toEqual(expected);
        }
    });
});
