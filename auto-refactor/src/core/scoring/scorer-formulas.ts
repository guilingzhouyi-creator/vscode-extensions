/**
 * Module: Core Engine — Quality Scorer Computation Formulas & Partitioning
 * File Path: src/core/scoring/scorer-formulas.ts
 * Architecture Role: Mathematical helpers and pure functional transformations for
 *   dimension evaluation, composite score weighting, grade resolution, and scale dampening.
 * Dependencies & Triggers: Consumes scoringTypes, dimensionDeductions, and types;
 *   called by QualityScorer.
 * Responsibilities:
 *   1. Resolve active and un-evaluated dimensions per ScanConfig.
 *   2. Group rationales and audit trail entries by quality dimension.
 *   3. Compute LOC-weighted composite score and measured weight coverage.
 *   4. Apply scale-normalized log dampening for large files.
 *   5. Calculate grade cutoffs and statistical confidence.
 * Exit Semantics & Design Rationale: Pure math functions; zero I/O; deterministic.
 */

import type { FileMetric, ScanConfig } from '../types';
import type {
    QualityDimension,
    QualityGrade,
    QualityScoreRationale,
    QualityWeights,
} from './scoringTypes';
import { ALL_QUALITY_DIMENSIONS, DIMENSION_ANALYZERS, DIMENSION_SCALE_MODE } from './scoringTypes';
import {
    DEFAULT_SCORING_CONFIG,
    type EpistemicCeilingScoringConfig,
    type QualityScoringConfig,
    type SecurityCeilingScoringConfig,
} from './scoring-parameters';
export {
    clamp,
    clampRatio,
    clampScore,
    safeDivide,
    isWithinCorridor,
    assertWithinCorridor,
    sanitizeBound,
    DEFAULT_CORRIDOR_EPSILON,
} from '../math/numerical-corridor';

/** Maximum nominal scale reference (mathematical 100-point scale upper bound). */
export const DIMENSION_MAX_SCORE = 100;
/** Irreducible minimum gap keeping asymptotic ceilings strictly below 100.00. */
export const MIN_EPISTEMIC_GAP = 0.01;
/** Theoretical asymptotic ceiling for clean default evaluation (< 100.0). */
export const THEORETICAL_SCORE_CEILING =
    Math.round(
        (DIMENSION_MAX_SCORE - DEFAULT_SCORING_CONFIG.quality.epistemicCeiling.baseReserve) *
            DIMENSION_MAX_SCORE,
    ) / DIMENSION_MAX_SCORE;
/**
 * Grade cut-offs on the 0-100 composite score, evenly spaced by 10.
 *
 * The previous 95/85/75/65/50 spread gave the F band a 50-point span while A+ had only 5,
 * so an F covered nearly as much range as A through D combined and read as a catch-all.
 * Even spacing makes each band describe the same amount of quality.
 */
export const GRADE_A_PLUS_MIN = 90;
/** Grade A minimum threshold. */
export const GRADE_A_MIN = 80;
/** Grade B minimum threshold. */
export const GRADE_B_MIN = 70;
/** Grade C minimum threshold. */
export const GRADE_C_MIN = 60;
/** Grade D minimum threshold. */
export const GRADE_D_MIN = 50;
/** Composite rounding: two decimal places (0.01 precision). */
export const SCORE_ROUNDING = 100;
/** Confidence floor threshold. */
export const CONFIDENCE_FLOOR = 0.6;
/** Confidence line cap upper bound. */
export const CONFIDENCE_LINE_CAP = 300;
/** Confidence line scaling factor. */
export const CONFIDENCE_LINE_SCALE = 750;
/**
 * Volume multiplier applied to the confidence ramp at project scope.
 *
 * A repository is an order of magnitude larger than a typical file, so the same divisor
 * would saturate baseConfidence to 1.0 immediately and erase the volume term. Multiplying
 * the scale keeps a project on a comparable curve to a file instead of always at the ceiling.
 */
export const PROJECT_SCALE_FACTOR = 20;
/** Fallback metric size when a file has no metric entry. */
export const DEFAULT_METRIC_LINES = 50;
/** Percentage scale used when rounding confidence to two decimals. */
export const PERCENT_SCALE = 100;
/** Confidence calculation scope identifiers. */
export const CONFIDENCE_SCOPE_PROJECT = 'project';
/** Per-file confidence scope, where evidence is bounded to statements within one source file. */
export const CONFIDENCE_SCOPE_FILE = 'file';

