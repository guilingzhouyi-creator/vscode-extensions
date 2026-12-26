/**
 * Module: Unit Tests — Confidence Calibration Health & Monotonic Ratchet
 * File Path: tests/unit/scoring/confidence-calibration-ratchet.test.ts
 * Architecture Role: Enforces statistical calibration guarantees and the frozen ECE/Brier
 *     ratchet over the deterministic 10-group labelled evaluation corpus.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `confidence-calibration` and `finding-confidence-arbiter`.
 * Responsibilities:
 *     1. Verify Jeffreys posterior direction, unit-interval containment, and credible bounds;
 *     2. Verify empirical-Bayes shrinkage anchor behavior for tiny vs. large samples;
 *     3. Verify neutral unobserved priors, clamping, NaN degradation, and arbiter supersession;
 *     4. Run leave-one-out calibration over the labelled corpus and ratchet ECE/Brier ceilings.
 * Exit Semantics & Design Rationale: Deterministic pure math tests with frozen ceilings
 *     (`ECE <= 0.17`, `Brier <= 0.20`) and strict before/after honesty improvement checks.
 */

import { describe, expect, it } from 'vitest';
import {
    CALIBRATION_SHRINKAGE_ANCHOR,
    JEFFREYS_PRIOR,
    calibrateRuleConfidence,
    clampUnit,
    computeBrierScore,
    computeExpectedCalibrationError,
    computeMeanConfidence,
    computeObservedAccuracy,
    evaluateCalibrationHealth,
    type CalibrationPoint,
} from '../../../src/core/scoring/confidence-calibration';
import {
    CONFIDENCE_ACTIONABLE_DEFAULT,
    FindingConfidenceArbiter,
} from '../../../src/core/scoring/finding-confidence-arbiter';
import type { Issue } from '../../../src/core/types';

interface MutableRuleStats {
    rule: string;
    truePositives: number;
    falsePositives: number;
}

interface CalibrationGroupSpec {
    rule: string;
    confidence: number;
    truePositives: number;
    falsePositives: number;
}

const FROZEN_CEILINGS = {
    expectedCalibrationError: 0.17,
    brierScore: 0.2,
} as const;

const CALIBRATION_GROUPS: readonly CalibrationGroupSpec[] = [
    { rule: 'secret-detected', confidence: 0.98, truePositives: 12, falsePositives: 0 },
    { rule: 'import-cycle', confidence: 0.97, truePositives: 8, falsePositives: 0 },
    { rule: 'GOV-EXC-001', confidence: 0.93, truePositives: 9, falsePositives: 1 },
    { rule: 'GOV-PRF-004', confidence: 0.95, truePositives: 11, falsePositives: 1 },
    { rule: 'magic-number', confidence: 0.87, truePositives: 14, falsePositives: 6 },
    { rule: 'high-complexity', confidence: 0.91, truePositives: 3, falsePositives: 9 },
    { rule: 'duplicate-literal', confidence: 0.88, truePositives: 4, falsePositives: 16 },
    { rule: 'CMT-HDR-001', confidence: 0.58, truePositives: 5, falsePositives: 5 },
    { rule: 'PRF-ALG-001', confidence: 0.48, truePositives: 2, falsePositives: 6 },
    { rule: 'VOL-ELOC-001', confidence: 0.9, truePositives: 2, falsePositives: 4 },
];

/** Expand counted groups into individual `(rule, confidence, outcome)` corpus points. */
function expandGroups(
    groups: readonly CalibrationGroupSpec[],
): Array<{ rule: string; confidence: number; outcome: 0 | 1 }> {
    const points: Array<{ rule: string; confidence: number; outcome: 0 | 1 }> = [];
    for (const group of groups) {
        for (let idx = 0; idx < group.truePositives; idx += 1) {
            points.push({ rule: group.rule, confidence: group.confidence, outcome: 1 });
        }
        for (let idx = 0; idx < group.falsePositives; idx += 1) {
            points.push({ rule: group.rule, confidence: group.confidence, outcome: 0 });
        }
    }
    return points;
}

