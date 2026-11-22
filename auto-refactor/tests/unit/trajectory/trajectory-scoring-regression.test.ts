/**
 * Module: Unit Tests — Trajectory Scoring Formulas & Oscillation Detection
 * File Path: tests/unit/trajectory/trajectory-scoring-regression.test.ts
 * Architecture Role: Verifies all 17 trajectory/modernization mathematical scoring formulas and
 *     cyclic oscillation / flip-flop regression detection (`GOV-TRJ-001`).
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `modernization-formulas` and `RegressionTrajectoryDetector`.
 * Responsibilities:
 *     1. Verify exact numerical output across all 17 CASE-13 formulas;
 *     2. Verify `GOV-TRJ-001` blocking issues on 2-step flip-flop and 3-step cycles (CASE-15).
 * Exit Semantics & Design Rationale: Pure deterministic math and sequence inspection tests.
 */

import { describe, expect, it } from 'vitest';
import {
    calculateCasReentrancySafetyIndex,
    calculateConfigCacheFreshnessScore,
    calculateDataFlowPurityScore,
    calculateDeprecationHealth,
    calculateDirectnessIndex,
    calculateDtoBridgeIndex,
    calculateHookDecouplingRatio,
    calculateIndirectionUtilityMetric,
    calculateLoopAllocationPressure,
    calculateModernConstructAdoptionRate,
    calculateObjectPoolIndex,
    calculateParameterClumpDensity,
    calculateRecipeGeneralizationIndex,
    calculateSchemaGroundingRate,
    calculateShimDebtDecayPenalty,
    calculateTrajectoryQualityVelocity,
    calculateZeroCostModernUtility,
} from '../../../src/core/scoring/modernization-formulas';
import { RegressionTrajectoryDetector } from '../../../src/core/trajectory/regression-trajectory-detector';
import {
    FLIP_FLOP_REVISIONS,
    MULTI_CYCLE_REVISIONS,
    makeScore,
} from './trajectory-regression-fixtures';

describe('Trajectory modernization mathematical formulas (CASE-13)', () => {
    it('evaluates velocity, generalization, clump, loop, decoupling, and pool formulas', () => {
        const beforeScore = makeScore(60);
        const afterScore = makeScore(90);

        expect(calculateTrajectoryQualityVelocity(beforeScore, afterScore, 0.0)).toBe(30.0);
        expect(calculateTrajectoryQualityVelocity(beforeScore, afterScore, 1.0)).toBe(20.0);
        expect(calculateTrajectoryQualityVelocity(beforeScore, afterScore, 4.0)).toBe(10.0);

        expect(calculateRecipeGeneralizationIndex(10, 10, 0.0, 25.0)).toBe(25.0);
        expect(calculateRecipeGeneralizationIndex(3, 10, 0.5, 20.0)).toBe(3.0);

        expect(calculateParameterClumpDensity(3, 2, 4)).toBe(0);
        expect(calculateParameterClumpDensity(5, 4, 4)).toBe(2.0);
        expect(calculateParameterClumpDensity(7, 9, 4)).toBe(27.0);

        expect(calculateLoopAllocationPressure(0, 2)).toBe(0);
        expect(calculateLoopAllocationPressure(3, 0)).toBe(3.0);

        expect(calculateHookDecouplingRatio(8, 2)).toBe(0.8);
        expect(calculateDataFlowPurityScore(1, 0, 9)).toBe(0.9);
        expect(calculateObjectPoolIndex(10, 10, true)).toBe(1.0);
        expect(calculateObjectPoolIndex(10, 10, false)).toBe(0);
    });

    it('evaluates CAS, indirection, cache, DTO, schema, shim decay, and modernization indices', () => {
        expect(calculateCasReentrancySafetyIndex(9, 10, 0.0)).toBe(0.9);
        expect(calculateIndirectionUtilityMetric(100, 0)).toBe(100.0);
        expect(calculateConfigCacheFreshnessScore(5, 5, 0.0)).toBe(1.0);
        expect(calculateDtoBridgeIndex(5, 5, 0)).toBe(0.91);
        expect(calculateSchemaGroundingRate(18, 20)).toBe(0.9);

        const expectedFresh = Math.round(10 * 1.0 * (5 / 11) * 100) / 100;
        const expectedOld = Math.round(10 * (1.0 + 0.02 * 50) * (5 / 11) * 100) / 100;
        expect(calculateShimDebtDecayPenalty(10, 0, 5, 10)).toBe(expectedFresh);
        expect(calculateShimDebtDecayPenalty(10, 50, 5, 10)).toBe(expectedOld);

        expect(calculateDirectnessIndex(80, 20, 0)).toBe(0.8);
        expect(calculateDeprecationHealth(10, 0, 0, 100)).toBe(1.0);
        expect(calculateDeprecationHealth(10, 5, 10, 100)).toBe(0.49);
        expect(calculateZeroCostModernUtility(1.2, 0, 0.0, 1.0)).toBe(100.0);
        expect(calculateZeroCostModernUtility(0.8, 3, 0.5, 0.8, 0.2)).toBe(20.0);
        expect(calculateModernConstructAdoptionRate(90, 10)).toBe(0.9);
    });
});

describe('RegressionTrajectoryDetector cyclic oscillation checks (CASE-15)', () => {
    it('flags 2-step flip-flops and 3-step cyclic oscillations with GOV-TRJ-001', () => {
        const detector = new RegressionTrajectoryDetector();

        const flipFlopIssues = detector.detectRegressions(
            'src/core/payment.ts',
            FLIP_FLOP_REVISIONS,
        );
        expect(flipFlopIssues.length).toBeGreaterThanOrEqual(1);
        expect(flipFlopIssues[0].rule).toBe('GOV-TRJ-001');

        const multiStepIssues = detector.detectRegressions(
            'src/core/dispatch.ts',
            MULTI_CYCLE_REVISIONS,
        );
        expect(multiStepIssues.length).toBeGreaterThanOrEqual(1);
        expect(multiStepIssues[0].rule).toBe('GOV-TRJ-001');
        expect(multiStepIssues[0].message).toContain(
            'Multi-step cyclic oscillation (cycle length: 3)',
        );
    });
});
