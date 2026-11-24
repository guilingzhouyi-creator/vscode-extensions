//! Module: fg-gate::diff_bounds — Two-Tier Decoupled Clamping & Admission Governor
//! File Path: crates/fg-gate/src/diff_bounds/mod.rs
//! Architecture Role: Coordinates single-file micro-envelopes and commit batch macro-bounds.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

pub mod admission;
pub mod batch_envelope;
pub mod micro_envelope;
pub mod tier_envelope;

pub use admission::{
    calculate_empirical_admission_threshold, calculate_empirical_admission_threshold_samples,
    verify_admission_turnover, verify_admission_turnover_samples, AdmissionSample,
    AdmissionViolation, ADMISSION_TURNOVER_CAP, ADMISSION_TURNOVER_FLOOR,
    DEFAULT_TRAJECTORY_WINDOW_SIZE, JEFFREYS_PRIOR_ALPHA, JEFFREYS_PRIOR_BETA, MAX_NOISE_CEILING,
    MIN_TRAJECTORY_SAMPLES, STANDARD_DEVIATION_DISCOUNT_FACTOR,
};
pub use batch_envelope::{
    audit_commit_batch_envelope, has_cross_file_refactor_witness, BatchEnvelopeViolation,
    CommitBatchTotals, DELETION_TURNOVER_WEIGHT, MAX_COMMIT_BATCH_ADD_5D_ELOC,
    MAX_COMMIT_BATCH_DEL_5D_ELOC, MAX_COMMIT_BATCH_REFACTOR_ADD_5D_ELOC,
    TARGET_COMMIT_BATCH_ADD_5D_ELOC, TARGET_COMMIT_BATCH_DEL_5D_ELOC, TEST_BATCH_WEIGHT,
};
pub use micro_envelope::{
    audit_single_file_envelope, audit_single_file_envelope_with_batch, clamp_substantive_target,
    clamp_tspr_target, is_doc_comment_backfill_file, is_test_file_path, resolve_file_add_ceiling,
    resolve_file_add_ceiling_with_budget, resolve_file_del_ceiling_with_budget, DocBackfillMetrics,
    MicroEnvelopeViolation, SingleFile5dBounds, CROSS_FILE_REFACTOR_DEL_RATIO,
    CROSS_FILE_REFACTOR_MIN_DEL_ELOC, DEFAULT_FILE_LOC_BUDGET, MAX_DELETION_FRACTION_EROSION,
    MAX_EXISTING_FILE_ADD_5D_ELOC, MAX_EXPANSION_LOC_RATIO, MAX_FILE_DEL_5D_ELOC,
    MAX_NEW_FILE_5D_ELOC, MAX_REFACTOR_FILE_ADD_5D_ELOC, MAX_TEST_EXISTING_FILE_ADD_5D_ELOC,
    MAX_TEST_NEW_FILE_5D_ELOC, MAX_TEST_REFACTOR_FILE_ADD_5D_ELOC, MAX_WITNESSED_FILE_DEL_5D_ELOC,
    MIN_DELETION_ALLOWANCE_LOC, MIN_EXPANSION_ALLOWANCE_LOC, MIN_PHYS_ADD_SAMPLE_WIDTH,
    MIN_SUBSTANTIVE_RATIO, MIN_TSPR, REFACTOR_WITNESS_MIN_DEL_ELOC, SUBSTANTIVE_RATIO_FLOOR,
    SUBSTANTIVE_RATIO_HARD_CEILING, TARGET_EXISTING_FILE_ADD_5D_ELOC, TARGET_FILE_DEL_5D_ELOC,
    TARGET_NEW_FILE_5D_ELOC, TARGET_REFACTOR_FILE_ADD_5D_ELOC,
    TARGET_TEST_EXISTING_FILE_ADD_5D_ELOC, TARGET_TEST_NEW_FILE_5D_ELOC,
    TARGET_TEST_REFACTOR_FILE_ADD_5D_ELOC, TARGET_WITNESSED_FILE_DEL_5D_ELOC, TSPR_FLOOR,
    TSPR_HARD_CEILING, TSPR_VOUCH_FOR_DENSITY, WITNESS_COVERAGE_RATIO,
};
pub use tier_envelope::{EvaluatedArtifactEntry, TierBatchInput};