const DEFAULT_FALLBACK_RULE = 'metric';
const SCALE_FACTOR_PRECISION = 4;
const SCALE_MODE_ABSOLUTE_STR = 'absolute';

/**
 * Evaluates whether an analyzer is enabled under the given ScanConfig.
 */
function isAnalyzerActive(analyzerId: string, config?: ScanConfig): boolean {
    if (config === undefined) return true;
    const declaration = config.analyzers?.[analyzerId];
    return declaration !== undefined && declaration.enabled !== false;
}

function filterActiveAnalyzers(declared: readonly string[], config?: ScanConfig): string[] {
    const active: string[] = [];
    for (const analyzerId of declared) {
        if (isAnalyzerActive(analyzerId, config)) {
            active.push(analyzerId);
        }
    }
    return active;
}

function createDimensionBucket(): {
    points: number;
    effectivePoints: number;
    entries: { rule: string; points: number; reason: string }[];
} {
    return { points: 0, effectivePoints: 0, entries: [] };
}

/**
 * Determine which quality dimensions were evaluated under the given scan configuration.
 *
 * @param config - Optional ScanConfig to inspect enabled analyzers.
 * @returns Partitioned dimensions and active analyzer sets.
 */
export function calculateEvaluatedDimensions(config?: ScanConfig): {
    evaluatedBy: Partial<Record<QualityDimension, string[]>>;
    notEvaluated: QualityDimension[];
    evaluatedDimensions: QualityDimension[];
} {
    const evaluatedBy: Partial<Record<QualityDimension, string[]>> = {};
    const notEvaluated: QualityDimension[] = [];
    const evaluatedDimensions: QualityDimension[] = [];

    for (const dim of ALL_QUALITY_DIMENSIONS) {
        const declared = DIMENSION_ANALYZERS[dim];
        const active = filterActiveAnalyzers(declared, config);
        evaluatedBy[dim] = active;
        if (active.length === 0) {
            notEvaluated.push(dim);
        } else {
            evaluatedDimensions.push(dim);
        }
    }

    return { evaluatedBy, notEvaluated, evaluatedDimensions };
}

/**
 * Aggregate deduction entries and net penalty points by quality dimension.
 *
 * `points` is the linear sum of the entries, so a consumer can add the audit trail up
 * and recover it exactly. `effectivePoints` is what the index curve actually consumed:
 * it differs from `points` once scale dampening compresses a large file, and it is the
 * value `DIMENSION_MAX_SCORE - indices[dim]` reconciles against. Publishing both keeps
 * the two previously-conflicting numbers distinguishable instead of overwriting one
 * with the other.
 *
 * @param rationales - Recorded rationale items from deduction applier.
 * @param linearPoints - Linear accumulated penalty points per dimension.
 * @param effectivePoints - Post-curve penalty points per dimension.
 * @returns Audit trail map partitioned by quality dimension.
 */
export function groupDeductionsByDimension(
    rationales: QualityScoreRationale[],
    linearPoints: Record<QualityDimension, number>,
    effectivePoints: Record<QualityDimension, number>,
): Record<
    QualityDimension,
    {
        points: number;
        effectivePoints: number;
        entries: { rule: string; points: number; reason: string }[];
    }
> {
    const deductionsByDimension = {} as Record<
        QualityDimension,
        {
            points: number;
            effectivePoints: number;
            entries: { rule: string; points: number; reason: string }[];
        }
    >;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        deductionsByDimension[dim] = createDimensionBucket();
    }
    for (const entry of rationales) {
        const bucket = deductionsByDimension[entry.dimension];
        const points = -entry.delta;
        bucket.points += points;
        bucket.entries.push({
            rule: entry.rule ?? DEFAULT_FALLBACK_RULE,
            points,
            reason: entry.reason,
        });
    }
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        deductionsByDimension[dim].points = linearPoints[dim];
        deductionsByDimension[dim].effectivePoints = effectivePoints[dim];
    }
    return deductionsByDimension;
}

/**
 * Floor applied to a dimension index before the weighted geometric mean, in index units.
 *
 * The geometric mean is undefined at 0, and a repository with one collapsed axis must not be
 * reported as 0 overall (that would make the aggregate carry no information). Clamping each
 * index to this floor keeps the aggregate strictly inside (0, 100] while still punishing a
 * collapsed axis: one axis at the floor and nine at 100 yields ~85, against 90 for the
 * arithmetic mean, so the shortfall registers without the whole score collapsing.
 */
