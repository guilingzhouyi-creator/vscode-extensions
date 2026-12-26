/**
 * Module: Unit Tests — Logistic Marginal Deduction & Saturation Curves
 * File Path: tests/unit/math/logistic-deduction-curve.test.ts
 * Architecture Role: Verifies mathematical correctness, zero-anchoring, linear fidelity at
 *   early stages, asymptotic saturation, monotonic non-decrease, and repetitive issue
 *   diminishing marginal returns.
 * Dependencies & Triggers: Vitest unit suite; consumes `saturation-curves` math primitives.
 * Responsibilities:
 *   1. Verify zero-anchor guarantee D(0) = 0 and robust clamping of negative/NaN inputs;
 *   2. Verify linear fidelity zone for small penalties (points <= linearThreshold);
 *   3. Verify strict monotonic non-decrease across dense input intervals [0, 300];
 *   4. Verify asymptotic saturation bounded by capacity limit L and custom limits;
 *   5. Verify repetitive violation marginal dampening harmonic model.
 * Exit Semantics & Design Rationale: Pure deterministic mathematical unit assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    DEFAULT_CURVE_OPTIONS,
    applyLogisticSaturation,
    calculateMarginalDeduction,
    compressDimensionDeductions,
} from '../../../src/core/math/saturation-curves';

describe('Logistic Marginal Deduction & Saturation Curves', () => {
    it('enforces zero-anchoring and clamps negative or NaN inputs', () => {
        expect(applyLogisticSaturation(0)).toBe(0);
        expect(applyLogisticSaturation(-10)).toBe(0);
        expect(applyLogisticSaturation(Number.NaN)).toBe(0);

        expect(calculateMarginalDeduction(0, 10)).toBe(0);
        expect(calculateMarginalDeduction(5, 0)).toBe(0);
        expect(compressDimensionDeductions([])).toBe(0);
    });

    it('preserves exact linear fidelity for minor infractions within linearThreshold', () => {
        for (let points = 1; points <= DEFAULT_CURVE_OPTIONS.linearThreshold; points++) {
            expect(applyLogisticSaturation(points)).toBe(points);
        }
    });

    it('remains monotonically non-decreasing over [0, 300]', () => {
        let previous = 0;
        for (let x = 0; x <= 300; x += 0.5) {
            const current = applyLogisticSaturation(x);
            expect(current).toBeGreaterThanOrEqual(previous);
            previous = current;
        }
    });

    it('saturates asymptotically at the default and custom capacity limits', () => {
        const defaultLimit = 100;
        const sat50 = applyLogisticSaturation(50);
        const sat100 = applyLogisticSaturation(100);
        const sat200 = applyLogisticSaturation(200);
        const sat1000 = applyLogisticSaturation(1000);

        expect(sat50).toBeLessThan(sat100);
        expect(sat100).toBeLessThanOrEqual(sat200);
        expect(sat200).toBeLessThanOrEqual(defaultLimit);
        expect(sat1000).toBe(defaultLimit);

        const customLimit = 60;
        expect(applyLogisticSaturation(500, { capacityLimit: customLimit })).toBe(customLimit);
    });

    it('applies harmonic diminishing marginal returns for repetitive violations', () => {
        const base = 10;
        const d1 = calculateMarginalDeduction(1, base);
        const d2 = calculateMarginalDeduction(2, base);
        const d4 = calculateMarginalDeduction(4, base);
        const d10 = calculateMarginalDeduction(10, base);

        expect(d1).toBe(10);
        expect(d2).toBeGreaterThan(d1);
        expect(d2).toBeLessThan(20);
        expect(d4).toBeGreaterThan(d2);
        expect(d4).toBeLessThan(40);
        expect(d10).toBeGreaterThan(d4);
        expect(d10).toBeLessThan(100);

        const compressed = compressDimensionDeductions([10, 10, 10, 10]);
        expect(compressed).toBeGreaterThanOrEqual(25);
        expect(compressed).toBeLessThanOrEqual(40);
    });
});