/// Composite report emitted by the unified differential bounds governor.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffBoundsVerdict {
    /// Per-file micro envelope violations detected in the candidate batch.
    pub file_violations: Vec<MicroEnvelopeViolation>,
    /// Macro batch envelope violation if additions or deletions exceed commit caps.
    pub batch_violation: Option<BatchEnvelopeViolation>,
    /// Empirical admission deficit violation when net turnover is below floor.
    pub admission_violation: Option<AdmissionViolation>,
    /// Derived empirical admission turnover threshold.
    pub admission_threshold: f64,
    /// True when all file, batch, and admission checks succeeded.
    pub is_admitted: bool,
}

/// Reports whether the full staged batch is exclusively structured doc-comment backfill.
pub fn is_pure_doc_comment_backfill_batch(
    staged_files: &[(&str, SingleFile5dBounds, bool)],
    batch_totals: &CommitBatchTotals,
) -> bool {
    if staged_files.is_empty() || batch_totals.total_physical_lines_added == 0 {
        return false;
    }
    if batch_totals.total_effective_lines_added != 0.0
        || batch_totals.total_effective_lines_deleted != 0.0
    {
        return false;
    }
    let mut doc_comment_added = 0usize;
    let mut blank_added = 0usize;
    for (_, file_envelope, _) in staged_files {
        if file_envelope.non_comment_non_blank_added != 0
            || file_envelope.executable_lines_deleted != 0
        {
            return false;
        }
        if file_envelope.physical_lines_added >= MIN_PHYS_ADD_SAMPLE_WIDTH
            && !is_doc_comment_backfill_file(file_envelope)
        {
            return false;
        }
        doc_comment_added += file_envelope.doc_comment_lines_added;
        blank_added += file_envelope.blank_lines_added;
    }
    let min_doc = batch_totals.total_physical_lines_added.div_ceil(2);
    if doc_comment_added == 0 || doc_comment_added < min_doc {
        return false;
    }
    let max_blank = 2usize.max(batch_totals.total_physical_lines_added / 4);
    blank_added <= max_blank
}

/// Unified governor evaluating two-tier decoupled clamping and empirical admission.
pub struct DiffBoundsGovernor;

impl DiffBoundsGovernor {
    /// Evaluates staged files with per-file refactor witnesses and structured Jeffreys samples.
    pub fn evaluate_with_witnesses(
        staged_files: &[(&str, SingleFile5dBounds, bool)],
        batch_totals: &CommitBatchTotals,
        recent_samples: &[AdmissionSample],
    ) -> DiffBoundsVerdict {
        Self::evaluate_with_complexity(
            staged_files,
            batch_totals,
            recent_samples,
            batch_totals.current_complexity,
            batch_totals.current_eloc,
        )
    }

