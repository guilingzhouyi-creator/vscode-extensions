/**
 * Module: Unit Tests — Composite Quality Gate Engine
 * File Path: tests/unit/praxis/composite-gate.test.ts
 * Architecture Role: Verifies multi-stage composite gate decisions, threshold escalations,
 *   regression density blocks, and anti-gaming protections.
 * Dependencies & Triggers: Vitest unit suite; consumes `evaluateCompositeGate` and
 *   `COMPOSITE_VERDICT` from `src/core/praxis/composite-quality-gate`.
 * Responsibilities:
 *   1. Verify PASS verdict across `pre-commit` and `pre-push` for clean changes;
 *   2. Verify `BLOCK_STATIC_FAILURE` and `BLOCK_DYNAMIC_FAILURE` gate rejections;
 *   3. Verify `BLOCK_REGRESSION` on `pre-push` when regression density is non-zero;
 *   4. Verify `BLOCK_GAMING_DETECTED` on superficial churn with gaming penalty.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    COMPOSITE_VERDICT,
    evaluateCompositeGate,
} from '../../../src/core/praxis/composite-quality-gate';
import type {
    ElocCounters,
    TrajectoryQualityMetrics,
} from '../../../src/core/trajectory/eloc-types';

const BASE_COUNTERS: ElocCounters = {
    processed: 2000,
    unique: 1000,
    changed: 40,
    semantic: 35,
    relocated: 0,
    cosmetic: 5,
    boilerplate: 0,
    added: 20,
    deleted: 20,
    modified: 20,
};

const GOOD_METRICS: TrajectoryQualityMetrics = {
    qed: 0.1,
    reviewYield: 6.5,
    regressionDensity: 0,
    deltaQSemantic: 3.5,
    beforeScore: 82.0,
    afterScore: 85.5,
    scoreVector: Array.from({ length: 10 }, () => 90),
    dimensionDeltas: {},
    debtDelta: {
        addedDebtPoints: 0,
        resolvedDebtPoints: 10,
        netDebtCleared: 10,
        regressionFindingsCount: 0,
        regressionFindingIds: [],
    },
    gamingPenalty: 0,
};

describe('Composite Quality Gate Engine', () => {
    it('passes clean changes across pre-commit and pre-push stages', () => {
        const commitRes = evaluateCompositeGate({
            stage: 'pre-commit',
            staticPass: true,
            dynamicPass: true,
            metrics: GOOD_METRICS,
            counters: BASE_COUNTERS,
        });
        expect(commitRes.passed).toBe(true);
        expect(commitRes.verdictCode).toBe(COMPOSITE_VERDICT.PASS);

        const pushRes = evaluateCompositeGate({
            stage: 'pre-push',
            staticPass: true,
            dynamicPass: true,
            metrics: GOOD_METRICS,
            counters: BASE_COUNTERS,
        });
        expect(pushRes.passed).toBe(true);
    });

    it('blocks static and dynamic verification failures', () => {
        const staticFail = evaluateCompositeGate({
            stage: 'pre-commit',
            staticPass: false,
            dynamicPass: true,
            metrics: GOOD_METRICS,
            counters: BASE_COUNTERS,
        });
        expect(staticFail.passed).toBe(false);
        expect(staticFail.verdictCode).toBe(COMPOSITE_VERDICT.BLOCK_STATIC_FAILURE);
        expect(staticFail.violations.some((violation) => violation.includes('Static'))).toBe(true);

        const dynamicFail = evaluateCompositeGate({
            stage: 'pre-commit',
            staticPass: true,
            dynamicPass: false,
            metrics: GOOD_METRICS,
            counters: BASE_COUNTERS,
        });
        expect(dynamicFail.passed).toBe(false);
        expect(dynamicFail.verdictCode).toBe(COMPOSITE_VERDICT.BLOCK_DYNAMIC_FAILURE);
    });

    it('blocks regression density on pre-push', () => {
        const regressed = evaluateCompositeGate({
            stage: 'pre-push',
            staticPass: true,
            dynamicPass: true,
            metrics: {
                ...GOOD_METRICS,
                regressionDensity: 28.5,
                debtDelta: {
                    ...GOOD_METRICS.debtDelta,
                    regressionFindingsCount: 1,
                    regressionFindingIds: ['SEC-001'],
                },
            },
            counters: BASE_COUNTERS,
        });

        expect(regressed.passed).toBe(false);
        expect(regressed.verdictCode).toBe(COMPOSITE_VERDICT.BLOCK_REGRESSION);
    });

    it('blocks superficial churn flagged as score gaming on pre-push', () => {
        const gaming = evaluateCompositeGate({
            stage: 'pre-push',
            staticPass: true,
            dynamicPass: true,
            metrics: {
                ...GOOD_METRICS,
                qed: 0,
                deltaQSemantic: 0,
                gamingPenalty: 6.5,
            },
            counters: { ...BASE_COUNTERS, semantic: 0, changed: 100 },
        });

        expect(gaming.passed).toBe(false);
        expect(gaming.verdictCode).toBe(COMPOSITE_VERDICT.BLOCK_GAMING_DETECTED);
    });
});
