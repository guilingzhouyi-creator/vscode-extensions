/**
 * Module: Core Engine — Transparent Multi-Dimensional Quality Scoring
 * File Path: src/core/scoring/qualityScorer.ts
 * Architecture Role: In-memory scoring layer that converts analyzer Issue[] output and
 *   FileMetric data into an auditable QualityScoreBreakdown for reports and memory.
 * Dependencies & Triggers: Imports Issue, FileMetric, and ScanConfig from ../types,
 *   ScoringRationales from ../messages, and dimension contracts from ./scoringTypes;
 *   invoked by Analyzer scans, the dual-track pipeline, and callers of evaluateQualityScore.
 * Responsibilities: Merge optional partial weights over DEFAULT_QUALITY_WEIGHTS; orchestrate
 *   dimension deductions across issues and metrics; compute the weighted composite score,
 *   quality grade, and statistical confidence; and publish auditable rationales.
 * Exit Semantics & Design Rationale: Pure computation with no I/O and no throw paths;
 *   unmatched analyzer/rule combinations fall through to generic or zero deductions;
 *   every deduction records a rationale so output stays explainable, not black-box.
 */
import type { Issue, FileMetric, ScanConfig, ProjectArchetype } from '../types';
import type {
    QualityDimension,
    QualityScoreBreakdown,
    QualityScoreRationale,
    QualityWeights,
    QualityReviewProfile,
    PolyglotGeneralizationMetrics,
} from './scoringTypes';
import { calculatePolyglotGeneralizationIndex } from './modernization-formulas';
import { computePopoviciuDispersionPenalty, computeStatisticalMoments } from '../math';
import {
    ALL_QUALITY_DIMENSIONS,
    DEFAULT_QUALITY_WEIGHTS,
    DIMENSION_SCALE_MODE,
} from './scoringTypes';
import {
    FAMILY_DIMENSIONS,
    applyIssueDeductions,
    applyMetricDeductions,
    type IssueDeductionOptions,
} from './dimension-deductions';
import { evaluateTechnicalDebtAssessment } from './technical-debt-ratio';
import { ArchetypeWeightTuner } from './archetype-weight-tuner';
import { resolveScoringConfig, type QualityScoringConfig } from './scoring-parameters';
import {
    DIMENSION_MAX_SCORE,
    GRADE_A_PLUS_MIN,
    GRADE_A_MIN,
    GRADE_B_MIN,
    GRADE_C_MIN,
    GRADE_D_MIN,
    SCORE_ROUNDING,
    calculateEvaluatedDimensions,
    groupDeductionsByDimension,
    computeCompositeScore,
    resolveQualityGrade,
    calculateConfidence,
    calculateConfidenceFromVolume,
    applyScaleDampedScores,
    applyMacroProjectScores,
    computeDimensionCeiling,
    effectivePenaltyFromIndex,
    accumulateProjectMetrics,
    sanitizeScaleFactor,
    CONFIDENCE_SCOPE_PROJECT,
    THEORETICAL_SCORE_CEILING,
} from './scorer-formulas';
import { propagateQualityUncertainty } from './quality-uncertainty';

const LANG_SHELL = 'shell';
const DEFAULT_SCALE_REFERENCE_LINES = 100;
const MAX_REPORTED_RATIONALES = 10;
const MAX_DISPERSION_SCORE = 100;
const MIN_POSITIVE_MICRO_SCALE = 1e-6;

/** Files named in the skipped-file warning before the list is truncated. */
const SKIPPED_FILE_DETAIL_LIMIT = 5;

function buildIndexMappingDescription(halfpoint: number): string {
    return (
        'density dims (Michaelis-Menten / Hill rational decay): index = 100 * H / (H + linearPoints / sanitizeScaleFactor(lines / 100)), H = ' +
        `${halfpoint}; codeSecurity: index = max(0, securityCeiling - linearPoints); ` +
        'absolute dims: index = max(0, 100 - linearPoints)'
    );
}

