//! Module: fg-gate::diff_bounds::tier_envelope — Tiered & Taxonomy-Aware Commit Batch Bounds
//! File Path: crates/fg-gate/src/diff_bounds/tier_envelope/mod.rs
//! Architecture Role: Evaluates upper and lower commit batch bounds per fractal projection tier
//!   (+50% max add ELOC scaling) and three-class binary file taxonomy (`SourceCode`, `Documentation`,
//!   `InvalidOther`), with zero loop-local heap allocations on clean paths.
//!
//! Domain Governance Rules: FGT-GAT-001, FGT-POL-001, FGT-PRF-001.

mod rules;
mod violations;

#[cfg(test)]
mod unit_tests;

use fg_core::models::{
    FileArtifactKind, FractalLimitOverrides, ProjectionTier, ResolvedFilePolicy,
};

use super::admission::{calculate_empirical_admission_threshold_samples, AdmissionSample};
use super::batch_envelope::{
    has_cross_file_refactor_witness, CommitBatchTotals, TEST_BATCH_WEIGHT,
};
use super::micro_envelope::{is_doc_comment_backfill_file, is_test_file_path, SingleFile5dBounds};
use super::{DiffBoundsGovernor, DiffBoundsVerdict};

use self::rules::{evaluate_entry_envelope, evaluate_tiered_batch_limits, is_exempt_commit_type};
use self::violations::{
    build_disallowed_artifact_violation, build_empty_batch_violation, build_file_bytes_violation,
    build_micro_spam_violation, build_turnover_deficit_violation,
};

/// Single staged artifact paired with size, binary flag, resolved taxonomy, and optional 5D metrics.
#[derive(Debug, Clone, Copy)]
pub struct EvaluatedArtifactEntry<'a> {
    /// Normalized repository-relative path.
    pub path: &'a str,
    /// Staged object byte length (`0` for deleted entries).
    pub file_bytes: u64,
    /// Whether raw bytes indicate binary non-UTF-8 content.
    pub is_binary: bool,
    /// Extension/filename policy resolved from `FileTaxonomyPolicy`.
    pub resolved_policy: ResolvedFilePolicy,
    /// Optional 5D ELOC envelope metrics (`Some` for text additions/deletions/modifications).
    pub bounds: Option<SingleFile5dBounds>,
    /// Explicit per-file refactor deletion witness.
    pub is_refactor_witness: bool,
    /// Whether this staged entry deletes the file from the index/tree.
    pub is_deleted: bool,
}

/// Complete tiered input evaluated by [`DiffBoundsGovernor::evaluate_for_tier`].
#[derive(Debug, Clone, Copy)]
pub struct TierBatchInput<'a> {
    /// Fractal tier owning the active worktree.
    pub tier: ProjectionTier,
    /// Commit type extracted from message header (e.g. `feat`, `fix`, `revert`, `docs`).
    pub commit_type: &'a str,
    /// Whether `Strict` governance blocks unpermitted artifact kinds/unknown extensions.
    pub is_strict: bool,
    /// All staged entries across all artifact kinds.
    pub entries: &'a [EvaluatedArtifactEntry<'a>],
    /// Aggregate commit batch totals.
    pub totals: &'a CommitBatchTotals,
    /// Historical admission samples bucketed for this tier.
    pub history_samples: &'a [AdmissionSample],
    /// Count of preceding consecutive low-turnover non-fix/revert commits in this tier bucket.
    pub consecutive_low_turnover_commits: usize,
    /// Binary-vault tier and global bound overrides.
    pub overrides: &'a FractalLimitOverrides,
}