export const COMPOSITE_INDEX_FLOOR = DEFAULT_SCORING_CONFIG.compositeIndexFloor;

/**
 * Calculate the weighted composite score and measured weight coverage.
 *
 * The composite is a weighted geometric mean rather than an arithmetic one. An arithmetic
 * mean lets nine full-score axes hide a collapsed one (0 plus nine 100s averaged to 90), which
 * overstates a repository whose weakest axis is failing. The geometric mean is bounded by the
 * minimum index, so a single weak axis necessarily pulls the aggregate down in proportion to
 * how weak it is, while `coverage` stays an arithmetic weight ratio and is unaffected.
 *
 * @param rawScores - Unweighted score per dimension (0-100).
 * @param evaluatedDimensions - List of active dimensions evaluated in scan.
 * @param weights - Scoring weight configuration.
 * @param indexFloor - Strictly positive floor applied before the geometric mean.
 * @param indexCeiling - Asymptotic ceiling applied to dimensions and composite score.
 * @returns Composite score rounded to one decimal and coverage ratio.
 */
export function computeCompositeScore(
    rawScores: Record<QualityDimension, number>,
    evaluatedDimensions: QualityDimension[],
    weights: QualityWeights,
    indexFloor: number = COMPOSITE_INDEX_FLOOR,
    indexCeiling: number = THEORETICAL_SCORE_CEILING,
): { compositeScore: number; coverage: number } {
    const safeCeiling = Math.min(DIMENSION_MAX_SCORE - MIN_EPISTEMIC_GAP, indexCeiling);
    // A negative or non-finite weight makes the weighted mean meaningless rather than
    // merely skewed, and the previous `totalWeight || 1` fallback silently turned that
    // into an arbitrary score, so reject the configuration at the boundary instead.
    let overallWeight = 0;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        const dimWeight = weights[dim];
        if (typeof dimWeight !== 'number' || !Number.isFinite(dimWeight) || dimWeight < 0) {
            throw new RangeError(
                `quality weight for "${dim}" must be a finite non-negative number, got ${String(dimWeight)}`,
            );
        }
        overallWeight += dimWeight;
    }

    let logSum = 0;
    let totalWeight = 0;
    for (const dim of evaluatedDimensions) {
        const dimWeight = weights[dim];
        const index = Math.max(indexFloor, Math.min(safeCeiling, rawScores[dim]));
        logSum += dimWeight * Math.log(index);
        totalWeight += dimWeight;
    }
    const coverage =
        overallWeight === 0
            ? 1
            : Math.round((totalWeight / overallWeight) * SCORE_ROUNDING) / SCORE_ROUNDING;

    // A zero total weight means no dimension was measured at all, which happens on a narrow
    // scan (e.g. only the simplify analyzer runs, and it witnesses none of the ten axes).
    // That is missing data, not a misconfiguration, so it reports as no score with full
    // coverage rather than being coerced to 0 and graded F. A negative or non-finite weight
    // is a genuine misconfiguration and was already rejected above.
    if (evaluatedDimensions.length === 0) {
        return { compositeScore: Number.NaN, coverage };
    }
    if (totalWeight <= 0) {
        throw new RangeError(
            'composite score is undefined: every measured dimension has zero weight',
        );
    }
    const compositeScore = Math.min(
        safeCeiling,
        Math.round(Math.exp(logSum / totalWeight) * SCORE_ROUNDING) / SCORE_ROUNDING,
    );
    return { compositeScore, coverage };
}

/**
 * Whether a composite score was actually measured.
 *
 * A composite is NaN when no dimension carried a weight, which happens on a narrow scan
 * where the enabled analyzers witness none of the axes. NaN is not "zero": every comparison
 * against it is false, so an unguarded `after - before` yields NaN, a NaN delta fails both
 * `> threshold` and `< -threshold`, and the code silently falls through to its default
 * branch. Downstream consumers must test measurability before doing arithmetic.
 *
 * @param score - Composite score, possibly NaN.
 * @returns True when the score is a real measurement.
 */
export function isMeasured(score: number): boolean {
    return Number.isFinite(score);
}

/** Floating-point precision epsilon for score comparisons */
export const SCORE_EPSILON = 1e-4;

