//! Module: fg-gate::diff_bounds::tier_envelope::rules — Per-Entry & Batch Rule Evaluators
//! File Path: crates/fg-gate/src/diff_bounds/tier_envelope/rules.rs
//! Architecture Role: Evaluates per-artifact envelope rules (floors/ceilings/5D density guard)
//!   and tiered batch upper limits (`max_batch_files`, payload bytes, add/del ELOC).

use fg_core::models::{FileArtifactKind, ProjectionTier, TierBatchPolicy};

use super::super::batch_envelope::BatchEnvelopeViolation;
use super::super::micro_envelope::{
    audit_single_file_envelope_with_batch, MicroEnvelopeViolation, SingleFile5dBounds,
    REFACTOR_WITNESS_MIN_DEL_ELOC,
};
use super::violations::{
    build_batch_add_violation, build_batch_bytes_violation, build_batch_del_violation,
    build_batch_files_violation, build_custom_add_overflow, build_custom_del_overflow,
    build_doc_floor_violation,
};
use super::EvaluatedArtifactEntry;

pub(super) fn evaluate_entry_envelope(
    entry: &EvaluatedArtifactEntry<'_>,
    bounds: &SingleFile5dBounds,
    has_batch_refactor: bool,
    violations: &mut Vec<MicroEnvelopeViolation>,
) {
    let policy = entry.resolved_policy;
    if policy.kind == FileArtifactKind::InvalidOther {
        return;
    }

    let floor = f64::from(policy.file_add_floor_tenths) / 10.0;
    let total_activity = bounds.physical_lines_added as f64 + bounds.physical_lines_deleted as f64;
    if floor > 0.0
        && policy.kind == FileArtifactKind::Documentation
        && !bounds.is_exempt_whole_file_retirement()
        && total_activity > 0.0
        && total_activity < floor
    {
        violations.push(build_doc_floor_violation(entry.path, total_activity, floor));
    }

    if policy.kind == FileArtifactKind::SourceCode
        && policy.enforce_density_guard
        && !policy.has_explicit_override
    {
        if let Err(err) = audit_single_file_envelope_with_batch(
            entry.path,
            bounds,
            entry.is_refactor_witness,
            has_batch_refactor,
        ) {
            violations.push(err);
        }
        return;
    }

    let has_file_refactor = entry.is_refactor_witness
        || has_batch_refactor
        || bounds.effective_lines_deleted > REFACTOR_WITNESS_MIN_DEL_ELOC;
    let add_ceiling = if has_file_refactor {
        f64::from(policy.refactor_add_ceiling_tenths) / 10.0
    } else if bounds.is_new_file {
        f64::from(policy.new_file_add_ceiling_tenths) / 10.0
    } else {
        f64::from(policy.existing_add_ceiling_tenths) / 10.0
    };
    if add_ceiling > 0.0 && bounds.effective_lines_added > add_ceiling {
        violations.push(build_custom_add_overflow(
            entry.path,
            bounds.effective_lines_added,
            add_ceiling,
        ));
    }
    let del_ceiling = f64::from(policy.file_del_ceiling_tenths) / 10.0;
    if del_ceiling > 0.0
        && !entry.is_refactor_witness
        && !bounds.is_exempt_whole_file_retirement()
        && bounds.effective_lines_deleted > del_ceiling
    {
        violations.push(build_custom_del_overflow(
            entry.path,
            bounds.effective_lines_deleted,
            del_ceiling,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate_tiered_batch_limits(
    tier: ProjectionTier,
    policy: &TierBatchPolicy,
    file_count: usize,
    payload_bytes: u64,
    weighted_add: f64,
    raw_del: f64,
    retired_del: f64,
    has_batch_refactor: bool,
) -> Option<BatchEnvelopeViolation> {
    if tier != ProjectionTier::SystemTrunk {
        let max_files = if has_batch_refactor {
            policy.max_batch_refactor_files
        } else {
            policy.max_batch_files
        };
        if file_count > max_files {
            return Some(build_batch_files_violation(tier, file_count, max_files));
        }
        if payload_bytes > policy.max_batch_payload_bytes {
            return Some(build_batch_bytes_violation(
                tier,
                payload_bytes,
                policy.max_batch_payload_bytes,
            ));
        }
    }
    let max_add = if has_batch_refactor {
        policy.max_batch_refactor_add_eloc
    } else {
        policy.max_batch_add_eloc
    };
    if weighted_add > max_add {
        return Some(build_batch_add_violation(tier, weighted_add, max_add));
    }
    let effective_del = (raw_del - retired_del.max(0.0)).max(0.0);
    if effective_del > policy.max_batch_del_eloc {
        return Some(build_batch_del_violation(
            tier,
            effective_del,
            policy.max_batch_del_eloc,
        ));
    }
    None
}

pub(super) fn is_exempt_commit_type(commit_type: &str) -> bool {
    let normalized = commit_type.trim().to_ascii_lowercase();
    matches!(normalized.as_str(), "fix" | "revert")
}
