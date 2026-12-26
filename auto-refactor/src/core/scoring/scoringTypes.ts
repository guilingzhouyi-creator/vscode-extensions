/**
 * Module: Core Engine — Quality Scoring Contracts and Default Weights
 * File Path: src/core/scoring/scoringTypes.ts
 * Architecture Role: Single source of truth for the quality model — dimension and grade
 *   unions, dimension ordering, weight and rationale contracts, and the score breakdown.
 * Dependencies & Triggers: Imports nothing; imported by `qualityScorer`, `core/analyzer`,
 *   `core/trajectory`, `core/memory`, and `core/types` (which re-exports it) plus `api.ts`,
 *   so every quality-scoring call and type-only reference resolves through this module.
 * Responsibilities: Define `QualityDimension`, `ALL_QUALITY_DIMENSIONS`, `QualityWeights`,
 *   `DEFAULT_QUALITY_WEIGHTS` (security 1.5 highest, tech-debt 1.3), the
 *   `QualityScoreRationale` audit record, `QualityGrade`, and `QualityScoreBreakdown`
 *   fields: indices, composite score, grade, confidence, weights, rationales, timestamp.
 * Exit Semantics & Design Rationale: Type and constant declarations only — no imports, I/O,
 *   branching, or throw paths; the score range is pinned at 0.0-100.0 and confidence at
 *   0.0-1.0, and every deduction must carry a rationale, so no black-box score can be
 *   represented.
 */

/**
 * One independently scored quality axis. Every axis contributes a 0.0-100.0 index to
 * `QualityScoreBreakdown.indices`; iterate `ALL_QUALITY_DIMENSIONS` for canonical ordering
 * instead of relying on the declaration order of the union members.
 */
export type QualityDimension =
    | 'architectureConsistency'
    | 'semanticPurity'
    | 'codeSecurity'
    | 'performanceEfficiency'
    | 'standardization'
    | 'modernity'
    | 'maintainability'
    | 'commentQuality'
    | 'duplication'
    | 'techDebtRisk';

/**
 * Quality review profile targeting specific system layers or composite audits.
 */
export type QualityReviewProfile = 'frontend' | 'backend' | 'composite';

/**
 * Canonical ordered enumeration of all quality dimensions, used whenever every axis must be
 * visited (for example index initialization in `qualityScorer` and `anomalyDetector`); it
 * must stay in exact sync with the `QualityDimension` union.
 */

/**
 * Canonical ordered enumeration of all quality dimensions, used whenever every axis must be
 * visited (for example index initialization in `qualityScorer` and `anomalyDetector`); it must
 * stay in exact sync with the `QualityDimension` union, and `DIMENSION_ANALYZERS` below must
 * cover every member.
 */
export const ALL_QUALITY_DIMENSIONS: readonly QualityDimension[] = [
    'architectureConsistency',
    'semanticPurity',
    'codeSecurity',
    'performanceEfficiency',
    'standardization',
    'modernity',
    'maintainability',
    'commentQuality',
    'duplication',
    'techDebtRisk',
] as const;

const ANALYZER_ARCHITECTURE = 'architecture';
const ANALYZER_DEPENDENCY_GRAPH = 'dependency-graph';
const ANALYZER_DEPENDENCY_LAYOUT = 'dependency-layout';
const ANALYZER_DATA_ARCHITECTURE = 'data-architecture';
const ANALYZER_STDLIB = 'stdlib';
const ANALYZER_NAMING = 'naming';
const ANALYZER_GDSCRIPT_GAME = 'gdscript-game';
const ANALYZER_VSCODE_EXTENSION = 'vscode-extension';
const ANALYZER_GATE_ARCHITECTURE = 'gate-architecture';
const ANALYZER_GOVERNANCE = 'governance';
const ANALYZER_HYGIENE = 'hygiene';
const ANALYZER_SECURITY = 'security';
const ANALYZER_SECRETS = 'secrets';
const ANALYZER_PRODUCTION_HYGIENE = 'production-hygiene';
const ANALYZER_CLIENT_EXPOSURE = 'client-exposure';
const ANALYZER_PERFORMANCE = 'performance';
const ANALYZER_COMPLEXITY = 'complexity';
const ANALYZER_FRONTEND = 'frontend';
const ANALYZER_LARGE_FILE = 'large-file';
const ANALYZER_DOCS = 'docs';
const ANALYZER_SHELL_LINT = 'shell-lint';
const ANALYZER_SHELL_SAFETY = 'shell-safety';
const ANALYZER_SIMPLIFY = 'simplify';
const ANALYZER_TS_MODERN = 'ts-modern';
const ANALYZER_PYTHON_MODERN = 'python-modern';
const ANALYZER_RUST_MODERN = 'rust-modern';
const ANALYZER_GDSCRIPT_MODERN = 'gdscript-modern';
const ANALYZER_TEST_MODERNITY = 'test-modernity';
const ANALYZER_GO_MODERN = 'go-modern';
const ANALYZER_COMMENTS = 'comments';
const ANALYZER_CONSTANTS = 'constants';
const ANALYZER_TOKEN_DENSITY = 'token-density';
const ANALYZER_CONCURRENCY = 'concurrency';