function resolveDimensionLinearDeduction(
    dim: QualityDimension,
    fScore: QualityScoreBreakdown,
    scaleCtx: { readonly effScale: number; readonly halfpoint: number },
): number {
    const explicitLinear = fScore.deductionsByDimension?.[dim]?.points;
    if (typeof explicitLinear === 'number' && Number.isFinite(explicitLinear)) {
        return explicitLinear;
    }
    if (dim === 'codeSecurity' || DIMENSION_SCALE_MODE[dim] === 'absolute') {
        return Math.max(0, DIMENSION_MAX_SCORE - fScore.indices[dim]);
    }
    const clamped = Math.max(0.01, fScore.indices[dim]);
    return (
        ((DIMENSION_MAX_SCORE - clamped) / clamped) *
        scaleCtx.halfpoint *
        scaleCtx.effScale
    );
}

function buildSkippedFileWarning(skippedFiles: readonly string[]): string | undefined {
    if (skippedFiles.length === 0) return undefined;
    // Surfaced rather than swallowed: a file that leaves the project aggregate but
    // stays in `filesScanned` biases the composite downward with no visible cause.
    // Published on the breakdown so any consumer of the report can see it.
    return (
        `quality: ${skippedFiles.length} file(s) had metrics but no quality score and ` +
        `were excluded from the project aggregate: ${skippedFiles
            .slice(0, SKIPPED_FILE_DETAIL_LIMIT)
            .join(', ')}${skippedFiles.length > SKIPPED_FILE_DETAIL_LIMIT ? ', …' : ''}`
    );
}

function applyStrictSecurityAggregation(
    rawScores: Record<QualityDimension, number>,
    deductionPoints: Record<QualityDimension, number>,
    ctx: {
        readonly projectScale: number;
        readonly totalSecurityDeduction: number;
        readonly worstFileSecurityScore: number | undefined;
        readonly qualityConfig: QualityScoringConfig;
    },
): void {
    if (ctx.qualityConfig.securityAggregationMode !== 'strict-absolute') return;
    const secCeiling = computeDimensionCeiling(
        'codeSecurity',
        null,
        ctx.projectScale,
        ctx.qualityConfig,
    );
    const strictScore = Math.max(
        0,
        Math.round((secCeiling - ctx.totalSecurityDeduction) * SCORE_ROUNDING) / SCORE_ROUNDING,
    );
    rawScores.codeSecurity =
        ctx.worstFileSecurityScore !== undefined
            ? Math.min(secCeiling, strictScore, ctx.worstFileSecurityScore)
            : Math.min(secCeiling, strictScore);
    deductionPoints.codeSecurity = Math.max(0, DIMENSION_MAX_SCORE - rawScores.codeSecurity);
}

function collectWorstSecurityAndLinearTotals(
    fileQualityScores: Record<string, QualityScoreBreakdown>,
    fileMetrics: FileMetric[],
    qualityConfig: QualityScoringConfig,
): {
    readonly worstFileSecurityScore: number | undefined;
    readonly totalLinearDeductions: Record<QualityDimension, number>;
} {
    const totals = {} as Record<QualityDimension, number>;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        totals[dim] = 0;
    }
    let minSec: number | undefined;

    for (const metric of fileMetrics) {
        const fScore = fileQualityScores[metric.file];
        if (!fScore) continue;
        const secVal = fScore.indices.codeSecurity;
        if (typeof secVal === 'number' && Number.isFinite(secVal)) {
            minSec = minSec === undefined ? secVal : Math.min(minSec, secVal);
        }
        const fileLines = metric.nonBlankLines ?? metric.lines ?? DEFAULT_SCALE_REFERENCE_LINES;
        const rawScale =
            fileLines <= 0 ? MIN_POSITIVE_MICRO_SCALE : fileLines / DEFAULT_SCALE_REFERENCE_LINES;
        const effScale = sanitizeScaleFactor(rawScale, qualityConfig);
        for (const dim of ALL_QUALITY_DIMENSIONS) {
            totals[dim] += resolveDimensionLinearDeduction(dim, fScore, {
                effScale,
                halfpoint: qualityConfig.saturationHalfpoint,
            });
        }
    }

    return {
        worstFileSecurityScore:
            minSec === undefined ? undefined : Math.round(minSec * SCORE_ROUNDING) / SCORE_ROUNDING,
        totalLinearDeductions: totals,
    };
}