/** Score each corpus point with leave-one-out pooling so no point peeks at its own outcome. */
function runLeaveOneOutCalibration(
    points: readonly { rule: string; confidence: number; outcome: 0 | 1 }[],
): { rawPoints: CalibrationPoint[]; calibratedPoints: CalibrationPoint[] } {
    const statsByRule = new Map<string, MutableRuleStats>();
    for (const point of points) {
        const current = statsByRule.get(point.rule) ?? {
            rule: point.rule,
            truePositives: 0,
            falsePositives: 0,
        };
        if (point.outcome > 0.5) current.truePositives += 1;
        else current.falsePositives += 1;
        statsByRule.set(point.rule, current);
    }

    const rawPoints: CalibrationPoint[] = [];
    const calibratedPoints: CalibrationPoint[] = [];
    for (const point of points) {
        const full = statsByRule.get(point.rule);
        const removed = point.outcome > 0.5 ? 1 : 0;
        const stats = full
            ? {
                  rule: full.rule,
                  truePositives: full.truePositives - removed,
                  falsePositives: full.falsePositives - (1 - removed),
              }
            : undefined;
        const calibrated = calibrateRuleConfidence(point.confidence, stats);
        rawPoints.push({ confidence: point.confidence, outcome: point.outcome });
        calibratedPoints.push({ confidence: calibrated.calibrated, outcome: point.outcome });
    }
    return { rawPoints, calibratedPoints };
}

/** Build a sample actionable finding for arbiter calibration checks. */
function makeActionableIssue(): Issue {
    return {
        id: 'demo:rule:src/a.ts:1',
        analyzer: 'constants',
        rule: 'magic-number',
        severity: 'warning',
        message: 'Magic number 42',
        location: { file: 'src/a.ts', start: { line: 1, column: 1 }, end: { line: 1, column: 9 } },
        detail: {},
        actionable: {
            action: 'extract_constant',
            code: 'AR:CONST:001',
            safeToAutomate: true,
            templateSnippet: 'const VALUE = 42;',
            rationale: 'extract',
        },
    };
}

describe('Confidence calibration posterior direction and bounds', () => {
    it('moves calibrated confidence toward posterior and honors bounds containment', () => {
        const raw = 0.5;
        const confirmed = calibrateRuleConfidence(raw, {
            rule: 'demo',
            truePositives: 200,
            falsePositives: 0,
        });
        const rejected = calibrateRuleConfidence(raw, {
            rule: 'demo',
            truePositives: 0,
            falsePositives: 200,
        });

        expect(confirmed.calibrated).toBeGreaterThan(raw);
        expect(rejected.calibrated).toBeLessThan(raw);
        for (const entry of [confirmed, rejected]) {
            expect(entry.calibrated).toBeGreaterThanOrEqual(0);
            expect(entry.calibrated).toBeLessThanOrEqual(1);
            expect(entry.lowerBound).toBeLessThanOrEqual(entry.posteriorMean);
            expect(entry.posteriorMean).toBeLessThanOrEqual(entry.upperBound);
            expect(entry.calibrated).toBeGreaterThanOrEqual(
                Math.min(entry.raw, entry.posteriorMean) - 1e-9,
            );
            expect(entry.calibrated).toBeLessThanOrEqual(
                Math.max(entry.raw, entry.posteriorMean) + 1e-9,
            );
        }
        expect(confirmed.source).toBe('calibrated');
        expect(confirmed.isReliable).toBe(true);
    });
});