const SCALE_MODE_DENSITY = 'density';
const SCALE_MODE_ABSOLUTE = 'absolute';

/**
 * Analyzers whose evidence feeds each quality dimension. A dimension is *not evaluated* when none
 * of its analyzers is enabled in the scan configuration, so the model never scores an axis that
 * was not actually measured (see `QualityScoreBreakdown.notEvaluated` / `coverage`).
 *
 * These lists mirror the deduction table in `scoring/dimension-deductions.ts`, which is the single
 * source of truth: every analyzer that can deduct a dimension must appear here, and
 * `validate-scoring-coverage` fails the build when the two drift apart. `techDebtRisk` is the one
 * documented exception — the severity fallback in that module lets *every* analyzer feed it, so
 * its list names the analyzer that owns debt routing, not the whole set.
 */
export const DIMENSION_ANALYZERS: Record<QualityDimension, readonly string[]> = {
    architectureConsistency: [
        ANALYZER_ARCHITECTURE,
        ANALYZER_DEPENDENCY_GRAPH,
        ANALYZER_DEPENDENCY_LAYOUT,
        ANALYZER_DATA_ARCHITECTURE,
        ANALYZER_STDLIB,
        ANALYZER_NAMING,
        ANALYZER_GDSCRIPT_GAME,
        ANALYZER_VSCODE_EXTENSION,
        ANALYZER_GATE_ARCHITECTURE,
        ANALYZER_TOKEN_DENSITY,
    ],
    semanticPurity: [
        ANALYZER_GOVERNANCE,
        ANALYZER_HYGIENE,
        ANALYZER_DEPENDENCY_GRAPH,
        ANALYZER_STDLIB,
    ],
    codeSecurity: [
        ANALYZER_ARCHITECTURE,
        ANALYZER_SECURITY,
        ANALYZER_SECRETS,
        ANALYZER_PRODUCTION_HYGIENE,
        ANALYZER_CLIENT_EXPOSURE,
        ANALYZER_SHELL_SAFETY,
    ],
    performanceEfficiency: [
        ANALYZER_PERFORMANCE,
        ANALYZER_DATA_ARCHITECTURE,
        ANALYZER_COMPLEXITY,
        ANALYZER_GDSCRIPT_GAME,
        ANALYZER_VSCODE_EXTENSION,
        ANALYZER_FRONTEND,
        ANALYZER_TOKEN_DENSITY,
        ANALYZER_CONCURRENCY,
    ],
    standardization: [
        ANALYZER_HYGIENE,
        ANALYZER_LARGE_FILE,
        ANALYZER_DEPENDENCY_LAYOUT,
        ANALYZER_STDLIB,
        ANALYZER_NAMING,
        ANALYZER_DOCS,
        ANALYZER_GATE_ARCHITECTURE,
        ANALYZER_SHELL_LINT,
        ANALYZER_SHELL_SAFETY,
        ANALYZER_SIMPLIFY,
        ANALYZER_FRONTEND,
    ],
    modernity: [
        ANALYZER_GOVERNANCE,
        ANALYZER_TS_MODERN,
        ANALYZER_PYTHON_MODERN,
        ANALYZER_RUST_MODERN,
        ANALYZER_GDSCRIPT_MODERN,
        ANALYZER_GDSCRIPT_GAME,
        ANALYZER_TEST_MODERNITY,
        ANALYZER_GO_MODERN,
    ],
    maintainability: [
        ANALYZER_COMPLEXITY,
        ANALYZER_LARGE_FILE,
        ANALYZER_TEST_MODERNITY,
        ANALYZER_STDLIB,
        ANALYZER_GDSCRIPT_GAME,
        ANALYZER_GATE_ARCHITECTURE,
        ANALYZER_SHELL_LINT,
        ANALYZER_SHELL_SAFETY,
        ANALYZER_SIMPLIFY,
        ANALYZER_FRONTEND,
        ANALYZER_PRODUCTION_HYGIENE,
        ANALYZER_VSCODE_EXTENSION,
        ANALYZER_TOKEN_DENSITY,
    ],
    commentQuality: [ANALYZER_COMMENTS, ANALYZER_VSCODE_EXTENSION, ANALYZER_SIMPLIFY],
    duplication: [ANALYZER_CONSTANTS, ANALYZER_HYGIENE],
    techDebtRisk: [ANALYZER_GOVERNANCE],
};