function resolveFileLanguage(ext: string): string | null {
    if (
        ext === '.ts' ||
        ext === '.tsx' ||
        ext === '.js' ||
        ext === '.jsx' ||
        ext === '.mjs' ||
        ext === '.cjs'
    ) {
        return 'typescript';
    }
    if (ext === '.py') return 'python';
    if (ext === '.rs') return 'rust';
    if (ext === '.go') return 'go';
    if (ext === '.gd') return 'gdscript';
    if (
        ext === '.ps1' ||
        ext === '.psm1' ||
        ext === '.psd1' ||
        ext === '.sh' ||
        ext === '.bash' ||
        ext === '.zsh'
    ) {
        return LANG_SHELL;
    }
    return null;
}

/**
 * Transparent Multi-Dimensional Quality Scorer.
 * Implements auditable scoring across 10 dimensions with zero black-box magic numbers.
 */
export class QualityScorer {
    private weights: QualityWeights;
    private hasExplicitCustomWeights: boolean;
    private tuner: ArchetypeWeightTuner;

    constructor(
        customWeights?: Partial<QualityWeights>,
        archetype?: ProjectArchetype | QualityReviewProfile,
    ) {
        this.tuner = new ArchetypeWeightTuner();
        this.hasExplicitCustomWeights = !!customWeights && Object.keys(customWeights).length > 0;
        const base = { ...DEFAULT_QUALITY_WEIGHTS, ...(customWeights || {}) };
        this.weights = archetype ? this.tuner.tuneWeights(archetype, base) : base;
    }

