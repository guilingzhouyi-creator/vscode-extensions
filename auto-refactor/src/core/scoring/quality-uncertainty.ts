/**
 * Module: Core Scoring — 10D Bayesian Uncertainty Propagation Engine
 * File Path: src/core/scoring/quality-uncertainty.ts
 * Architecture Role: Propagates empirical Beta(tp + 0.5, fp + 0.5) rule-confidence variances
 *   through linear deductions, hyperbolic density decay, and weighted geometric aggregation via
 *   the delta method to quantify 95% credible uncertainty bounds on every quality dimension and
 *   the composite score.
 * Dependencies & Triggers: Consumes RuleCalibrationStats from ./confidence-calibration,
 *   quality dimension constants from ./scoringTypes, and SATURATION_HALFPOINT /
 *   computeCompositeScore from ./scorer-formulas.
 * Responsibilities:
 *   1. Compute conjugate Jeffreys Beta posterior variance for each rule finding;
 *   2. Propagate per-issue variance through density scaling and hyperbolic rational decay;
 *   3. Propagate dimension variances through weighted geometric composite scoring into 95% CIs.
 * Exit Semantics & Design Rationale: Pure closed-form mathematical propagation without Monte Carlo
 *   sampling or random state; yields deterministic finite bounds in [0, 100].
 */

import type { Issue } from '../types';
import {
    ALL_QUALITY_DIMENSIONS,
    DIMENSION_SCALE_MODE,
    type QualityDimension,
    type QualityWeights,
} from './scoringTypes';
import { applyIssueDeductions } from './dimension-deductions';
import { DIMENSION_MAX_SCORE, SATURATION_HALFPOINT } from './scorer-formulas';
import { indexRuleStats, type RuleCalibrationStats } from './confidence-calibration';

const JEFFREYS_PRIOR = 0.5;
const Z_SCORE_95 = 1.959963984540054;
const UNCALIBRATED_VARIANCE = 0.125;
const ROUND_TWO_FACTOR = 100;
const ROUND_FOUR_FACTOR = 10000;
const MIN_COMPOSITE_DENOM = 1e-9;

/** Posterior expectation summary and 95% delta-method interval for one index. */
export interface DimensionUncertainty {
    readonly score: number;
    readonly stdError: number;
    readonly lower95: number;
    readonly upper95: number;
}

/** 10-dimension and composite Bayesian uncertainty summary. */
export interface QualityUncertaintyBreakdown {
    readonly dimensions: Record<QualityDimension, DimensionUncertainty>;
    readonly composite: DimensionUncertainty;
}

/** Input contract for propagating calibrated Beta uncertainty into 10D scores. */
export interface QualityUncertaintyInput {
    readonly issues: readonly Issue[];
    readonly indices: Record<QualityDimension, number>;
    readonly weights: QualityWeights;
    readonly compositeScore: number;
    readonly scaleFactor: number;
    readonly halfpoint?: number;
    readonly evaluatedDimensions?: readonly QualityDimension[];
    readonly calibrationStats?: readonly RuleCalibrationStats[];
    readonly calibrationByRule?: ReadonlyMap<string, RuleCalibrationStats>;
    readonly linearDeductions?: Partial<Record<QualityDimension, number>>;
}

function clampScore(value: number): number {
    if (!Number.isFinite(value)) return 0;
    return Math.max(0, Math.min(DIMENSION_MAX_SCORE, value));
}

function roundTwo(value: number): number {
    return Math.round(value * ROUND_TWO_FACTOR) / ROUND_TWO_FACTOR;
}

function roundFour(value: number): number {
    return Math.round(value * ROUND_FOUR_FACTOR) / ROUND_FOUR_FACTOR;
}

function resolveBetaVariance(
    ruleId: string | undefined,
    byRule: ReadonlyMap<string, RuleCalibrationStats> | undefined,
): number {
    if (!ruleId || !byRule) {
        return UNCALIBRATED_VARIANCE;
    }
    const stats = byRule.get(ruleId);
    if (!stats) {
        return UNCALIBRATED_VARIANCE;
    }
    const alpha = Math.max(0, stats.truePositives) + JEFFREYS_PRIOR;
    const beta = Math.max(0, stats.falsePositives) + JEFFREYS_PRIOR;
    const total = alpha + beta;
    if (!Number.isFinite(total) || total <= 0) {
        return UNCALIBRATED_VARIANCE;
    }
    return (alpha * beta) / (total * total * (total + 1));
}

function resolveDimensionDerivative(
    dim: QualityDimension,
    linearPoints: number,
    safeScale: number,
    halfpoint: number,
    score: number,
): number {
    if (DIMENSION_SCALE_MODE[dim] === 'absolute') {
        return score <= 0 ? 0 : 1 / safeScale;
    }
    const density = Math.max(0, linearPoints) / safeScale;
    const denom = halfpoint + density;
    return (DIMENSION_MAX_SCORE * halfpoint) / (denom * denom) / safeScale;
}

