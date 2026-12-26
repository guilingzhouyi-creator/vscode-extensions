/**
 * Module: Unit Tests — Quality Evolution & Efficiency Engine
 * File Path: tests/unit/scoring/quality-efficiency.test.ts
 * Architecture Role: Verifies 10-dimensional score vector bijection, composite derivation,
 *     QED / ReviewYield / RegressionDensity calculations, and superficial-churn debouncing.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `quality-efficiency-engine` and `ALL_QUALITY_DIMENSIONS`.
 * Responsibilities:
 *     1. Verify `recordToVector` <-> `vectorToRecord` roundtrip across all 10 dimensions;
 *     2. Verify composite score derivation and positive QED / ReviewYield metrics;
 *     3. Verify negative regression QED / RegressionDensity and zero-semantic anti-gaming.
 * Exit Semantics & Design Rationale: Pure deterministic numerical vector assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    ALL_QUALITY_DIMENSIONS,
    type QualityDimension,
} from '../../../src/core/scoring/scoringTypes';
import {
    computeCompositeFromVector,
    computeTrajectoryQualityMetrics,
    recordToVector,
    vectorToRecord,
} from '../../../src/core/trajectory/quality-efficiency-engine';

const SAMPLE_RECORD: Record<QualityDimension, number> = {
    architectureConsistency: 95,
    semanticPurity: 90,
    codeSecurity: 100,
    performanceEfficiency: 85,
    standardization: 88,
    modernity: 92,
    maintainability: 89,
    commentQuality: 80,
    duplication: 94,
    techDebtRisk: 96,
};

const LEGIT_COUNTERS = {
    processed: 2500,
    unique: 1200,
    changed: 40,
    semantic: 35,
    relocated: 0,
    cosmetic: 5,
    boilerplate: 0,
    added: 20,
    deleted: 20,
    modified: 20,
};

describe('Quality efficiency 10-dimensional vector and composite score', () => {
    it('preserves 10-dimensional bijection and derives composite score in valid range', () => {
        const vector = recordToVector(SAMPLE_RECORD);
        expect(vector).toHaveLength(10);
        expect(vector).toHaveLength(ALL_QUALITY_DIMENSIONS.length);

        const reconstructed = vectorToRecord(vector);
        for (const dim of ALL_QUALITY_DIMENSIONS) {
            expect(reconstructed[dim]).toBe(SAMPLE_RECORD[dim]);
        }

        const composite = computeCompositeFromVector(vector);
        expect(composite).toBeGreaterThanOrEqual(85);
        expect(composite).toBeLessThanOrEqual(98);
    });
});

describe('Quality efficiency QED, regression density, and anti-gaming debouncing', () => {
    const scoreVector = recordToVector(SAMPLE_RECORD);

    it('computes positive QED and ReviewYield for legitimate refactoring', () => {
        const metrics = computeTrajectoryQualityMetrics({
            beforeScore: 82.5,
            afterScore: 86.0,
            scoreVector,
            counters: LEGIT_COUNTERS,
            debtDelta: {
                addedDebtPoints: 0,
                resolvedDebtPoints: 15,
                netDebtCleared: 15,
                regressionFindingsCount: 0,
                regressionFindingIds: [],
            },
        });
        expect(metrics.deltaQSemantic).toBe(3.5);
        expect(metrics.qed).toBe(0.1);
        expect(metrics.reviewYield).toBe(7.4);
        expect(metrics.regressionDensity).toBe(0);
        expect(metrics.gamingPenalty).toBe(0);
    });
});

describe('Quality efficiency regression density and anti-gaming debouncing', () => {
    const scoreVector = recordToVector(SAMPLE_RECORD);

    it('computes negative QED, regression density, and cosmetic-churn gaming penalties', () => {
        const regression = computeTrajectoryQualityMetrics({
            beforeScore: 88.0,
            afterScore: 82.0,
            scoreVector,
            counters: LEGIT_COUNTERS,
            debtDelta: {
                addedDebtPoints: 10,
                resolvedDebtPoints: 0,
                netDebtCleared: -10,
                regressionFindingsCount: 2,
                regressionFindingIds: ['SEC-001', 'PRF-002'],
            },
        });
        expect(regression.deltaQSemantic).toBe(-6.0);
        expect(regression.qed).toBeLessThan(0);
        expect(regression.regressionDensity).toBe(57.14);

        const gaming = computeTrajectoryQualityMetrics({
            beforeScore: 80.0,
            afterScore: 85.0,
            scoreVector,
            counters: {
                processed: 3000,
                unique: 1500,
                changed: 100,
                semantic: 0,
                relocated: 0,
                cosmetic: 100,
                boilerplate: 0,
                added: 50,
                deleted: 50,
                modified: 50,
            },
            debtDelta: {
                addedDebtPoints: 0,
                resolvedDebtPoints: 0,
                netDebtCleared: 0,
                regressionFindingsCount: 0,
                regressionFindingIds: [],
            },
        });
        expect(gaming.deltaQSemantic).toBe(0);
        expect(gaming.qed).toBe(0);
        expect(gaming.gamingPenalty).toBeGreaterThan(0);
    });
});
