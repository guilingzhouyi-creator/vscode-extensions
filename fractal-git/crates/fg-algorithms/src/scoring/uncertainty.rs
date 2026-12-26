//! Module: fg-algorithms — 10D Bayesian Uncertainty Propagation Engine
//! File Path: crates/fg-algorithms/src/scoring/uncertainty.rs
//! Architecture Role: Propagates empirical Beta(tp + 0.5, fp + 0.5) rule-confidence variances
//!   through linear finding deductions, hyperbolic density decay, and weighted geometric mean
//!   aggregation via the first-order delta method without Monte Carlo sampling.
//! Dependencies & Triggers: Uses `fg_core::Z_SCORE_95` and `ten_dimensions::deductions`.
//! Responsibilities: Quantify calibrated 95% credible intervals across all 10 quality axes and
//!   the composite index using fixed `[f64; 10]` stack buffers.
//! Exit Semantics & Design Rationale: Zero heap allocations during propagation (`FGT-PRF-001`),
//!   finite clamped bounds in `[0.0, 100.0]`, bit-aligned with TS `quality-uncertainty.ts`.

use fg_core::Z_SCORE_95;

use crate::scoring::round_two;
use crate::scoring::ten_dimensions::ceilings::{QualityCurveConfig, DIMENSION_MAX_SCORE};
use crate::scoring::ten_dimensions::curves::{sanitize_scale_factor, ALL_DIMENSIONS_MASK};
use crate::scoring::ten_dimensions::deductions::accumulate_finding_deductions;
use crate::scoring::ten_dimensions::taxonomy::{
    DimensionScaleMode, QualityDimension, QualityWeightVector, ScoringFinding,
};

const JEFFREYS_PRIOR: f64 = 0.5;
const UNCALIBRATED_VARIANCE: f64 = 0.125;
const SCALE_FOUR_ROUND: f64 = 10_000.0;
const MIN_COMPOSITE_DENOM: f64 = 1e-9;

/// Empirical true-positive / false-positive rule calibration sample counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleCalibrationStats {
    /// Confirmed true-positive trigger count observed for this rule.
    pub true_positives: f64,
    /// Confirmed false-positive trigger count observed for this rule.
    pub false_positives: f64,
}

/// Posterior point estimate and 95% delta-method credible bounds for one quality index.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DimensionUncertainty {
    /// Rounded evaluated score in `[0.0, 100.0]`.
    pub score: f64,
    /// Propagated standard error rounded to 4 decimal places.
    pub std_error: f64,
    /// Clamped lower 95% delta-method bound in `[0.0, 100.0]`.
    pub lower_95: f64,
    /// Clamped upper 95% delta-method bound in `[0.0, 100.0]`.
    pub upper_95: f64,
}

/// Full 10-dimension plus composite Bayesian uncertainty breakdown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityUncertaintyBreakdown {
    /// Per-dimension credible intervals indexed by `QualityDimension as usize`.
    pub dimensions: [DimensionUncertainty; 10],
    /// Composite score credible interval aggregated over active evaluated dimensions.
    pub composite: DimensionUncertainty,
}

/// Computes empirical Beta posterior variance $\frac{\alpha\beta}{(\alpha+\beta)^2(\alpha+\beta+1)}$
/// under a `Beta(0.5, 0.5)` Jeffreys prior (`0.125` when uncalibrated).
#[must_use]
pub fn rule_beta_variance(stats: Option<RuleCalibrationStats>) -> f64 {
    let Some(entry) = stats else {
        return UNCALIBRATED_VARIANCE;
    };
    let tp = if entry.true_positives.is_finite() && entry.true_positives > 0.0 {
        entry.true_positives
    } else {
        0.0
    };
    let fp = if entry.false_positives.is_finite() && entry.false_positives > 0.0 {
        entry.false_positives
    } else {
        0.0
    };
    let alpha = tp + JEFFREYS_PRIOR;
    let beta = fp + JEFFREYS_PRIOR;
    let total = alpha + beta;
    if !total.is_finite() || total <= 0.0 {
        return UNCALIBRATED_VARIANCE;
    }
    (alpha * beta) / (total * total * (total + 1.0))
}

fn round_four(val: f64) -> f64 {
    (val * SCALE_FOUR_ROUND).round() / SCALE_FOUR_ROUND
}

fn clamp_score(val: f64) -> f64 {
    if !val.is_finite() {
        0.0
    } else {
        val.clamp(0.0, DIMENSION_MAX_SCORE)
    }
}

