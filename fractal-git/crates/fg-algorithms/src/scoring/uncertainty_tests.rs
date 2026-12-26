//! Unit tests for 10D Bayesian uncertainty propagation.

use super::*;
use crate::scoring::ten_dimensions::evaluate_file_quality;
use crate::scoring::ten_dimensions::taxonomy::{FindingSeverity, ProjectArchetype};

#[test]
fn delta_method_bounds_expand_with_uncalibrated_findings_and_shrink_with_calibration() {
    let curve = QualityCurveConfig::default();
    let weights = QualityWeightVector::default();
    let findings = [
        ScoringFinding {
            rule_id: "CPX-NEST-001",
            analyzer: "complexity",
            severity: FindingSeverity::Warning,
            message: "deep nesting",
            line: 12,
        },
        ScoringFinding {
            rule_id: "SEC-VUL-004",
            analyzer: "security",
            severity: FindingSeverity::Warning,
            message: "unsafe sanitize",
            line: 40,
        },
    ];
    let eval = evaluate_file_quality(&findings, None, ProjectArchetype::DefaultBalanced, &curve);
    let uncal = propagate_quality_uncertainty(
        &findings,
        &eval.indices,
        &eval.linear_points,
        &weights,
        eval.composite_score,
        1.0,
        ALL_DIMENSIONS_MASK,
        &curve,
        |_| None,
    );
    let calibrated = propagate_quality_uncertainty(
        &findings,
        &eval.indices,
        &eval.linear_points,
        &weights,
        eval.composite_score,
        1.0,
        ALL_DIMENSIONS_MASK,
        &curve,
        |_| {
            Some(RuleCalibrationStats {
                true_positives: 180.0,
                false_positives: 2.0,
            })
        },
    );
    assert!(uncal.composite.std_error > calibrated.composite.std_error);
    assert!(uncal.composite.lower_95 < uncal.composite.score);
    assert!(uncal.composite.upper_95 > uncal.composite.score);
    assert!(calibrated.composite.upper_95 <= 100.0);
}