/**
 * Checks whether two score values are equal within precision tolerance.
 *
 * @param scoreA - First score value.
 * @param scoreB - Second score value.
 * @param tolerance - Comparison precision tolerance bound.
 * @returns True if absolute difference is within tolerance.
 */
export function isScoreEqual(scoreA: number, scoreB: number, tolerance = SCORE_EPSILON): boolean {
    return Math.abs(scoreA - scoreB) <= tolerance;
}

/**
 * Difference between two composite scores, or null when either side is unmeasured.
 *
 * Callers that report a numeric delta need a way to say "not comparable" without inventing
 * a zero, which would read as "no change" rather than "no data".
 *
 * @param before - Composite score before the change.
 * @param after - Composite score after the change.
 * @returns The signed difference, or null when either side is unmeasured.
 */
export function scoreDelta(before: number, after: number): number | null {
    if (!isMeasured(before) || !isMeasured(after)) {
        return null;
    }
    return Math.round((after - before) * SCORE_ROUNDING) / SCORE_ROUNDING;
}

/**
 * Map a numeric composite score to a letter grade.
 *
 * A NaN composite means no dimension was measured, which is not the same as a bad score:
 * grading it 'F' would report missing data as a failing verdict. The caller sees 'N/A'
 * instead and is expected to check `coverage` before quoting a grade.
 *
 * @param compositeScore - Computed composite score (0-100), or NaN when nothing was measured.
 * @returns Matching QualityGrade, or 'N/A' when no dimension contributed a weight.
 */
export function resolveQualityGrade(compositeScore: number): QualityGrade {
    if (Number.isNaN(compositeScore)) return 'N/A';
    if (compositeScore >= GRADE_A_PLUS_MIN) return 'A+';
    if (compositeScore >= GRADE_A_MIN) return 'A';
    if (compositeScore >= GRADE_B_MIN) return 'B';
    if (compositeScore >= GRADE_C_MIN) return 'C';
    return compositeScore >= GRADE_D_MIN ? 'D' : 'F';
}

/**
 * Compute statistical confidence adjusted for measured volume and coverage.
 *
 * Two regimes, because a single file and a whole repository are different populations:
 *
 * - File scope: confidence rises with the file's own line count, capped at
 *   `CONFIDENCE_LINE_CAP`. A 20-line file cannot support a strong claim.
 * - Project scope: the "lines" figure is the repository total, which passes the file cap
 *   immediately, so the old code reduced `confidence` to exactly `coverage` for every
 *   repository above ~300 lines and the volume term stopped existing. The cap is not applied
 *   here; a larger sample genuinely is more evidence.
 *
 * @param lines - Evidence volume: a file's non-blank lines, or a repository total.
 * @param coverage - Dimension coverage ratio (0-1).
 * @param scope - Whether `lines` describes one file or the whole repository.
 * @param stabilityFactor - Optional empirical stability multiplier in [0.1, 1.0].
 * @returns Confidence score clamped between floor and 1.
 */
export function calculateConfidenceFromVolume(
    lines: number,
    coverage: number,
    scope: 'file' | 'project',
    stabilityFactor = 1.0,
): number {
    const effective = scope === 'file' ? Math.min(lines, CONFIDENCE_LINE_CAP) : lines;
    // A repository's total is unbounded, so the ramp is scaled by an order of magnitude
    // relative to the file case to keep the curve in a comparable range.
    const scale =
        scope === 'file' ? CONFIDENCE_LINE_SCALE : CONFIDENCE_LINE_SCALE * PROJECT_SCALE_FACTOR;
    const baseConfidence = Math.min(
        1.0,
        Math.max(
            CONFIDENCE_FLOOR,
            Math.round((CONFIDENCE_FLOOR + effective / scale) * PERCENT_SCALE) / PERCENT_SCALE,
        ),
    );
    const safeStability = Math.min(1.0, Math.max(0.1, stabilityFactor));
    const effectiveFloor = CONFIDENCE_FLOOR * safeStability;
    return (
        Math.round(
            Math.max(effectiveFloor, baseConfidence * coverage * safeStability) * PERCENT_SCALE,
        ) / PERCENT_SCALE
    );
}

/**
 * Compute statistical confidence adjusted for measured file size and coverage.
 *
 * @param metric - Computed file metric measurements.
 * @param coverage - Dimension coverage ratio (0-1).
 * @returns Confidence score clamped between floor and 1.
 */