impl DiffBoundsGovernor {
    /// Evaluates per-extension, tiered upper (+50% max add ELOC), and tiered lower bounds.
    #[must_use]
    pub fn evaluate_for_tier(input: &TierBatchInput<'_>) -> DiffBoundsVerdict {
        let policy = input.overrides.resolve_batch_policy(input.tier);
        let complexity = input.totals.current_complexity.unwrap_or(0.0);
        let eloc = input.totals.current_eloc.unwrap_or(1.0);

        if input.entries.is_empty() {
            return DiffBoundsVerdict {
                file_violations: Vec::new(),
                batch_violation: Some(build_empty_batch_violation(input.tier)),
                admission_violation: None,
                admission_threshold: 0.0,
                is_admitted: false,
            };
        }

        let has_batch_refactor = has_cross_file_refactor_witness(
            input.totals.total_effective_lines_added,
            input.totals.total_effective_lines_deleted,
        ) || input.entries.iter().any(|entry| entry.is_refactor_witness);

        let mut file_violations = Vec::with_capacity(4);
        let mut total_payload_bytes = 0u64;
        let mut raw_add = 0.0f64;
        let mut weighted_add = 0.0f64;
        let mut retired_del = 0.0f64;
        let mut all_min_exempt = true;
        let mut all_doc_backfill = input.totals.total_physical_lines_added > 0
            && input.totals.total_effective_lines_added == 0.0
            && input.totals.total_effective_lines_deleted == 0.0;
        let mut doc_comment_added = 0usize;
        let mut blank_added = 0usize;
        let mut all_retired = true;

        for entry in input.entries {
            total_payload_bytes = total_payload_bytes.saturating_add(entry.file_bytes);
            if !entry.resolved_policy.min_batch_turnover_exempt {
                all_min_exempt = false;
            }
            if input.is_strict && !entry.is_deleted && !entry.resolved_policy.allow_commit_in_strict
            {
                file_violations.push(build_disallowed_artifact_violation(
                    entry.path,
                    entry.resolved_policy.kind,
                    entry.is_binary,
                ));
            }
            if !entry.is_deleted
                && entry.resolved_policy.max_file_bytes > 0
                && entry.file_bytes > entry.resolved_policy.max_file_bytes
            {
                file_violations.push(build_file_bytes_violation(
                    entry.path,
                    entry.file_bytes,
                    entry.resolved_policy.max_file_bytes,
                ));
            }

            if let Some(bounds) = entry.bounds {
                raw_add += bounds.effective_lines_added;
                weighted_add += bounds.effective_lines_added * entry_batch_weight(entry);
                if bounds.is_exempt_whole_file_retirement() {
                    retired_del += bounds.effective_lines_deleted;
                } else {
                    all_retired = false;
                }
                if all_doc_backfill {
                    if bounds.non_comment_non_blank_added != 0
                        || bounds.executable_lines_deleted != 0
                        || (bounds.physical_lines_added > 2
                            && !is_doc_comment_backfill_file(&bounds))
                    {
                        all_doc_backfill = false;
                    }
                    doc_comment_added += bounds.doc_comment_lines_added;
                    blank_added += bounds.blank_lines_added;
                }
                evaluate_entry_envelope(entry, &bounds, has_batch_refactor, &mut file_violations);
            } else {
                if !entry.is_deleted {
                    all_retired = false;
                }
                if entry.resolved_policy.kind != FileArtifactKind::Documentation {
                    all_doc_backfill = false;
                }
            }
        }

        let effective_weighted_add =
            if raw_add > 0.0 && (raw_add - input.totals.total_effective_lines_added).abs() < 1e-6 {
                (weighted_add * 100.0).round() / 100.0
            } else {
                input.totals.total_weighted_effective_lines_added
            };

        let effective_retired_del = if input.totals.retired_eloc_deleted > 0.0 {
            input.totals.retired_eloc_deleted
        } else {
            retired_del
        };

        let batch_violation = evaluate_tiered_batch_limits(
            input.tier,
            &policy,
            input.entries.len(),
            total_payload_bytes,
            effective_weighted_add,
            input.totals.total_effective_lines_deleted,
            effective_retired_del,
            has_batch_refactor,
        );

        let min_doc = input.totals.total_physical_lines_added.div_ceil(2);
        let max_blank = 2usize.max(input.totals.total_physical_lines_added / 4);
        let pure_doc_backfill = all_doc_backfill
            && doc_comment_added > 0
            && doc_comment_added >= min_doc
            && blank_added <= max_blank;

        let is_fix_or_revert = is_exempt_commit_type(input.commit_type);
        let turnover_exempt =
            is_fix_or_revert || pure_doc_backfill || all_min_exempt || all_retired;

        let raw_threshold = calculate_empirical_admission_threshold_samples(
            input.history_samples,
            complexity,
            eloc,
        );
        let capped_threshold = raw_threshold.min(policy.admission_turnover_cap);

        let admission_violation = if turnover_exempt {
            None
        } else if input.totals.total_net_turnover < capped_threshold {
            Some(build_turnover_deficit_violation(
                input.tier,
                input.totals.total_net_turnover,
                capped_threshold,
            ))
        } else if !is_fix_or_revert
            && input.totals.total_net_turnover < policy.admission_turnover_cap
            && input.consecutive_low_turnover_commits >= policy.max_consecutive_micro_commits
        {
            Some(build_micro_spam_violation(
                input.tier,
                input.consecutive_low_turnover_commits,
                policy.max_consecutive_micro_commits,
                input.totals.total_net_turnover,
                policy.admission_turnover_cap,
            ))
        } else {
            None
        };

        let is_admitted = file_violations.is_empty()
            && batch_violation.is_none()
            && admission_violation.is_none();

        DiffBoundsVerdict {
            file_violations,
            batch_violation,
            admission_violation,
            admission_threshold: capped_threshold,
            is_admitted,
        }
    }
}

fn entry_batch_weight(entry: &EvaluatedArtifactEntry<'_>) -> f64 {
    let custom_weight = f64::from(entry.resolved_policy.batch_add_weight_bps) / 10_000.0;
    if entry.resolved_policy.kind == FileArtifactKind::SourceCode && is_test_file_path(entry.path) {
        custom_weight.min(TEST_BATCH_WEIGHT)
    } else {
        custom_weight
    }
}