    /**
     * Evaluate the transparent quality breakdown for a single file.
     *
     * @param filePath - Path to the audited file.
     * @param issues - Detected issues for this file.
     * @param metric - Optional precomputed lexical file metric.
     * @param config - Optional ScanConfig to identify enabled analyzers.
     * @param options - Optional deduction control settings and penalty adjustment
     *   options (e.g. literal deduction suppression, evolutionary multipliers, and
     *   compounding dampening).
     * @returns Complete auditable quality score breakdown.
     */
    evaluateFile(
        filePath: string,
        issues: Issue[],
        metric?: FileMetric | null,
        config?: ScanConfig,
        options?: IssueDeductionOptions,
    ): QualityScoreBreakdown {
        const rationales: QualityScoreRationale[] = [];
        const deductionPoints = {} as Record<QualityDimension, number>;
        for (const dim of ALL_QUALITY_DIMENSIONS) {
            deductionPoints[dim] = 0;
        }

        const applyDeduction = (
            dim: QualityDimension,
            points: number,
            reason: string,
            rule?: string,
            line?: number,
        ) => {
            deductionPoints[dim] += points;
            rationales.push({
                dimension: dim,
                delta: -points,
                reason,
                rule,
                line,
            });
        };

        for (const issue of issues) {
            applyIssueDeductions(issue, applyDeduction, options);
        }

        if (metric) {
            applyMetricDeductions(metric, applyDeduction);
        }

        const lines = metric?.nonBlankLines ?? metric?.lines ?? DEFAULT_SCALE_REFERENCE_LINES;
        const scaleFactor =
            lines <= 0
                ? metric
                    ? MIN_POSITIVE_MICRO_SCALE
                    : 1
                : lines / DEFAULT_SCALE_REFERENCE_LINES;

        // Snapshot the linear totals before the curve consumes them: the index curve is not
        // invertible from the index alone, so the report has to carry both.
        const linearPoints = { ...deductionPoints };
        const scoringConfig = resolveScoringConfig(config?.scoring);
        const qualityConfig = scoringConfig.quality;
        const rawScores = applyScaleDampedScores(
            deductionPoints,
            scaleFactor,
            metric,
            qualityConfig,
        );
        const effectivePoints = {} as Record<QualityDimension, number>;
        for (const dim of ALL_QUALITY_DIMENSIONS) {
            effectivePoints[dim] = effectivePenaltyFromIndex(rawScores[dim]);
            deductionPoints[dim] = DIMENSION_MAX_SCORE - rawScores[dim];
        }

        const { evaluatedBy, notEvaluated, evaluatedDimensions } =
            calculateEvaluatedDimensions(config);
        const deductionsByDimension = groupDeductionsByDimension(
            rationales,
            linearPoints,
            effectivePoints,
        );

        const effectiveWeights =
            config?.archetype && !this.hasExplicitCustomWeights
                ? this.tuner.tuneWeights(config.archetype, this.weights)
                : this.weights;

        const { compositeScore, coverage } = computeCompositeScore(
            rawScores,
            evaluatedDimensions,
            effectiveWeights,
            scoringConfig.compositeIndexFloor,
        );
        const grade = resolveQualityGrade(compositeScore);
        const confidence = calculateConfidence(metric, coverage);
        const technicalDebt = evaluateTechnicalDebtAssessment(issues, lines);

        return {
            indices: rawScores,
            compositeScore,
            grade,
            confidence,
            weights: { ...effectiveWeights },
            technicalDebt,
            formulas: {
                indexMapping: buildIndexMappingDescription(
                    scoringConfig.quality.saturationHalfpoint,
                ),
                saturationHalfpoint: scoringConfig.quality.saturationHalfpoint,
                compositeIndexFloor: scoringConfig.compositeIndexFloor,
                dimensionScaleMode: { ...DIMENSION_SCALE_MODE },
                composite:
                    'exp(sum(weights[d] * ln(max(compositeIndexFloor, indices[d])) for d in evaluated) / sum(weights[d] for d in evaluated))',
                coverage: 'sum(weights[d] for d in evaluated) / sum(weights[d] for all dimensions)',
                confidence: 'clamp(baseConfidenceFromLines * coverage, floor, 1)',
                dispersion:
                    'Popoviciu inequality: D = clamp(1.0 - gamma * (sigma / sigma_max), 0, 1), sigma_max = 50.0',
                gradeCutoffs: [
                    { grade: 'A+', min: GRADE_A_PLUS_MIN },
                    { grade: 'A', min: GRADE_A_MIN },
                    { grade: 'B', min: GRADE_B_MIN },
                    { grade: 'C', min: GRADE_C_MIN },
                    { grade: 'D', min: GRADE_D_MIN },
                ],
                dimensionWeights: { ...this.weights },
                familyDimensions: { ...FAMILY_DIMENSIONS },
            },
            notEvaluated,
            coverage,
            deductionsByDimension,
            evaluatedBy,
            rationales,
            evaluatedAt: Date.now(),
        };
    }