/**
 * Per-dimension scaling mode used by the index curve.
 *
 * `absolute` scores by raw defect count and ignores file size; `density` divides the count
 * by the file's line scale factor. Security is absolute because one hard-coded credential
 * is one defect whether the file is 20 or 500 lines, so size-scaling would understate it.
 * Declaring this here keeps the curve reading configuration rather than a hardcoded rule id.
 */
export const DIMENSION_SCALE_MODE: Record<QualityDimension, 'absolute' | 'density'> = {
    architectureConsistency: SCALE_MODE_DENSITY,
    semanticPurity: SCALE_MODE_DENSITY,
    codeSecurity: SCALE_MODE_ABSOLUTE,
    performanceEfficiency: SCALE_MODE_DENSITY,
    standardization: SCALE_MODE_DENSITY,
    modernity: SCALE_MODE_DENSITY,
    maintainability: SCALE_MODE_DENSITY,
    commentQuality: SCALE_MODE_DENSITY,
    duplication: SCALE_MODE_DENSITY,
    techDebtRisk: SCALE_MODE_DENSITY,
};

/** Dimension weights for the composite Quality Index (default balanced) */
export type QualityWeights = Record<QualityDimension, number>;

/**
 * Balanced per-dimension weights used when the caller supplies no custom weights.
 *
 * Normalized to sum to 1.0, matching `DEFAULT_PILLAR_WEIGHTS` and the static-quality model
 * so weights are directly comparable across scoring surfaces. Only the ratios carry meaning:
 * security weighs heaviest, tech-debt risk follows, and each value can be overridden by the
 * partial `customWeights` passed to the `QualityScorer` constructor.
 */
export const DEFAULT_QUALITY_WEIGHTS: QualityWeights = {
    architectureConsistency: 0.111,
    semanticPurity: 0.093,
    codeSecurity: 0.139,
    performanceEfficiency: 0.102,
    standardization: 0.083,
    modernity: 0.074,
    maintainability: 0.111,
    commentQuality: 0.074,
    duplication: 0.093,
    techDebtRisk: 0.12,
};

/** Traceable deduction or bonus explanation */
export interface QualityScoreRationale {
    dimension: QualityDimension;
    delta: number; // e.g. -15 or +5
    reason: string;
    rule?: string;
    line?: number;
    domainId?: string;
}

/**
 * Letter grade for a composite score: `A+` at >= 90, `A` at >= 80, `B` at >= 70, `C` at >= 60,
 * `D` at >= 50 and `F` below 50. The cut-offs live in `scorer-formulas` as the single source
 * of truth; this type only names the possible labels, so callers should display the value
 * rather than re-derive the buckets.
 *
 * `N/A` means no dimension carried a weight, so no composite could be formed. That is
 * missing data rather than a failing score, and a consumer should check `coverage` before
 * quoting a letter.
 */
export type QualityGrade = 'A+' | 'A' | 'B' | 'C' | 'D' | 'F' | 'N/A';