export function calculateConfidence(
    metric: FileMetric | null | undefined,
    coverage: number,
): number {
    return calculateConfidenceFromVolume(
        metric?.nonBlankLines ?? DEFAULT_METRIC_LINES,
        coverage,
        'file',
    );
}

/**
 * Half-point of the dimension index curve, in density units (deduction points per 100
 * lines). At `density == SATURATION_HALFPOINT` the index is exactly 50, so a dimension
 * must accumulate half this density before it reads as half healthy.
 *
 * The previous form was `min(rawPoints, 100 * (1 - e^(-density/40)))`. Its `min`
 * hard-clamped the penalty at 100, so every density past ~240 collapsed to index 0 and a
 * dimension carrying 24840 points became indistinguishable from one carrying 1230. The
 * reciprocal form asymptotes to 0 instead of to the 100-point ceiling, keeping extreme
 * cases strictly ordered and reportable.
 *
 * Re-exported from the parameter SSOT so a tuned configuration and this published constant can
 * never drift apart; `applyScaleDampedScores` accepts an explicit override for per-scan tuning.
 */
export const SATURATION_HALFPOINT = DEFAULT_SCORING_CONFIG.quality.saturationHalfpoint;

/**
 * Compute the theoretical code security ceiling based on attack surface exposure.
 *
 * Implements the Dual-Track Bounded Subtractive Model, breaking the hardcoded 100.0
 * ceiling. Clean code ceiling falls in [99.50, 100.00] (or [99.20, 99.80]) depending on
 * exported symbols (API attack surface) and code volume (LOC attack surface).
 *
 * @param metric - Optional precomputed lexical file metric.
 * @param scaleFactor - Optional file scale factor relative to the 100 LOC baseline (defaults to 1).
 * @param config - Optional attack surface coefficients; defaults to the scoring SSOT.
 * @returns Attack-surface-damped theoretical maximum security score.
 */
export function computeSecurityCeiling(
    metric?: FileMetric | null,
    scaleFactor = 1,
    config: SecurityCeilingScoringConfig = DEFAULT_SCORING_CONFIG.quality.securityCeiling,
): number {
    const expSymbols = metric?.exportedSymbols ?? 0;
    const lines = metric?.nonBlankLines ?? scaleFactor * config.baselineLines;
    const expTerm = config.exportWeight * Math.tanh(Math.max(0, expSymbols) / config.exportLimit);
    const locTerm = config.locWeight * Math.tanh(Math.max(0, lines) / config.locLimit);
    const reserve = Math.max(MIN_EPISTEMIC_GAP, config.epistemicBaseReserve);
    const discount = reserve + config.maxDiscount * (expTerm + locTerm);
    return Math.min(
        DIMENSION_MAX_SCORE - MIN_EPISTEMIC_GAP,
        Math.round((DIMENSION_MAX_SCORE - discount) * SCORE_ROUNDING) / SCORE_ROUNDING,
    );
}

/**
 * Compute the epistemic & structural-surface asymptote for non-security dimensions.
 *
 * Even with zero static findings, finite AST rules leave unverified runtime, concurrency, and
 * cross-module semantics (Rice's theorem uncertainty), so clean scores remain strictly below 100.
 *
 * @param metric - Optional precomputed lexical file metric.
 * @param scaleFactor - Optional file scale factor relative to the 100 LOC baseline.
 * @param config - Optional epistemic ceiling parameters; defaults to the scoring SSOT.
 * @returns Strictly sub-100 theoretical ceiling for the dimension.
 */
export function computeEpistemicCeiling(
    metric?: FileMetric | null,
    scaleFactor = 1,
    config: EpistemicCeilingScoringConfig = DEFAULT_SCORING_CONFIG.quality.epistemicCeiling,
): number {
    const expSymbols = metric?.exportedSymbols ?? 0;
    const lines = metric?.nonBlankLines ?? scaleFactor * config.baselineLines;
    const surfaceLoad =
        config.volumeWeight * (Math.max(0, lines) / config.volumeHalfPointLines) +
        config.exportWeight * (Math.max(0, expSymbols) / config.exportSurfaceHalfPoint);
    const saturatedLoad =
        Number.isFinite(surfaceLoad) && surfaceLoad > 0 ? surfaceLoad / (1 + surfaceLoad) : 0;
    const reserve = Math.max(MIN_EPISTEMIC_GAP, config.baseReserve);
    const discount = reserve + config.maxSurfaceDiscount * saturatedLoad;
    return Math.min(
        DIMENSION_MAX_SCORE - MIN_EPISTEMIC_GAP,
        Math.round((DIMENSION_MAX_SCORE - discount) * SCORE_ROUNDING) / SCORE_ROUNDING,
    );
}

