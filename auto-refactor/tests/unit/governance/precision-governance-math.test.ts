/**
 * Module: Unit Tests — Precision Governance Arithmetic, Risk Normalization & Compact Ledger
 * File Path: tests/unit/governance/precision-governance-math.test.ts
 * Architecture Role: Verifies IEEE 754 micro-rounding invariance, patch arbitration score
 *     micro-deltas, dynamic hotspot risk scaling, and compact NDJSON vector serialization.
 * Dependencies & Triggers: Consumes vitest, patch-arbiter, dynamic-quality-scorer, and
 *     compact-ledger-store; executed under Vitest unit test runs.
 * Responsibilities: Assert deterministic two-decimal stabilization without -0.0 or lossy
 *     10x/0.1 truncation, [0, 10] hotspot scaling, and 10-element NDJSON ledger parity.
 * Exit Semantics & Design Rationale: Pure computational verification with zero disk or
 *     subprocess side effects.
 */
import { describe, expect, it } from 'vitest';
import { computeDynamicHotspotRisk } from '../../../src/core/dynamic/dynamic-quality-scorer';
import {
    formatCompactRecord,
    serializeNdjsonLine,
} from '../../../src/core/trajectory/compact-ledger-store';
import type {
    CompactTrajectoryRecord,
    ElocCounters,
    TrajectoryQualityMetrics,
} from '../../../src/core/trajectory/eloc-types';
import { computeArbitrationScore } from '../../../src/core/trajectory/patch-arbiter';

function buildLedgerInputs(): { counters: ElocCounters; metrics: TrajectoryQualityMetrics } {
    const counters: ElocCounters = {
        processed: 2500,
        unique: 2200,
        changed: 120,
        semantic: 90,
        relocated: 10,
        cosmetic: 15,
        boilerplate: 5,
        added: 70,
        deleted: 20,
        modified: 30,
    };
    const metrics: TrajectoryQualityMetrics = {
        qed: 0.412345,
        reviewYield: 14.25,
        regressionDensity: 0,
        deltaQSemantic: 0.32,
        beforeScore: 98.8,
        afterScore: 99.12,
        scoreVector: [99.12, 98.55, 100.0, 97.43, 99.01, 95.89, 98.76, 94.32, 99.99, 98.11],
        dimensionDeltas: { codeSecurity: 0.5 },
        debtDelta: {
            addedDebtPoints: 0,
            resolvedDebtPoints: 4.5,
            netDebtCleared: 4.5,
            regressionFindingsCount: 0,
            regressionFindingIds: [],
        },
        gamingPenalty: 0,
    };
    return { counters, metrics };
}

describe('Precision Governance — Math Rounding & Arbitration Micro-Delta', () => {
    it('eliminates IEEE 754 negative-zero and preserves 0.01 precision deltas', () => {
        const rawDiff = 0.3 - 0.2 - 0.1;
        expect(rawDiff).not.toBe(0);
        const normalizedZero = Math.round(rawDiff * 100) / 100 + 0;
        expect(Object.is(normalizedZero, 0)).toBe(true);

        const microDelta = Math.round((95.05 - 95.04) * 100) / 100;
        expect(microDelta).toBeCloseTo(0.01, 4);
    });

    it('preserves micro-delta ranking differentiation in computeArbitrationScore', () => {
        const scoreHigherDelta = computeArbitrationScore(95.0, 1.3, 0.85, 0);
        const scoreLowerDelta = computeArbitrationScore(95.0, 1.25, 0.85, 0);
        const separation = Math.round((scoreHigherDelta - scoreLowerDelta) * 100) / 100;
        expect(separation).toBeGreaterThanOrEqual(0.01);
    });
});

describe('Precision Governance — Dynamic Risk Normalizer & Compact Ledger NDJSON', () => {
    it('scales hotspot risk inside [0, 10] with monotonic two-decimal resolution', () => {
        const moderate = computeDynamicHotspotRisk('hot_mod', {
            behavioralScope: 1.5,
            invocationsPerHour: 100,
            resourceConsumption: 1.2,
            businessSensitivity: 1.1,
        });
        const heavy = computeDynamicHotspotRisk('hot_heavy', {
            behavioralScope: 4.0,
            invocationsPerHour: 50000,
            resourceConsumption: 3.5,
            businessSensitivity: 2.0,
        });

        expect(moderate.normalizedRisk).toBeGreaterThanOrEqual(0);
        expect(moderate.normalizedRisk).toBeLessThanOrEqual(10);
        expect(heavy.normalizedRisk).toBeGreaterThanOrEqual(0);
        expect(heavy.normalizedRisk).toBeLessThanOrEqual(10);
        expect(moderate.normalizedRisk).toBeLessThan(heavy.normalizedRisk);
        expect(Math.round(moderate.normalizedRisk * 100) / 100).toBe(moderate.normalizedRisk);
        expect(Math.round(heavy.normalizedRisk * 100) / 100).toBe(heavy.normalizedRisk);
    });

    it('retains full 10-element two-decimal score vector under the 350-byte NDJSON budget', () => {
        const { counters, metrics } = buildLedgerInputs();
        const record = formatCompactRecord({
            runId: 'precision-test-01',
            revision: 'abc12345',
            module: 'governance',
            agent: 'tester',
            counters,
            metrics,
            gatePass: true,
        });
        const ndjsonLine = serializeNdjsonLine(record);
        const byteLength = Buffer.byteLength(ndjsonLine, 'utf8');
        expect(byteLength).toBeLessThanOrEqual(350);

        const parsed = JSON.parse(ndjsonLine) as CompactTrajectoryRecord;
        expect(parsed.score.aft).toBeCloseTo(99.12, 4);
        expect(parsed.score.vec).toEqual([
            99.12, 98.55, 100.0, 97.43, 99.01, 95.89, 98.76, 94.32, 99.99, 98.11,
        ]);
    });
});