    /**
     * Evaluate the project-level quality score breakdown by aggregating file quality scores
     * using code line weights (LOC-weighted micro-average), avoiding floor-clamping saturation.
     *
     * @param fileQualityScores - Map of file path to individual QualityScoreBreakdown.
     * @param fileMetrics - Per-file metric records of this scan.
     * @param config - Optional ScanConfig to identify enabled analyzers.
     * @param allIssues - Optional full list of scan issues for fallback.
     * @returns Aggregated project quality score breakdown.
     */
    evaluateProject(
        fileQualityScores: Record<string, QualityScoreBreakdown>,
        fileMetrics: FileMetric[],
        config?: ScanConfig,
        allIssues?: Issue[],
    ): QualityScoreBreakdown {
        const fileCount = Object.keys(fileQualityScores).length;
        if (fileCount === 0 || fileMetrics.length === 0) {
            return this.evaluateFile('PROJECT_OVERALL', allIssues ?? [], null, config);
        }

        const { rawScores, totalWeight, allRationales, skippedFiles } = accumulateProjectMetrics(
            fileQualityScores,
            fileMetrics,
        );
        const skippedFileWarning = buildSkippedFileWarning(skippedFiles);

        // At project level the per-file indices are already curve-shaped, so the linear
        // and effective views coincide: the gap between them only exists within a file.
        const deductionPoints = {} as Record<QualityDimension, number>;
        const divisor = totalWeight || 1;
        const scoringConfig = resolveScoringConfig(config?.scoring);
        const projectScale = Math.max(1, totalWeight / DEFAULT_SCALE_REFERENCE_LINES);
        const { worstFileSecurityScore, totalLinearDeductions } =
            collectWorstSecurityAndLinearTotals(
                fileQualityScores,
                fileMetrics,
                scoringConfig.quality,
            );

        if (scoringConfig.quality.projectAggregationMode === 'macro-jensen-free') {
            const macroIndices = applyMacroProjectScores(
                totalLinearDeductions,
                totalWeight,
                scoringConfig.quality,
            );
            for (const dim of ALL_QUALITY_DIMENSIONS) {
                rawScores[dim] = Math.round(macroIndices[dim] * SCORE_ROUNDING) / SCORE_ROUNDING;
                deductionPoints[dim] = Math.max(0, DIMENSION_MAX_SCORE - rawScores[dim]);
            }
        } else {
            for (const dim of ALL_QUALITY_DIMENSIONS) {
                const weightedScore = rawScores[dim] / divisor;
                const dimCeiling = computeDimensionCeiling(
                    dim,
                    null,
                    projectScale,
                    scoringConfig.quality,
                );
                rawScores[dim] = Math.min(
                    dimCeiling,
                    Math.round(weightedScore * SCORE_ROUNDING) / SCORE_ROUNDING,
                );
                deductionPoints[dim] = Math.max(0, DIMENSION_MAX_SCORE - rawScores[dim]);
            }
        }

        applyStrictSecurityAggregation(rawScores, deductionPoints, {
            projectScale,
            totalSecurityDeduction: totalLinearDeductions.codeSecurity,
            worstFileSecurityScore,
            qualityConfig: scoringConfig.quality,
        });

        allRationales.sort((itemA, itemB) => itemA.delta - itemB.delta);

        const { evaluatedBy, notEvaluated, evaluatedDimensions } =
            calculateEvaluatedDimensions(config);
        const deductionsByDimension = groupDeductionsByDimension(
            allRationales,
            deductionPoints,
            deductionPoints,
        );
        const effectiveWeights =
            config?.archetype && !this.hasExplicitCustomWeights
                ? this.tuner.tuneWeights(config.archetype, this.weights)
                : this.weights;

        const { compositeScore, coverage } = computeCompositeScore(
            rawScores,
            evaluatedDimensions,
            effectiveWeights,
            scoringConfig.compositeIndexFloor,
            THEORETICAL_SCORE_CEILING,
        );
        const grade = resolveQualityGrade(compositeScore);
        // Project scope: totalWeight is the repository's non-blank line total. Passing it
        // through the file-scoped helper capped it at 300 lines, so baseConfidence was always
        // 1.0 and the published confidence collapsed to exactly coverage.
        const confidence = calculateConfidenceFromVolume(
            totalWeight,
            coverage,
            CONFIDENCE_SCOPE_PROJECT,
        );
        const polyglotGeneralization = this.computePolyglotMetrics(fileQualityScores);
        const technicalDebt = evaluateTechnicalDebtAssessment(allIssues ?? [], totalWeight);

        const fileScores = Object.values(fileQualityScores).map((f) => f.compositeScore);
        const moments = computeStatisticalMoments(fileScores);
        const penaltyFactor = computePopoviciuDispersionPenalty(moments.standardDeviation);
        const dispersionMetrics = {
            mean: Math.round(moments.mean * SCORE_ROUNDING) / SCORE_ROUNDING,
            variance: Math.round(moments.variance * SCORE_ROUNDING) / SCORE_ROUNDING,
            standardDeviation:
                Math.round(moments.standardDeviation * SCORE_ROUNDING) / SCORE_ROUNDING,
            penaltyFactor: Math.round(penaltyFactor * SCORE_ROUNDING) / SCORE_ROUNDING,
        };
        const dispersionAdjustedComposite = Math.min(
            THEORETICAL_SCORE_CEILING,
            Math.round(compositeScore * penaltyFactor * SCORE_ROUNDING) / SCORE_ROUNDING,
        );
        const uncertainty = allIssues
            ? propagateQualityUncertainty({
                  issues: allIssues,
                  indices: rawScores,
                  weights: effectiveWeights,
                  compositeScore,
                  scaleFactor: projectScale,
                  halfpoint: scoringConfig.quality.saturationHalfpoint,
                  evaluatedDimensions,
                  linearDeductions: totalLinearDeductions,
              })
            : undefined;

        return {
            indices: rawScores,
            compositeScore,
            grade,
            confidence,
            weights: { ...effectiveWeights },
            technicalDebt,
            dispersionMetrics,
            worstFileSecurityScore,
            dispersionAdjustedComposite,
            ...(uncertainty ? { uncertainty } : {}),
            formulas: {
                indexMapping: buildIndexMappingDescription(
                    scoringConfig.quality.saturationHalfpoint,
                ),
                saturationHalfpoint: scoringConfig.quality.saturationHalfpoint,
                compositeIndexFloor: scoringConfig.compositeIndexFloor,
                dimensionScaleMode: { ...DIMENSION_SCALE_MODE },
                composite:
                    'exp(sum(weights[d] * ln(max(compositeIndexFloor, indices[d])) for d in evaluated) / sum(weights[d] for d in evaluated))',
                coverage: 'sum(weights[d] for d in evaluated) / sum(weights[d] for all dimensions)',
                confidence: 'clamp(baseConfidenceFromLines * coverage, floor, 1)',
                dispersion:
                    'Popoviciu inequality: D = clamp(1.0 - gamma * (sigma / sigma_max), 0, 1), sigma_max = 50.0',
                gradeCutoffs: [
                    { grade: 'A+', min: GRADE_A_PLUS_MIN },
                    { grade: 'A', min: GRADE_A_MIN },
                    { grade: 'B', min: GRADE_B_MIN },
                    { grade: 'C', min: GRADE_C_MIN },
                    { grade: 'D', min: GRADE_D_MIN },
                ],
                dimensionWeights: { ...this.weights },
                familyDimensions: { ...FAMILY_DIMENSIONS },
            },
            notEvaluated,
            coverage,
            deductionsByDimension,
            evaluatedBy,
            polyglotGeneralization,
            rationales: allRationales.slice(0, MAX_REPORTED_RATIONALES),
            evaluatedAt: Date.now(),
            skippedFileWarning,
        };
    }