/**
 * Resolve the theoretical epistemic upper bound for a given quality dimension.
 *
 * @param dim - Target quality dimension.
 * @param metric - Optional file metric for attack-surface and volume sensitivity.
 * @param scaleFactor - Optional scale factor relative to 100 LOC.
 * @param config - Quality curve configuration.
 * @returns Strictly sub-100 dimension ceiling.
 */
export function computeDimensionCeiling(
    dim: QualityDimension,
    metric?: FileMetric | null,
    scaleFactor = 1,
    config: QualityScoringConfig = DEFAULT_SCORING_CONFIG.quality,
): number {
    if (dim === 'codeSecurity') {
        return computeSecurityCeiling(metric, scaleFactor, config.securityCeiling);
    }
    return computeEpistemicCeiling(metric, scaleFactor, config.epistemicCeiling);
}

/**
 * Computes scores across all dimensions, applying scale-normalized hyperbolic density
 * dampening across non-absolute dimensions and dual-track bounded subtractive scoring for
 * codeSecurity to eliminate discontinuous step-cliffs and hardcoded 100.0 ceilings.
 *
 * `absolute` dimensions score by absolute defect count. For codeSecurity, an attack surface
 * exposure ceiling is derived via `computeSecurityCeiling` (factoring in exported symbols
 * and non-blank lines), scoring clean code at the dynamic ceiling and deducting defect
 * penalties directly against that bound. All other dimensions uniformly adopt hyperbolic
 * density decay using `effectiveScale = Math.max(1, safeScale)` rather than switching
 * modes at `scaleFactor <= 1`, ensuring continuous behavior across all file sizes.
 * Numeric guards ensure non-finite inputs resolve cleanly to valid scores.
 *
 * @param deductionPoints - Net penalty points per dimension.
 * @param scaleFactor - Ratio of file lines to baseline (100 LOC).
 * @param metric - Optional precomputed lexical file metric for attack surface ceiling derivation.
 * @param config - Optional quality curve parameters; defaults to the scoring SSOT.
 * @returns Dimension scores mapped in [0, 100].
 */
/**
 * Normalizes input scale factor to a safe positive number.
 *
 * Three continuous segments, so neither a micro-file nor a monolithic file can game the curve:
 *
 * - `s < 1`: rational smoothing into `(microFileFloorScale, 1)`, matching the previous
 *   `(100s + 25) / 125` mapping at the default floor of 0.2.
 * - `1 <= s <= knee`: identity, so a 100-1000 line file keeps its literal scale.
 * - `s > knee`: logarithmic damping `knee + w * ln(1 + (s - knee) / w)`. Without it a 10,000
 *   line file carried `s = 100`, which divided a real defect count into a tiny density and let
 *   the hyperbolic curve report a near-ceiling index for a badly bloated file. The segment is
 *   C1-continuous at the knee: value `knee` and slope `1` on both sides.
 *
 * @param scaleFactor - Ratio of file lines to the 100-line baseline, possibly non-positive.
 * @param config - Optional quality curve parameters; defaults to the scoring SSOT.
 * @returns A strictly positive factor; non-finite or non-positive inputs collapse to the floor.
 */
export function sanitizeScaleFactor(
    scaleFactor: number,
    config: QualityScoringConfig = DEFAULT_SCORING_CONFIG.quality,
): number {
    const safeScale =
        typeof scaleFactor === 'number' && Number.isFinite(scaleFactor) && scaleFactor > 0
            ? scaleFactor
            : 1;
    if (safeScale < 1.0) {
        // Linear blend from the floor at an empty file to 1.0 at the 100-line baseline: the
        // default floor of 0.2 reproduces the previous (100s + 25) / 125 mapping exactly while
        // letting a tuned floor move the lower asymptote without changing the endpoint.
        const floor = config.microFileFloorScale;
        return +(floor + (1 - floor) * safeScale).toFixed(SCALE_FACTOR_PRECISION);
    }
    if (safeScale <= config.macroFileKneeScale) {
        return +safeScale.toFixed(SCALE_FACTOR_PRECISION);
    }
    const knee = config.macroFileKneeScale;
    const weight = config.macroFileLogWeight;
    const damped = knee + weight * Math.log(1 + (safeScale - knee) / weight);
    return +damped.toFixed(SCALE_FACTOR_PRECISION);
}

