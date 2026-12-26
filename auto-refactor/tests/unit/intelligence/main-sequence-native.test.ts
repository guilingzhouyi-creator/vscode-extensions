/**
 * Module: Unit Tests — Main Sequence Native Warshall Closure Parity
 * File Path: tests/unit/intelligence/main-sequence-native.test.ts
 * Architecture Role: Verifies threshold routing, 0/1 NxN buffer parity, and fail-safe JS fallback
 *   when computePropagationCost delegates Warshall transitive closure to Rust ops-graph.
 * Dependencies & Triggers: Imports computePropagationCost, nativeCore, and JS reference
 *   computeWarshallTransitiveClosure; executed under vitest (`npm run test:unit` or `npm test`).
 * Responsibilities:
 *   1. Assert sub-cutoff graphs (N < 12) remain on pure JS without crossing N-API.
 *   2. Assert N >= 12 graphs pass exact 0/1 NxN buffers to nativeCore and match JS reference.
 *   3. Assert clean fallback to JS Warshall when nativeCore throws.
 * Exit Semantics & Design Rationale: Deterministic in-memory parity suite; isolates native
 *   Warshall differential and fault-injection checks from core Main Sequence tests.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import { computeWarshallTransitiveClosure } from '../../../src/core/algorithms/graph';
import {
    computePropagationCost,
    type PropagationCostOutcome,
} from '../../../src/core/intelligence/main-sequence-evaluator';
import { nativeCore } from '../../../src/core/native';

function computeReferencePropagationCost(
    adjacencyMatrix: readonly (readonly number[])[],
    nodeCount: number,
): PropagationCostOutcome {
    const closure = new Uint8Array(nodeCount * nodeCount);
    for (let i = 0; i < nodeCount; i++) {
        closure[i * nodeCount + i] = 1;
        const row = adjacencyMatrix[i];
        if (!row) {
            continue;
        }
        for (let j = 0; j < nodeCount; j++) {
            if (row[j]) {
                closure[i * nodeCount + j] = 1;
            }
        }
    }
    computeWarshallTransitiveClosure(closure, nodeCount);

    const nodeBlastRadii = new Array<number>(nodeCount);
    for (let target = 0; target < nodeCount; target++) {
        let dependents = 0;
        for (let source = 0; source < nodeCount; source++) {
            if (closure[source * nodeCount + target] === 1) {
                dependents++;
            }
        }
        nodeBlastRadii[target] = +(dependents / nodeCount).toFixed(4);
    }

    let totalReachablePairs = 0;
    for (let idx = 0; idx < nodeCount * nodeCount; idx++) {
        totalReachablePairs += closure[idx];
    }

    const totalPossiblePairs = nodeCount * nodeCount;
    const propagationCost = +(totalReachablePairs / totalPossiblePairs).toFixed(4);
    const averageBlastRadius = +(totalReachablePairs / totalPossiblePairs).toFixed(4);
    return {
        nodeCount,
        propagationCost,
        averageBlastRadius,
        isHyperCoupled: propagationCost > 0.4,
        nodeBlastRadii,
    };
}

function buildDeterministicAdjacency(
    nodeCount: number,
    mode: 'mixed' | 'sparse' | 'jagged',
): number[][] {
    const matrix: number[][] = [];
    const rowLimit = mode === 'jagged' ? Math.max(1, Math.floor(nodeCount / 2)) : nodeCount;
    for (let i = 0; i < rowLimit; i++) {
        const colLimit = mode === 'jagged' ? ((i * 5 + 3) % nodeCount) + 1 : nodeCount;
        const row = new Array<number>(colLimit).fill(0);
        if (i + 1 < colLimit) {
            row[i + 1] = mode === 'jagged' ? 2 : 1;
        }
        if (mode === 'mixed' && i % 4 === 0) {
            const backTarget = Math.max(0, i - 3);
            if (backTarget < colLimit) {
                row[backTarget] = 1;
            }
        }
        if (mode === 'sparse' && (i * 7 + 3) % 5 === 0) {
            const hop = (i * 11 + 2) % colLimit;
            row[hop] = 1;
        }
        matrix.push(row);
    }
    return matrix;
}

describe('computePropagationCost native Warshall parity and fallback', () => {
    afterEach(() => {
        vi.restoreAllMocks();
    });

    it('keeps sub-cutoff graphs (N=8) on pure JS without crossing N-API boundary', () => {
        const matrix = buildDeterministicAdjacency(8, 'mixed');
        const nativeSpy = vi.spyOn(nativeCore, 'computeWarshallTransitiveClosure');

        const actual = computePropagationCost(matrix, 8);
        const expected = computeReferencePropagationCost(matrix, 8);

        expect(nativeSpy).not.toHaveBeenCalled();
        expect(actual).toEqual(expected);
    });

    it('delegates N >= 12 matrices to nativeCore with exact 0/1 NxN buffers and matches JS reference', () => {
        for (const [nodeCount, mode] of [
            [12, 'mixed'],
            [16, 'sparse'],
            [32, 'mixed'],
            [64, 'sparse'],
            [16, 'jagged'],
        ] as const) {
            const matrix = buildDeterministicAdjacency(nodeCount, mode);
            const observedLengths: number[] = [];
            const observedNonBinary: number[] = [];
            const realNative = nativeCore.computeWarshallTransitiveClosure.bind(nativeCore);
            const nativeSpy = vi
                .spyOn(nativeCore, 'computeWarshallTransitiveClosure')
                .mockImplementation((buf, size) => {
                    observedLengths.push(buf.length);
                    for (let idx = 0; idx < buf.length; idx++) {
                        if (buf[idx] !== 0 && buf[idx] !== 1) {
                            observedNonBinary.push(buf[idx]);
                        }
                    }
                    expect(size).toBe(nodeCount);
                    return realNative(buf, size);
                });

            const actual = computePropagationCost(matrix, nodeCount);
            const expected = computeReferencePropagationCost(matrix, nodeCount);

            expect(nativeSpy).toHaveBeenCalledTimes(1);
            expect(observedLengths).toEqual([nodeCount * nodeCount]);
            expect(observedNonBinary).toEqual([]);
            expect(actual).toEqual(expected);
            nativeSpy.mockRestore();
        }
    });

    it('falls back cleanly to pure JS Warshall when nativeCore throws', () => {
        const matrix = buildDeterministicAdjacency(16, 'mixed');
        const expected = computeReferencePropagationCost(matrix, 16);
        const nativeSpy = vi
            .spyOn(nativeCore, 'computeWarshallTransitiveClosure')
            .mockImplementationOnce(() => {
                throw new Error('simulated native Warshall fault');
            });

        const actual = computePropagationCost(matrix, 16);

        expect(nativeSpy).toHaveBeenCalledTimes(1);
        expect(actual).toEqual(expected);
    });
});