    /// Evaluates staged files with explicit slice complexity and ELOC calibration for empirical admission.
    pub fn evaluate_with_complexity(
        staged_files: &[(&str, SingleFile5dBounds, bool)],
        batch_totals: &CommitBatchTotals,
        recent_samples: &[AdmissionSample],
        current_complexity: Option<f64>,
        current_eloc: Option<f64>,
    ) -> DiffBoundsVerdict {
        let complexity = current_complexity
            .or(batch_totals.current_complexity)
            .unwrap_or(0.0);
        let eloc = current_eloc.or(batch_totals.current_eloc).unwrap_or(1.0);
        let has_batch_refactor = has_cross_file_refactor_witness(
            batch_totals.total_effective_lines_added,
            batch_totals.total_effective_lines_deleted,
        );
        let mut raw_files_add = 0.0f64;
        let mut weighted_files_add = 0.0f64;
        let mut retired_files_del = 0.0f64;
        let mut file_violations = Vec::with_capacity(staged_files.len());

        for (file_path, file_envelope, file_has_witness) in staged_files {
            raw_files_add += file_envelope.effective_lines_added;
            let weight = if is_test_file_path(file_path) {
                TEST_BATCH_WEIGHT
            } else {
                1.0
            };
            weighted_files_add += file_envelope.effective_lines_added * weight;
            if file_envelope.is_exempt_whole_file_retirement() {
                retired_files_del += file_envelope.effective_lines_deleted;
            }

            if let Err(violation) = audit_single_file_envelope_with_batch(
                file_path,
                file_envelope,
                *file_has_witness,
                has_batch_refactor,
            ) {
                file_violations.push(violation);
            }
        }

        let mut effective_totals = if !staged_files.is_empty()
            && (raw_files_add - batch_totals.total_effective_lines_added).abs() < 1e-6
        {
            batch_totals.with_weighted_add((weighted_files_add * 100.0).round() / 100.0)
        } else {
            *batch_totals
        };
        if effective_totals.retired_eloc_deleted == 0.0 && retired_files_del > 0.0 {
            effective_totals = effective_totals.with_retired_eloc_deleted(retired_files_del);
        }

        let batch_violation = audit_commit_batch_envelope(&effective_totals).err();

        let (admission_violation, admission_threshold) =
            if is_pure_doc_comment_backfill_batch(staged_files, &effective_totals) {
                (
                    None,
                    calculate_empirical_admission_threshold_samples(
                        recent_samples,
                        complexity,
                        eloc,
                    ),
                )
            } else {
                match verify_admission_turnover_samples(
                    batch_totals.total_net_turnover,
                    recent_samples,
                    complexity,
                    eloc,
                ) {
                    Ok(threshold_value) => (None, threshold_value),
                    Err(violation) => (Some(violation.clone()), violation.required_threshold),
                }
            };

        let is_admitted = file_violations.is_empty()
            && batch_violation.is_none()
            && admission_violation.is_none();

        DiffBoundsVerdict {
            file_violations,
            batch_violation,
            admission_violation,
            admission_threshold,
            is_admitted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diff_bounds_governor_clean_pass() {
        let files = [(
            "src/lib.rs",
            SingleFile5dBounds::new(false, 50, 10, 45.0, 8.0, 0.9, 0.8),
            false,
        )];
        let totals = CommitBatchTotals::new(50, 10, 45.0, 8.0, 51.4);
        let samples = [
            AdmissionSample::new(10.0, true),
            AdmissionSample::new(15.0, true),
            AdmissionSample::new(12.0, true),
        ];
        let verdict = DiffBoundsGovernor::evaluate_with_witnesses(&files, &totals, &samples);
        assert!(verdict.is_admitted);
        assert_eq!(verdict.file_violations.len(), 0);
    }

    #[test]
    fn test_diff_bounds_governor_detects_overflow() {
        let files = [(
            "src/big.rs",
            SingleFile5dBounds::new(true, 270, 0, 250.0, 0.0, 0.9, 0.8),
            false,
        )];
        let totals = CommitBatchTotals::new(270, 0, 250.0, 0.0, 250.0);
        let verdict = DiffBoundsGovernor::evaluate_with_witnesses(&files, &totals, &[]);
        assert!(!verdict.is_admitted);
        assert_eq!(verdict.file_violations.len(), 1);
        assert_eq!(
            verdict.file_violations[0].rule_id,
            "BLOCK_FILE_ADD_OVERFLOW"
        );
    }

    #[test]
    fn test_governor_applies_test_batch_weight_and_cross_file_refactor_witness() {
        let weighted_test_files = [
            (
                "src/a.rs",
                SingleFile5dBounds::new(true, 200, 0, 190.0, 0.0, 0.9, 0.85),
                false,
            ),
            (
                "src/b.rs",
                SingleFile5dBounds::new(true, 200, 0, 190.0, 0.0, 0.9, 0.85),
                false,
            ),
            (
                "tests/rust/test_a.rs",
                SingleFile5dBounds::new(true, 340, 0, 320.0, 0.0, 0.9, 0.85),
                false,
            ),
        ];
        // Raw add = 700, weighted add = 190 + 190 + 320 * 0.5 = 540 <= 540
        let weighted_totals = CommitBatchTotals::new(740, 0, 700.0, 0.0, 700.0);
        let weighted_verdict = DiffBoundsGovernor::evaluate_with_witnesses(
            &weighted_test_files,
            &weighted_totals,
            &[],
        );
        assert!(weighted_verdict.is_admitted);

        // Cross-file refactor: split file (250 <= 260) + deleted monolith (360 >= 0.6 * 600)
        let refactor_files = [
            (
                "src/split_a.rs",
                SingleFile5dBounds::new(true, 260, 0, 250.0, 0.0, 0.9, 0.85),
                false,
            ),
            (
                "src/split_b.rs",
                SingleFile5dBounds::new(true, 260, 0, 250.0, 0.0, 0.9, 0.85),
                false,
            ),
            (
                "src/old_monolith.rs",
                SingleFile5dBounds::new(false, 110, 360, 100.0, 360.0, 0.9, 0.85),
                true,
            ),
        ];
        let refactor_totals = CommitBatchTotals::new(630, 360, 600.0, 360.0, 888.0);
        let refactor_verdict =
            DiffBoundsGovernor::evaluate_with_witnesses(&refactor_files, &refactor_totals, &[]);
        assert!(refactor_verdict.is_admitted);
    }

    #[test]
    fn test_governor_admits_verified_whole_file_retirement_and_doc_backfill_batches() {
        let retired_files = [(
            "src/obsolete.rs",
            SingleFile5dBounds::new(false, 0, 420, 0.0, 400.0, 1.0, 1.0)
                .with_verified_whole_file_retirement(true),
            false,
        )];
        let retired_totals = CommitBatchTotals::new(0, 420, 0.0, 400.0, 320.0);
        let retired_verdict =
            DiffBoundsGovernor::evaluate_with_witnesses(&retired_files, &retired_totals, &[]);
        assert!(retired_verdict.is_admitted);
        assert!(retired_verdict.file_violations.is_empty());
        assert!(retired_verdict.batch_violation.is_none());

        let doc_files = [(
            "src/doc_only.rs",
            SingleFile5dBounds::new(false, 16, 0, 0.0, 0.0, 0.0, 0.0).with_doc_backfill_metrics(
                DocBackfillMetrics {
                    doc_comment_added: 14,
                    blank_added: 2,
                    non_comment_non_blank_added: 0,
                    executable_deleted: 0,
                },
            ),
            false,
        )];
        let doc_totals = CommitBatchTotals::new(16, 0, 0.0, 0.0, 0.0);
        let doc_verdict = DiffBoundsGovernor::evaluate_with_witnesses(&doc_files, &doc_totals, &[]);
        assert!(doc_verdict.is_admitted);
        assert!(doc_verdict.admission_violation.is_none());
    }

    #[test]
    fn test_evaluate_with_complexity_applies_noise_damping_when_provided() {
        let files = [(
            "src/lib.rs",
            SingleFile5dBounds::new(false, 20, 0, 18.0, 0.0, 0.90, 0.85),
            false,
        )];
        let samples = [
            AdmissionSample::new(30.0, true),
            AdmissionSample::new(30.0, true),
            AdmissionSample::new(30.0, true),
            AdmissionSample::new(30.0, true),
        ];
        let base_totals = CommitBatchTotals::new(20, 0, 18.0, 0.0, 18.0);
        let base_verdict =
            DiffBoundsGovernor::evaluate_with_witnesses(&files, &base_totals, &samples);
        assert!(base_verdict.admission_threshold > 18.0);
        assert!(!base_verdict.is_admitted);

        let noisy_totals = base_totals.with_complexity(200.0, 100.0);
        let noisy_verdict =
            DiffBoundsGovernor::evaluate_with_witnesses(&files, &noisy_totals, &samples);
        assert!(noisy_verdict.admission_threshold < base_verdict.admission_threshold);
        assert!(noisy_verdict.is_admitted);
    }
}