/**
 * Normalizes raw deduction point to a non-negative finite number.
 */
function sanitizeDeduction(raw: number | undefined): number {
    return typeof raw === 'number' && Number.isFinite(raw) ? Math.max(0, raw) : 0;
}

/**
 * Computes dimension score for codeSecurity taking attack surface ceiling into account.
 */
function computeSecurityDimensionScore(rawPoints: number, securityCeiling: number): number {
    if (rawPoints <= 0) {
        return securityCeiling;
    }
    const absoluteScore = Math.max(
        0,
        Math.round((securityCeiling - rawPoints) * SCORE_ROUNDING) / SCORE_ROUNDING,
    );
    return Number.isFinite(absoluteScore) ? absoluteScore : securityCeiling;
}

/**
 * Computes standard dimension score using either absolute count or hyperbolic density decay.
 */
function computeStandardDimensionScore(
    dim: QualityDimension,
    rawPoints: number,
    effectiveScale: number,
    curve: { readonly halfpoint: number; readonly ceiling: number },
): number {
    const { halfpoint, ceiling: dimensionCeiling } = curve;
    if (rawPoints <= 0) {
        return dimensionCeiling;
    }
    if (DIMENSION_SCALE_MODE[dim] === SCALE_MODE_ABSOLUTE_STR) {
        const absoluteScore = Math.max(
            0,
            Math.round((dimensionCeiling - rawPoints) * SCORE_ROUNDING) / SCORE_ROUNDING,
        );
        return Number.isFinite(absoluteScore) ? absoluteScore : dimensionCeiling;
    }
    const density = rawPoints / effectiveScale;
    const score = (dimensionCeiling * halfpoint) / (halfpoint + density);
    return Number.isFinite(score)
        ? Math.max(0, Math.min(dimensionCeiling, score))
        : dimensionCeiling;
}

/**
 * Compute dimension quality scores from raw deduction points applying
 * scale-damping and generalized epistemic ceilings (< 100.0).
 *
 * @param deductionPoints - Map of quality dimensions to accumulated raw deduction points.
 * @param scaleFactor - Codebase or file scale factor damping factor.
 * @param metric - Optional file metric for computing surface-aware ceilings.
 * @param config - Optional quality curve parameters; defaults to the scoring SSOT.
 * @returns Record of quality dimension scores mapped to their strictly sub-100 scale-damped scores.
 */
export function applyScaleDampedScores(
    deductionPoints: Record<QualityDimension, number>,
    scaleFactor: number,
    metric?: FileMetric | null,
    config: QualityScoringConfig = DEFAULT_SCORING_CONFIG.quality,
): Record<QualityDimension, number> {
    const rawScores = {} as Record<QualityDimension, number>;
    const effectiveScale = sanitizeScaleFactor(scaleFactor, config);
    const ceilingScale = metric !== undefined ? effectiveScale : 1;
    const securityCeiling = computeSecurityCeiling(metric, ceilingScale, config.securityCeiling);
    const generalCeiling = computeEpistemicCeiling(metric, ceilingScale, config.epistemicCeiling);
    const standardCurve = {
        halfpoint: config.saturationHalfpoint,
        ceiling: generalCeiling,
    };

    for (const dim of ALL_QUALITY_DIMENSIONS) {
        const rawPoints = sanitizeDeduction(deductionPoints[dim]);
        rawScores[dim] =
            dim === 'codeSecurity'
                ? computeSecurityDimensionScore(rawPoints, securityCeiling)
                : computeStandardDimensionScore(dim, rawPoints, effectiveScale, standardCurve);
    }
    return rawScores;
}

/**
 * Evaluates project-level dimension indices directly from summed linear deductions before
 * non-linear hyperbolic saturation (eliminating Jensen's inequality file-splitting inflation)
 * without compressing healthy multi-file project LOC through single-file `macroFileKneeScale`.
 *
 * @param totalLinearDeductions - Sum of linear deduction points across all evaluated files.
 * @param totalProjectLines - Total non-blank LOC summed across evaluated files.
 * @param config - Quality curve parameters.
 * @returns Scale-invariant macro dimension indices bounded by project epistemic ceilings.
 */
