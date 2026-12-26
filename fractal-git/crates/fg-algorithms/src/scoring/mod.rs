//! Module: fg-algorithms — Pure-Rust Objective Quality & Quantitative Risk Scoring
//! File Path: crates/fg-algorithms/src/scoring/mod.rs
//! Architecture Role: Facade bundling the 10-dimension dual-track scorer, SQALE + ADR-Q + CAI 2.0
//!   quantitative risk engine, Popoviciu polyglot balance model, and anti-gaming circuit breaker.
//! Dependencies & Triggers: Upstream of Taxis background audit runner and parity gates.
//! Responsibilities: Export cohesive pure mathematical quality evaluation operators.
//! Exit Semantics & Design Rationale: Zero I/O, zero panics, zero hot-loop heap allocations.

pub mod anti_gaming;
pub mod polyglot;
pub mod quant_risk;
pub mod ten_dimensions;
pub mod uncertainty;

#[inline]
pub(crate) fn round_two(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub use anti_gaming::{
    compute_text_redundancy_ratio, compute_text_shannon_entropy, evaluate_anti_gaming_conjunction,
    AntiGamingInputs, AntiGamingVerdict, LOW_ENTROPY_MIN_LINES, LOW_ENTROPY_SHANNON_THRESHOLD,
    MAX_TRAMPOLINE_FUNCTIONS_PER_FILE, MAX_TRAMPOLINE_RATIO, MIN_BLOCKED_TRAMPOLINE_CHAIN_DEPTH,
    SEMANTIC_CHANGE_RATIO_THRESHOLD, VERDICT_BLOCK_GAMING_DETECTED,
};
pub use polyglot::{
    compute_polyglot_hill_diversity, evaluate_polyglot_balance, LanguageStackMeasurement,
    PolyglotBalanceReport, StackLanguage,
};
pub use quant_risk::{
    build_quant_metrics_dto, compute_tail_risk_envelope, evaluate_adrq_risk,
    evaluate_cai_autonomy_rate, evaluate_elastic_debt_budget, evaluate_quality_drift,
    evaluate_technical_debt, resolve_issue_remediation_minutes, AdrqInputs, AdrqRiskReport,
    CaiInputs, DebtTierCounts, DriftReport, ElasticDebtBudgetConfig, ElasticDebtEvaluation,
    ElasticDebtVerdict, PageHinkleyConfig, SqaleGrade, TailRiskEnvelope, TechnicalDebtReport,
    DEFAULT_DEV_MINUTES_PER_ELOC,
};
pub use ten_dimensions::{
    apply_scale_damped_scores, apply_trampoline_ceiling_compression,
    calculate_confidence_from_volume, compute_composite_score, compute_composite_score_masked,
    compute_dimension_ceiling, compute_epistemic_ceiling, compute_popoviciu_dispersion_penalty,
    compute_security_ceiling, evaluate_file_quality, evaluate_project_quality,
    evaluate_project_quality_with_mode, family_dimension_of, normalize_simplex_weights,
    resolve_quality_grade, sanitize_scale_factor, tune_archetype_weights, DimensionScaleMode,
    EpistemicCeilingConfig, EvaluatedQualityScore, FileMetricSummary, FindingSeverity,
    ProjectAggregationMode, ProjectArchetype, QualityCurveConfig, QualityDimension,
    QualityWeightVector, ScoringFinding, SecurityCeilingConfig, ALL_DIMENSIONS_MASK,
    CONFIDENCE_FLOOR, CONFIDENCE_LINE_CAP, CONFIDENCE_LINE_SCALE, DEFAULT_DISPERSION_PENALTY_RATIO,
    DEFAULT_SCALE_REFERENCE_LINES, DIMENSION_MAX_SCORE, MAX_EXPORTED_SYMBOLS, MAX_NESTING_DEPTH,
    MIN_EPISTEMIC_GAP, POPOVICIU_MAX_SIGMA, PROJECT_SCALE_FACTOR, SCORE_ROUNDING,
    THEORETICAL_SCORE_CEILING,
};
pub use uncertainty::{
    propagate_quality_uncertainty, rule_beta_variance, DimensionUncertainty,
    QualityUncertaintyBreakdown, RuleCalibrationStats,
};