describe('Confidence calibration shrinkage anchor and neutral prior', () => {
    it('shrinks tiny samples toward raw while tightening bounds on huge samples', () => {
        const raw = 0.9;
        const tiny = calibrateRuleConfidence(raw, {
            rule: 'demo',
            truePositives: 1,
            falsePositives: 1,
        });
        const huge = calibrateRuleConfidence(raw, {
            rule: 'demo',
            truePositives: 0,
            falsePositives: 1000,
        });
        const wide = calibrateRuleConfidence(0.5, {
            rule: 'demo',
            truePositives: 1,
            falsePositives: 1,
        });
        const narrow = calibrateRuleConfidence(0.5, {
            rule: 'demo',
            truePositives: 500,
            falsePositives: 500,
        });

        expect(CALIBRATION_SHRINKAGE_ANCHOR).toBe(10);
        expect(tiny.isReliable).toBe(false);
        expect(Math.abs(tiny.calibrated - raw)).toBeLessThan(0.15);
        expect(huge.calibrated).toBeLessThan(0.05);
        expect(huge.isReliable).toBe(true);
        expect(narrow.upperBound - narrow.lowerBound).toBeLessThan(
            wide.upperBound - wide.lowerBound,
        );
    });

    it('keeps unobserved rules neutral and clamps/degrades non-finite inputs safely', () => {
        const neutral = calibrateRuleConfidence(0.8, undefined);
        expect(neutral.sampleSize).toBe(0);
        expect(neutral.calibrated).toBe(0.8);
        expect(neutral.isReliable).toBe(false);
        expect(neutral.source).toBe('uncalibrated');
        expect(neutral.alpha).toBe(JEFFREYS_PRIOR);
        expect(neutral.beta).toBe(JEFFREYS_PRIOR);

        expect(calibrateRuleConfidence(5.0, undefined).calibrated).toBe(1);
        expect(calibrateRuleConfidence(-3, undefined).calibrated).toBe(0);
        expect(calibrateRuleConfidence(Number.NaN, undefined).calibrated).toBe(0);
        expect(clampUnit(Number.POSITIVE_INFINITY)).toBe(1);
        expect(clampUnit(Number.NEGATIVE_INFINITY)).toBe(0);
        expect(clampUnit(Number.NaN)).toBe(0);
    });
});

describe('Confidence calibration arbiter integration and ECE/Brier ratchet', () => {
    it('stops rewarding uncalibrated findings with the legacy actionable ceiling', () => {
        const issue = makeActionableIssue();
        const uncalibrated = new FindingConfidenceArbiter().arbitrateFinding(issue);
        expect(uncalibrated.tier).toBe('actionable');
        expect(uncalibrated.confidence).toBeLessThan(CONFIDENCE_ACTIONABLE_DEFAULT);
        expect(uncalibrated.confidenceSource).toBe('uncalibrated');
        expect(uncalibrated.calibrationSampleSize).toBe(0);

        const calibratedUp = new FindingConfidenceArbiter({
            ruleCalibrationStats: [{ rule: 'magic-number', truePositives: 300, falsePositives: 1 }],
        }).arbitrateFinding(issue);
        expect(calibratedUp.confidence).toBeGreaterThan(uncalibrated.confidence);
        expect(calibratedUp.confidenceSource).toBe('calibrated');
        expect(calibratedUp.calibrationSampleSize).toBe(301);

        const calibratedDown = new FindingConfidenceArbiter({
            ruleCalibrationStats: [{ rule: 'magic-number', truePositives: 1, falsePositives: 40 }],
        }).arbitrateFinding(issue);
        expect(calibratedDown.confidence).toBeLessThanOrEqual(uncalibrated.confidence);
    });

    it('lowers both ECE and Brier under leave-one-out scoring and holds frozen ceilings', () => {
        const corpus = expandGroups(CALIBRATION_GROUPS);
        const { rawPoints, calibratedPoints } = runLeaveOneOutCalibration(corpus);
        const before = evaluateCalibrationHealth(rawPoints);
        const after = evaluateCalibrationHealth(calibratedPoints);

        expect(before.sampleSize).toBeGreaterThanOrEqual(20);
        expect(before.optimism).toBeGreaterThan(0.05);
        expect(after.expectedCalibrationError).toBeLessThan(before.expectedCalibrationError);
        expect(after.brierScore).toBeLessThan(before.brierScore);
        expect(after.expectedCalibrationError).toBeLessThanOrEqual(
            FROZEN_CEILINGS.expectedCalibrationError,
        );
        expect(after.brierScore).toBeLessThanOrEqual(FROZEN_CEILINGS.brierScore);

        const overconfident = corpus.map((point) => ({ confidence: 0.99, outcome: point.outcome }));
        expect(computeExpectedCalibrationError(overconfident)).toBeGreaterThan(
            after.expectedCalibrationError,
        );
        expect(computeBrierScore(overconfident)).toBeGreaterThan(after.brierScore);
        expect(computeMeanConfidence([])).toBe(0);
        expect(computeObservedAccuracy([])).toBe(0);
        expect(computeExpectedCalibrationError([])).toBe(0);
        expect(computeBrierScore([])).toBe(0);
    });
});