export function applyMacroProjectScores(
    totalLinearDeductions: Record<QualityDimension, number>,
    totalProjectLines: number,
    config: QualityScoringConfig = DEFAULT_SCORING_CONFIG.quality,
): Record<QualityDimension, number> {
    const rawScale =
        Number.isFinite(totalProjectLines) && totalProjectLines > 0
            ? totalProjectLines / config.securityCeiling.baselineLines
            : config.microFileFloorScale;
    const effectiveProjectScale = rawScale < 1.0 ? sanitizeScaleFactor(rawScale, config) : rawScale;
    const ceilingScale = Math.max(1, rawScale);
    const securityCeiling = computeSecurityCeiling(null, ceilingScale, config.securityCeiling);
    const generalCeiling = computeEpistemicCeiling(null, ceilingScale, config.epistemicCeiling);
    const standardCurve = {
        halfpoint: config.saturationHalfpoint,
        ceiling: generalCeiling,
    };

    const macroScores = {} as Record<QualityDimension, number>;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        const rawPoints = sanitizeDeduction(totalLinearDeductions[dim]);
        macroScores[dim] =
            dim === 'codeSecurity'
                ? computeSecurityDimensionScore(rawPoints, securityCeiling)
                : computeStandardDimensionScore(
                      dim,
                      rawPoints,
                      effectiveProjectScale,
                      standardCurve,
                  );
    }
    return macroScores;
}

/**
 * Recover the penalty a dimension index reflects, in index units.
 *
 * The index is not `100 - points`: the density curve compresses the penalty, so the gap
 * between the ceiling and the index is the penalty the curve actually charged. Publishing
 * it as `effectivePoints` keeps `DIMENSION_MAX_SCORE - indices[dim]` reconcilable by a
 * consumer, while `points` carries the uncompressed linear total the curve consumed.
 *
 * @param index - Computed dimension index (0-100).
 * @returns Penalty in index units, in [0, 100].
 */
export function effectivePenaltyFromIndex(index: number): number {
    const clamped = Math.max(0, Math.min(DIMENSION_MAX_SCORE, index));
    return DIMENSION_MAX_SCORE - clamped;
}

/**
 * Accumulates LOC-weighted raw scores and rationales across all file metrics.
 *
 * @param fileQualityScores - Map of file path to individual QualityScoreBreakdown.
 * @param fileMetrics - Per-file metric records of this scan.
 * @returns Aggregated raw scores, total weight, collected rationales, and the files that
 *   were present in `fileMetrics` but had no score entry.
 */
export function accumulateProjectMetrics(
    fileQualityScores: Record<string, import('./scoringTypes').QualityScoreBreakdown>,
    fileMetrics: FileMetric[],
): {
    rawScores: Record<QualityDimension, number>;
    totalWeight: number;
    allRationales: QualityScoreRationale[];
    skippedFiles: string[];
} {
    const rawScores = {} as Record<QualityDimension, number>;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        rawScores[dim] = 0;
    }
    let totalWeight = 0;
    const allRationales: QualityScoreRationale[] = [];
    // A file present in `fileMetrics` but absent from `fileQualityScores` would otherwise
    // vanish from the project score while still being counted in `filesScanned`, leaving
    // no trace anywhere in the report. This cannot happen on the current cold path (both
    // are driven from the same array) but the warm/incremental path rebuilds the score map
    // separately, where a key mismatch (notably `\` vs `/` separators on Windows) would drop
    // the file silently. Counted and reported rather than skipped quietly.
    const skippedFiles: string[] = [];

    for (const metric of fileMetrics) {
        const fScore = fileQualityScores[metric.file];
        if (!fScore) {
            skippedFiles.push(metric.file);
            continue;
        }

        const weight = Math.max(1, metric.nonBlankLines || metric.lines || 1);
        totalWeight += weight;

        for (const dim of ALL_QUALITY_DIMENSIONS) {
            const dimScore = fScore.indices[dim] ?? THEORETICAL_SCORE_CEILING;
            rawScores[dim] += dimScore * weight;
        }

        if (fScore.rationales) {
            allRationales.push(...fScore.rationales);
        }
    }

    return { rawScores, totalWeight, allRationales, skippedFiles };
}

export * from './modernization-formulas';