function inferLinearPoints(
    dim: QualityDimension,
    score: number,
    safeScale: number,
    halfpoint: number,
): number {
    if (DIMENSION_SCALE_MODE[dim] === 'absolute') {
        return Math.max(0, DIMENSION_MAX_SCORE - score);
    }
    if (score <= 0) {
        return halfpoint * 10 * safeScale;
    }
    const clamped = Math.min(DIMENSION_MAX_SCORE, Math.max(0.01, score));
    return Math.max(0, ((DIMENSION_MAX_SCORE - clamped) / clamped) * halfpoint * safeScale);
}

function resolvePositiveFinite(value: number | undefined, fallback: number): number {
    return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : fallback;
}

function accumulatePenaltyVariances(
    issues: readonly Issue[],
    byRule: ReadonlyMap<string, RuleCalibrationStats> | undefined,
): Record<QualityDimension, number> {
    const penaltyVariance = {} as Record<QualityDimension, number>;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        penaltyVariance[dim] = 0;
    }
    for (const issue of issues) {
        const variance = resolveBetaVariance(issue.rule, byRule);
        applyIssueDeductions(issue, (dim, points) => {
            if (points > 0) {
                penaltyVariance[dim] += points * points * variance;
            }
        });
    }
    return penaltyVariance;
}

function computeDimensionUncertainties(
    input: QualityUncertaintyInput,
    penaltyVariance: Record<QualityDimension, number>,
    scaleContext: { readonly safeScale: number; readonly halfpoint: number },
): {
    readonly dimEntries: Record<QualityDimension, DimensionUncertainty>;
    readonly dimVariance: Record<QualityDimension, number>;
} {
    const { safeScale, halfpoint } = scaleContext;
    const dimEntries = {} as Record<QualityDimension, DimensionUncertainty>;
    const dimVariance = {} as Record<QualityDimension, number>;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        const score = clampScore(input.indices[dim]);
        const linear =
            input.linearDeductions?.[dim] ?? inferLinearPoints(dim, score, safeScale, halfpoint);
        const effScale = DIMENSION_SCALE_MODE[dim] === 'absolute' ? 1 : safeScale;
        const slope = resolveDimensionDerivative(dim, linear, effScale, halfpoint, score);
        const variance = slope * slope * penaltyVariance[dim];
        const stdError = Math.sqrt(Math.max(0, variance));
        dimVariance[dim] = variance;
        dimEntries[dim] = {
            score: roundTwo(score),
            stdError: roundFour(stdError),
            lower95: roundTwo(clampScore(score - Z_SCORE_95 * stdError)),
            upper95: roundTwo(clampScore(score + Z_SCORE_95 * stdError)),
        };
    }
    return { dimEntries, dimVariance };
}

function computeCompositeUncertainty(
    input: QualityUncertaintyInput,
    dimEntries: Record<QualityDimension, DimensionUncertainty>,
    dimVariance: Record<QualityDimension, number>,
): DimensionUncertainty {
    const activeDims = input.evaluatedDimensions ?? ALL_QUALITY_DIMENSIONS;
    let activeWeightSum = 0;
    for (const dim of activeDims) {
        const w = input.weights[dim] ?? 0;
        if (w > 0) activeWeightSum += w;
    }

    let compositeVar = 0;
    const compositeScore = clampScore(input.compositeScore);
    if (activeWeightSum > MIN_COMPOSITE_DENOM && compositeScore > 0) {
        for (const dim of activeDims) {
            const rawWeight = input.weights[dim] ?? 0;
            if (rawWeight <= 0) continue;
            const normWeight = rawWeight / activeWeightSum;
            const dimScore = Math.max(1, dimEntries[dim].score);
            const sensitivity = (compositeScore * normWeight) / dimScore;
            compositeVar += sensitivity * sensitivity * dimVariance[dim];
        }
    }

    const compositeStdErr = Math.sqrt(Math.max(0, compositeVar));
    return {
        score: roundTwo(compositeScore),
        stdError: roundFour(compositeStdErr),
        lower95: roundTwo(clampScore(compositeScore - Z_SCORE_95 * compositeStdErr)),
        upper95: roundTwo(clampScore(compositeScore + Z_SCORE_95 * compositeStdErr)),
    };
}

/**
 * Propagates conjugate Beta(tp + 0.5, fp + 0.5) rule-confidence variances through
 * hyperbolic density scaling and weighted geometric aggregation to derive 95% CIs.
 *
 * @param input - Evaluated issues, dimension indices, weights, scale, and calibration stats.
 * @returns Per-dimension and composite standard errors and clamped [0, 100] 95% intervals.
 */
export function propagateQualityUncertainty(
    input: QualityUncertaintyInput,
): QualityUncertaintyBreakdown {
    const halfpoint = resolvePositiveFinite(input.halfpoint, SATURATION_HALFPOINT);
    const safeScale = resolvePositiveFinite(input.scaleFactor, 1);
    const byRule =
        input.calibrationByRule ??
        (input.calibrationStats && input.calibrationStats.length > 0
            ? indexRuleStats(input.calibrationStats)
            : undefined);

    const penaltyVariance = accumulatePenaltyVariances(input.issues, byRule);
    const { dimEntries, dimVariance } = computeDimensionUncertainties(input, penaltyVariance, {
        safeScale,
        halfpoint,
    });
    const composite = computeCompositeUncertainty(input, dimEntries, dimVariance);

    return {
        dimensions: dimEntries,
        composite,
    };
}
