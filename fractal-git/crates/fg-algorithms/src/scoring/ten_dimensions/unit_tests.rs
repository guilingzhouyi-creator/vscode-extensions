//! Module: fg-algorithms — 10-Dimension Quality Scorer Unit Tests
//! File Path: crates/fg-algorithms/src/scoring/ten_dimensions/unit_tests.rs
//! Architecture Role: Unit tests asserting epistemic ceiling reserves, absolute security penalty
//!   curves, and grade transitions.

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn clean_file_scores_below_100_epistemic_ceiling() {
        let complexities = [2.0, 3.0];
        let metric = FileMetricSummary {
            file: "src/clean.ts",
            lines: 120,
            non_blank_lines: 100,
            eloc: 95,
            max_nesting_depth: 2,
            exported_symbols: 4,
            function_complexities: &complexities,
            trampoline_count: 0,
            trampoline_lines: 0,
        };
        let evaluated = evaluate_file_quality(
            &[],
            Some(&metric),
            ProjectArchetype::Library,
            &QualityCurveConfig::default(),
        );
        assert!(evaluated.composite_score > 98.0 && evaluated.composite_score < 100.0);
        assert_eq!(evaluated.grade, "A+");
    }

    #[test]
    fn security_finding_uses_absolute_track_and_drops_grade() {
        let complexities = [4.0];
        let metric = FileMetricSummary {
            file: "src/vuln.ts",
            lines: 100,
            non_blank_lines: 100,
            eloc: 90,
            max_nesting_depth: 2,
            exported_symbols: 2,
            function_complexities: &complexities,
            trampoline_count: 0,
            trampoline_lines: 0,
        };
        let findings = [
            ScoringFinding {
                rule_id: "SEC-VUL-001",
                analyzer: "security",
                severity: FindingSeverity::Error,
                message: "eval call detected",
                line: 10,
            },
            ScoringFinding {
                rule_id: "HC-SECRET",
                analyzer: "secrets",
                severity: FindingSeverity::Error,
                message: "hardcoded secret",
                line: 15,
            },
        ];
        let evaluated = evaluate_file_quality(
            &findings,
            Some(&metric),
            ProjectArchetype::Web,
            &QualityCurveConfig::default(),
        );
        assert!(evaluated.indices[QualityDimension::CodeSecurity as usize] < 20.0);
        assert!(evaluated.composite_score < 85.0);
    }

    #[test]
    fn explicit_trampoline_clone_and_gaming_deductions_match_spec() {
        let findings = [
            ScoringFinding {
                rule_id: "HYG-WRAP-001",
                analyzer: "hygiene",
                severity: FindingSeverity::Warning,
                message: "single-call pass-through wrapper",
                line: 10,
            },
            ScoringFinding {
                rule_id: "HYG-WRAP-002",
                analyzer: "hygiene",
                severity: FindingSeverity::Error,
                message: "multi-hop jump chain",
                line: 20,
            },
            ScoringFinding {
                rule_id: "SIM-WRP-001",
                analyzer: "complexity",
                severity: FindingSeverity::Warning,
                message: "thin wrapper function",
                line: 30,
            },
            ScoringFinding {
                rule_id: "HYG-CLN-001",
                analyzer: "hygiene",
                severity: FindingSeverity::Warning,
                message: "duplicate block clone",
                line: 40,
            },
            ScoringFinding {
                rule_id: "GOV-GAM-001",
                analyzer: "governance",
                severity: FindingSeverity::Error,
                message: "trampoline gaming detected",
                line: 50,
            },
        ];
        let evaluated = evaluate_file_quality(
            &findings,
            None,
            ProjectArchetype::DefaultBalanced,
            &QualityCurveConfig::default(),
        );
        // ArchitectureConsistency: 15 (HYG-WRAP-001) + 30 (HYG-WRAP-002) = 45
        assert!(
            (evaluated.linear_points[QualityDimension::ArchitectureConsistency as usize] - 45.0)
                .abs()
                < 1e-6
        );
        // SemanticPurity: 15 (HYG-WRAP-001) + 35 (GOV-GAM-001) = 50
        assert!(
            (evaluated.linear_points[QualityDimension::SemanticPurity as usize] - 50.0).abs()
                < 1e-6
        );
        // Maintainability: 30 (HYG-WRAP-002) + 12 (SIM-WRP-001) = 42
        assert!(
            (evaluated.linear_points[QualityDimension::Maintainability as usize] - 42.0).abs()
                < 1e-6
        );
        // Duplication: 12 (HYG-CLN-001)
        assert!(
            (evaluated.linear_points[QualityDimension::Duplication as usize] - 12.0).abs() < 1e-6
        );
        // TechDebtRisk: 35 (GOV-GAM-001) + 15 (HYG-WRAP-002 Error) + 15 (GOV-GAM-001 Error) + 3 (SIM-WRP-001 Tier-2) = 68
        assert!(
            (evaluated.linear_points[QualityDimension::TechDebtRisk as usize] - 68.0).abs() < 1e-6
        );

        let tier1_warning = [ScoringFinding {
            rule_id: "HYG-WRAP-002",
            analyzer: "hygiene",
            severity: FindingSeverity::Warning,
            message: "multi-hop jump chain",
            line: 1,
        }];
        let warning_eval = evaluate_file_quality(
            &tier1_warning,
            None,
            ProjectArchetype::DefaultBalanced,
            &QualityCurveConfig::default(),
        );
        assert!(
            (warning_eval.linear_points[QualityDimension::TechDebtRisk as usize] - 5.0).abs()
                < 1e-6
        );
    }

    #[test]
    fn splitting_code_into_forwarding_jump_functions_lowers_10d_score_and_tspr() {
        let cohesive_source = "\
pub fn process_batch(values: &[i32]) -> i32 {
    let mut sum = 0;
    for entry in values {
        if *entry > 0 {
            sum += *entry * 2;
        }
    }
    sum
}
";
        let split_source = "\
pub fn process_batch(values: &[i32]) -> i32 {
    step_one(values)
}
fn step_one(values: &[i32]) -> i32 {
    step_two(values)
}
fn step_two(values: &[i32]) -> i32 {
    let mut sum = 0;
    for entry in values {
        if *entry > 0 {
            sum += *entry * 2;
        }
    }
    sum
}
";
        let cohesive_eloc =
            crate::diff::eloc_5d::evaluate_file_5d_eloc_for_path("src/batch.rs", cohesive_source);
        let split_eloc =
            crate::diff::eloc_5d::evaluate_file_5d_eloc_for_path("src/batch.rs", split_source);
        assert!(
            split_eloc.substance_preservation_ratio < cohesive_eloc.substance_preservation_ratio,
            "splitting into jump wrappers must strictly lower TSPR"
        );
        assert_eq!(split_eloc.trampoline_lines, 2);

        let complexities_cohesive = [3.0];
        let cohesive_metric = FileMetricSummary {
            file: "src/batch.rs",
            lines: cohesive_eloc.physical_lines,
            non_blank_lines: cohesive_eloc.physical_lines - cohesive_eloc.blank_lines,
            eloc: cohesive_eloc.effective_lines_of_code as usize,
            max_nesting_depth: 2,
            exported_symbols: 1,
            function_complexities: &complexities_cohesive,
            trampoline_count: 0,
            trampoline_lines: 0,
        };
        let complexities_split = [1.0, 1.0, 3.0];
        let split_metric = FileMetricSummary {
            file: "src/batch.rs",
            lines: split_eloc.physical_lines,
            non_blank_lines: split_eloc.physical_lines - split_eloc.blank_lines,
            eloc: split_eloc.effective_lines_of_code as usize,
            max_nesting_depth: 2,
            exported_symbols: 1,
            function_complexities: &complexities_split,
            trampoline_count: 2,
            trampoline_lines: 6,
        };

        let cohesive_score = evaluate_file_quality(
            &[],
            Some(&cohesive_metric),
            ProjectArchetype::SystemsRuntime,
            &QualityCurveConfig::default(),
        );
        let split_score = evaluate_file_quality(
            &[],
            Some(&split_metric),
            ProjectArchetype::SystemsRuntime,
            &QualityCurveConfig::default(),
        );
        assert!(
            split_score.composite_score < cohesive_score.composite_score,
            "splitting into jump functions must strictly lower 10D composite score ({} vs {})",
            split_score.composite_score,
            cohesive_score.composite_score
        );
        for dim in [
            QualityDimension::ArchitectureConsistency,
            QualityDimension::SemanticPurity,
            QualityDimension::Maintainability,
        ] {
            assert!(
                split_score.indices[dim as usize] < cohesive_score.indices[dim as usize],
                "dimension {:?} must be compressed",
                dim
            );
        }
    }
}