fn resolve_dimension_derivative(
    dim: QualityDimension,
    linear_points: f64,
    eff_scale: f64,
    halfpoint: f64,
    score: f64,
) -> f64 {
    if dim.scale_mode() == DimensionScaleMode::Absolute {
        return if score <= 0.0 { 0.0 } else { 1.0 / eff_scale };
    }
    let density = linear_points.max(0.0) / eff_scale;
    let denom = halfpoint + density;
    (DIMENSION_MAX_SCORE * halfpoint) / (denom * denom) / eff_scale
}

fn compute_composite_uncertainty(
    weights: &QualityWeightVector,
    evaluated_mask: u16,
    dim_entries: &[DimensionUncertainty; 10],
    dim_variances: &[f64; 10],
    composite_score: f64,
) -> DimensionUncertainty {
    let mask = if evaluated_mask == 0 {
        ALL_DIMENSIONS_MASK
    } else {
        evaluated_mask
    };
    let mut active_weight_sum = 0.0_f64;
    for (idx, &weight) in weights.values.iter().enumerate() {
        if (mask & (1 << idx)) != 0 && weight > 0.0 {
            active_weight_sum += weight;
        }
    }

    let clamped_comp = clamp_score(composite_score);
    let mut composite_var = 0.0_f64;
    if active_weight_sum > MIN_COMPOSITE_DENOM && clamped_comp > 0.0 {
        for idx in 0..10 {
            if (mask & (1 << idx)) == 0 || weights.values[idx] <= 0.0 {
                continue;
            }
            let norm_w = weights.values[idx] / active_weight_sum;
            let dim_score = dim_entries[idx].score.max(1.0);
            let sensitivity = (clamped_comp * norm_w) / dim_score;
            composite_var += sensitivity * sensitivity * dim_variances[idx];
        }
    }

    let std_err = composite_var.max(0.0).sqrt();
    DimensionUncertainty {
        score: round_two(clamped_comp),
        std_error: round_four(std_err),
        lower_95: round_two(clamp_score(clamped_comp - Z_SCORE_95 * std_err)),
        upper_95: round_two(clamp_score(clamped_comp + Z_SCORE_95 * std_err)),
    }
}

/// Propagates Beta rule variances through linear deductions, hyperbolic density decay, and
/// masked weighted geometric mean aggregation via the delta method using stack-only buffers.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn propagate_quality_uncertainty<F>(
    findings: &[ScoringFinding<'_>],
    indices: &[f64; 10],
    linear_points: &[f64; 10],
    weights: &QualityWeightVector,
    composite_score: f64,
    scale_factor: f64,
    evaluated_mask: u16,
    curve: &QualityCurveConfig,
    lookup_calibration: F,
) -> QualityUncertaintyBreakdown
where
    F: Fn(&str) -> Option<RuleCalibrationStats>,
{
    let mut penalty_variance = [0.0_f64; 10];
    let mut finding_pts = [0.0_f64; 10];
    for finding in findings {
        finding_pts.fill(0.0);
        let rule_var = rule_beta_variance(lookup_calibration(finding.rule_id));
        accumulate_finding_deductions(finding, &mut finding_pts);
        for dim_idx in 0..10 {
            let pts = finding_pts[dim_idx];
            if pts > 0.0 {
                penalty_variance[dim_idx] += pts * pts * rule_var;
            }
        }
    }

    let eff_scale = sanitize_scale_factor(scale_factor, curve);
    let halfpoint = if curve.saturation_halfpoint.is_finite() && curve.saturation_halfpoint > 0.0 {
        curve.saturation_halfpoint
    } else {
        30.0
    };
    let dims = QualityDimension::all();
    let mut dim_entries = [DimensionUncertainty::default(); 10];
    let mut dim_variances = [0.0_f64; 10];

    for idx in 0..10 {
        let score = clamp_score(indices[idx]);
        let dim_scale = if dims[idx].scale_mode() == DimensionScaleMode::Absolute {
            1.0
        } else {
            eff_scale
        };
        let slope = resolve_dimension_derivative(
            dims[idx],
            linear_points[idx],
            dim_scale,
            halfpoint,
            score,
        );
        let var = slope * slope * penalty_variance[idx];
        let std_err = var.max(0.0).sqrt();
        dim_variances[idx] = var;
        dim_entries[idx] = DimensionUncertainty {
            score: round_two(score),
            std_error: round_four(std_err),
            lower_95: round_two(clamp_score(score - Z_SCORE_95 * std_err)),
            upper_95: round_two(clamp_score(score + Z_SCORE_95 * std_err)),
        };
    }

    let composite = compute_composite_uncertainty(
        weights,
        evaluated_mask,
        &dim_entries,
        &dim_variances,
        composite_score,
    );

    QualityUncertaintyBreakdown {
        dimensions: dim_entries,
        composite,
    }
}

#[cfg(test)]
#[path = "uncertainty_tests.rs"]
mod tests;