/** Complete breakdown of a quality assessment */
export interface QualityScoreBreakdown {
    /** 10 individual independent indices (0.0 to 100.0) */
    indices: Record<QualityDimension, number>;
    /** Weighted composite quality score (0.0 to 100.0) */
    compositeScore: number;
    /** Letter grade based on composite score */
    grade: QualityGrade;
    /** Statistical confidence (0.0 to 1.0) based on code volume and analyzer coverage */
    confidence: number;
    /** Normalized weights applied during evaluation */
    weights: QualityWeights;
    /** Complete transparent audit trail explaining all deductions */
    rationales: QualityScoreRationale[];
    /** Evaluation timestamp (epoch ms) */
    evaluatedAt: number;
    /**
     * Present when the project aggregate excluded files that had metrics but no per-file
     * score. Such files still count towards `filesScanned`, so their absence would bias the
     * composite downward with no visible cause; this makes the gap auditable.
     */
    skippedFileWarning?: string;
    /**
     * Dimensions whose analyzers did not run; excluded from the weighted composite.
     */
    notEvaluated?: QualityDimension[];
    /** Share of the total weight that was actually measured (0.0-1.0). */
    coverage?: number;
    /**
     * Enabled analyzers that witness each dimension, so "security disabled but secrets enabled"
     * reconciles instead of reading as a contradiction; empty means the dimension was not measured.
     */
    evaluatedBy?: Partial<Record<QualityDimension, string[]>>;
    /**
     * Optional polyglot multi-language generalization and modernization balance metrics.
     */
    polyglotGeneralization?: PolyglotGeneralizationMetrics;
    /**
     * Optional SQALE technical debt assessment in remediation minutes and technical debt ratio
     * (TDR).
     */
    technicalDebt?: import('./technical-debt-ratio').TechnicalDebtAssessment;
    /**
     * Optional spatial Popoviciu dispersion metrics and penalty across evaluated files.
     */
    dispersionMetrics?: {
        mean: number;
        variance: number;
        standardDeviation: number;
        penaltyFactor: number;
    };
    /** Minimum `codeSecurity` across evaluated files in project scope (anti-dilution witness). */
    worstFileSecurityScore?: number;
    /** Composite score adjusted by the Popoviciu spatial dispersion factor. */
    dispersionAdjustedComposite?: number;
    /** Conjugate Beta delta-method Bayesian 95% credible intervals across 10D and composite. */
    uncertainty?: import('./quality-uncertainty').QualityUncertaintyBreakdown;
    /**
     * Optional quantitative financial capital debt and volatility-adjusted risk metrics.
     */
    quant?: import('./quantitative-risk-model').QuantitativeRiskAssessment;
    /** Average effective code density ratio across evaluated files. */
    effectiveCodeDensity?: number;
    /** 5D Riemannian manifold and tensor density summary. */
    densityTensorSummary?: {
        compositeDensity: number;
        averageTspr: number;
        averagePor: number;
        averageColumnDensity: number;
        averageSpatialDensity?: number;
        averageMahalanobisDistance?: number;
        averageFisherSimplexDistance?: number;
    };
    /**
     * Machine-readable definition of the quantified standard this score was produced under:
     * the composite/coverage/confidence formulas, the per-dimension weights and the grade
     * cut-offs, so a consumer can re-derive the grade instead of trusting the label.
     */
    /**
     * Per-dimension deduction audit: which rules took how many points and why, so an index of 0 can
     * be traced to the exact rules instead of being an unexplained number.
     */
    deductionsByDimension?: Record<
        QualityDimension,
        {
            /** Linear sum of the audit-trail entries, before the index curve compresses them. */
            points: number;
            /**
             * Penalty the index curve actually consumed; `100 - indices[dim]` reconciles to it.
             */
            effectivePoints: number;
            entries: { rule: string; points: number; reason: string }[];
        }
    >;
    formulas?: {
        /** How a linear point total becomes a 0-100 index, per scaling mode. */
        indexMapping: string;
        /** Half-point `H` of the density curve: at density H the index is exactly 50. */
        saturationHalfpoint: number;
        /**
         * Index floor applied before the composite's geometric mean. Publishing it lets a
         * consumer re-derive the score; the index floor is what keeps a collapsed axis from
         * driving the whole aggregate to zero.
         */
        compositeIndexFloor?: number;
        /** Which dimensions score by absolute count versus defect density. */
        dimensionScaleMode: Record<QualityDimension, 'absolute' | 'density'>;
        composite: string;
        coverage: string;
        confidence: string;
        dispersion?: string;
        gradeCutoffs: { grade: string; min: number }[];
        dimensionWeights: Record<string, number>;
        familyDimensions: Record<string, string>;
    };
}

/**
 * Metrics tracking polyglot multi-language generalization balance.
 */
export interface PolyglotGeneralizationMetrics {
    /** Balanced polyglot index in [0, 100]. */
    index: number;
    /** Weighted mean modernization score across measured languages. */
    meanScore: number;
    /** Dispersion penalty factor in [0, 1]. */
    dispersionPenalty: number;
    /** Standard deviation of language modernization scores. */
    standardDeviation: number;
    /** Evaluated language count. */
    languageCount: number;
}