    private computePolyglotMetrics(
        fileQualityScores: Record<string, QualityScoreBreakdown>,
    ): PolyglotGeneralizationMetrics | undefined {
        const langTotals: Record<string, { sum: number; count: number }> = {};
        for (const [filePath, scoreBreakdown] of Object.entries(fileQualityScores)) {
            const ext = extractFileExtension(filePath);
            const lang = resolveFileLanguage(ext);
            if (!lang) continue;
            if (!langTotals[lang]) langTotals[lang] = { sum: 0, count: 0 };
            langTotals[lang].sum += scoreBreakdown.compositeScore;
            langTotals[lang].count += 1;
        }

        const langScores: Record<string, number> = {};
        for (const [lang, { sum, count }] of Object.entries(langTotals)) {
            langScores[lang] = Math.round((sum / count) * SCORE_ROUNDING) / SCORE_ROUNDING;
        }

        const activeLangKeys = Object.keys(langScores);
        if (activeLangKeys.length === 0) return undefined;

        const index = calculatePolyglotGeneralizationIndex(langScores);
        const moments = computeStatisticalMoments(Object.values(langScores));
        const meanScore = Math.round(moments.mean * SCORE_ROUNDING) / SCORE_ROUNDING;
        const standardDeviation =
            Math.round(moments.standardDeviation * SCORE_ROUNDING) / SCORE_ROUNDING;
        const dispersionPenalty =
            Math.round(
                Math.max(0, 1.0 - standardDeviation / MAX_DISPERSION_SCORE) * SCORE_ROUNDING,
            ) / SCORE_ROUNDING;

        return {
            index,
            meanScore,
            dispersionPenalty,
            standardDeviation,
            languageCount: activeLangKeys.length,
        };
    }
}

function extractFileExtension(filePath: string): string {
    const dotIndex = filePath.lastIndexOf('.');
    return dotIndex !== -1 ? filePath.slice(dotIndex).toLowerCase() : '';
}
