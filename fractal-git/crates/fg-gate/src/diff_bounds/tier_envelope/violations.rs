//! Module: fg-gate::diff_bounds::tier_envelope::violations — Tiered Envelope Violation Builders
//! File Path: crates/fg-gate/src/diff_bounds/tier_envelope/violations.rs
//! Architecture Role: Cold-path structured error builders for tiered batch bounds and taxonomy blocks.

use fg_core::models::{FileArtifactKind, ProjectionTier};

use super::super::admission::AdmissionViolation;
use super::super::batch_envelope::BatchEnvelopeViolation;
use super::super::micro_envelope::MicroEnvelopeViolation;

#[cold]
pub(super) fn build_empty_batch_violation(tier: ProjectionTier) -> BatchEnvelopeViolation {
    BatchEnvelopeViolation {
        rule_id: "BLOCK_EMPTY_COMMIT_BATCH",
        message: format!(
            "Commit batch in '{}' worktree contains 0 staged files; minimum 1 staged file required",
            tier.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_disallowed_artifact_violation(
    path: &str,
    kind: FileArtifactKind,
    is_binary: bool,
) -> MicroEnvelopeViolation {
    MicroEnvelopeViolation {
        rule_id: "BLOCK_DISALLOWED_ARTIFACT_KIND",
        file_path: path.to_owned(),
        message: format!(
            "Artifact class '{}' (binary={is_binary}) is blocked under Strict taxonomy rules; exclude it or whitelist extension via 'taxis policy ext set'",
            kind.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_file_bytes_violation(
    path: &str,
    file_bytes: u64,
    max_file_bytes: u64,
) -> MicroEnvelopeViolation {
    MicroEnvelopeViolation {
        rule_id: "BLOCK_FILE_BYTES_OVERFLOW",
        file_path: path.to_owned(),
        message: format!(
            "File byte size ({file_bytes} B) exceeds extension ceiling ({max_file_bytes} B)"
        ),
    }
}

#[cold]
pub(super) fn build_doc_floor_violation(
    path: &str,
    actual: f64,
    floor: f64,
) -> MicroEnvelopeViolation {
    MicroEnvelopeViolation {
        rule_id: "BLOCK_FILE_ADD_FLOOR",
        file_path: path.to_owned(),
        message: format!(
            "Documentation edit ({actual:.1} lines) is below minimum floor ({floor:.1})"
        ),
    }
}

#[cold]
pub(super) fn build_custom_add_overflow(
    path: &str,
    actual: f64,
    ceiling: f64,
) -> MicroEnvelopeViolation {
    MicroEnvelopeViolation {
        rule_id: "BLOCK_FILE_ADD_OVERFLOW",
        file_path: path.to_owned(),
        message: format!(
            "File addition ({actual:.1} weighted ELOC) exceeds configured extension ceiling ({ceiling:.1})"
        ),
    }
}

#[cold]
pub(super) fn build_custom_del_overflow(
    path: &str,
    actual: f64,
    ceiling: f64,
) -> MicroEnvelopeViolation {
    MicroEnvelopeViolation {
        rule_id: "BLOCK_CAPABILITY_EROSION",
        file_path: path.to_owned(),
        message: format!(
            "File deletion ({actual:.1} weighted ELOC) exceeds configured extension ceiling ({ceiling:.1})"
        ),
    }
}

#[cold]
pub(super) fn build_batch_files_violation(
    tier: ProjectionTier,
    count: usize,
    limit: usize,
) -> BatchEnvelopeViolation {
    BatchEnvelopeViolation {
        rule_id: "BLOCK_BATCH_FILES_OVERFLOW",
        message: format!(
            "Tier '{}' staged file count ({count}) exceeds per-commit limit ({limit})",
            tier.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_batch_bytes_violation(
    tier: ProjectionTier,
    actual: u64,
    limit: u64,
) -> BatchEnvelopeViolation {
    BatchEnvelopeViolation {
        rule_id: "BLOCK_BATCH_BYTES_OVERFLOW",
        message: format!(
            "Tier '{}' staged payload ({actual} B) exceeds commit limit ({limit} B)",
            tier.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_batch_add_violation(
    tier: ProjectionTier,
    actual: f64,
    limit: f64,
) -> BatchEnvelopeViolation {
    BatchEnvelopeViolation {
        rule_id: "BLOCK_BATCH_ADD_OVERFLOW",
        message: format!(
            "Tier '{}' batch additions ({actual:.1} weighted ELOC) exceed ceiling ({limit:.1})",
            tier.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_batch_del_violation(
    tier: ProjectionTier,
    actual: f64,
    limit: f64,
) -> BatchEnvelopeViolation {
    BatchEnvelopeViolation {
        rule_id: "BLOCK_BATCH_DEL_OVERFLOW",
        message: format!(
            "Tier '{}' batch deletions ({actual:.1} weighted ELOC) exceed ceiling ({limit:.1})",
            tier.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_turnover_deficit_violation(
    tier: ProjectionTier,
    actual: f64,
    threshold: f64,
) -> AdmissionViolation {
    AdmissionViolation {
        rule_id: "BLOCK_ADMISSION_TURNOVER_DEFICIT",
        actual_turnover: actual,
        required_threshold: threshold,
        turnover: format!("{actual:.1}"),
        threshold: format!("{threshold:.1}"),
        message: format!(
            "Tier '{}' batch net weighted ELOC turnover ({actual:.1}) is below floor ({threshold:.1})",
            tier.as_str()
        ),
    }
}

#[cold]
pub(super) fn build_micro_spam_violation(
    tier: ProjectionTier,
    streak: usize,
    limit: usize,
    turnover: f64,
    cap: f64,
) -> AdmissionViolation {
    AdmissionViolation {
        rule_id: "BLOCK_MICRO_COMMIT_SPAM",
        actual_turnover: turnover,
        required_threshold: cap,
        turnover: format!("{turnover:.1}"),
        threshold: format!("{cap:.1}"),
        message: format!(
            "Tier '{}' recorded {streak} consecutive low-turnover non-fix commits (limit {limit}); bundle or reach {cap:.1} ELOC",
            tier.as_str()
        ),
    }
}
