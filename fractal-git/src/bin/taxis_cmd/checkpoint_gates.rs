//! Module: taxis_cmd::checkpoint_gates — Ring 0 Promotion Gate Evaluators
//! File Path: src/bin/taxis_cmd/checkpoint_gates.rs
//! Architecture Role: Collects changed artifacts, candidate symbols, DiffBoundsGovernor envelopes,
//!   and AuditEngine snapshot findings before `checkpoint promote` writes a governed commit.

use std::collections::{BTreeMap, BTreeSet};

use fg_gate::audit_engine::{
    audit_snapshot_slices, AuditFinding, AuditSeverity, SnapshotFileSlice,
};
use fg_gate::commit_guard::declaration::{extract_candidate_symbols_from_lines, CandidateSymbol};
use fg_gate::diff_bounds::CommitBatchTotals;
use fg_gate::BranchGovernanceFloor;
use fractal_git::constants::cli::CliTag;

use super::common::reject;
use super::gate_slice::{
    build_evaluated_slice_entry, compute_batch_totals, is_binary_payload, EvaluatedSliceEntry,
};
use super::gate_slice_ledger::{evaluate_tiered_slice_verdict, StagedArtifactMeta};
use super::repo_view::RepoView;
use super::tree_view::TreeEntry;

pub(super) struct ChangedArtifacts {
    pub(super) touched: Vec<String>,
    pub(super) blobs: Vec<(String, Vec<u8>)>,
    pub(super) slices: Vec<EvaluatedSliceEntry>,
    pub(super) metas: Vec<StagedArtifactMeta>,
}

pub(super) fn collect_changed_artifacts(
    view: &RepoView,
    base_tree: &BTreeMap<String, TreeEntry>,
    next_tree: &BTreeMap<String, TreeEntry>,
) -> ChangedArtifacts {
    let mut keys = BTreeSet::new();
    keys.extend(base_tree.keys().cloned());
    keys.extend(next_tree.keys().cloned());

    let mut touched = Vec::new();
    let mut blobs = Vec::new();
    let mut slices = Vec::new();
    let mut metas = Vec::new();
    for rel_path in keys {
        let old_opt = base_tree.get(&rel_path);
        let new_opt = next_tree.get(&rel_path);
        if old_opt.map(|e| (e.oid, e.mode)) == new_opt.map(|e| (e.oid, e.mode)) {
            continue;
        }
        let old_bytes = old_opt.and_then(|e| view.blob_payload(&e.oid).ok());
        let new_bytes = new_opt.and_then(|e| view.blob_payload(&e.oid).ok());
        let is_binary =
            is_binary_payload(old_bytes.as_deref()) || is_binary_payload(new_bytes.as_deref());
        let file_bytes = new_bytes.as_deref().map_or(0, |b| b.len() as u64);
        if let Some(ref payload) = new_bytes {
            blobs.push((rel_path.clone(), payload.clone()));
        }
        metas.push(StagedArtifactMeta {
            path: rel_path.clone(),
            file_bytes,
            is_binary,
            is_deleted: new_opt.is_none(),
        });
        if let Some(slice) = build_evaluated_slice_entry(
            rel_path.clone(),
            old_opt.is_none(),
            new_opt.is_none(),
            old_bytes.as_deref(),
            new_bytes.as_deref(),
        ) {
            slices.push(slice);
        }
        touched.push(rel_path);
    }
    ChangedArtifacts {
        touched,
        blobs,
        slices,
        metas,
    }
}

pub(super) fn collect_candidate_symbols(blobs: &[(String, Vec<u8>)]) -> Vec<CandidateSymbol> {
    let mut symbols = Vec::new();
    for (_, payload) in blobs {
        if let Ok(text) = std::str::from_utf8(payload) {
            let lines: Vec<&str> = text.lines().collect();
            for candidate in extract_candidate_symbols_from_lines(&lines) {
                if !symbols
                    .iter()
                    .any(|s: &CandidateSymbol| s.name == candidate.name)
                {
                    symbols.push(candidate);
                }
            }
        }
    }
    symbols
}

pub(super) fn enforce_diff_bounds(
    view: &RepoView,
    commit_type: &str,
    slices: &[EvaluatedSliceEntry],
    metas: &[StagedArtifactMeta],
) {
    let totals: CommitBatchTotals = compute_batch_totals(slices);
    let witness_flags = vec![false; slices.len()];
    let is_strict = BranchGovernanceFloor::resolve(view.git_dir()).tier
        != fg_core::models::BranchEnforcementTier::Native;
    let (_, verdict) = evaluate_tiered_slice_verdict(
        view.git_dir(),
        view.work_root(),
        commit_type,
        is_strict,
        slices,
        metas,
        &witness_flags,
        &totals,
    );
    if !verdict.is_admitted {
        reject_diff_bounds(&verdict);
    }
}

#[cold]
fn reject_diff_bounds(verdict: &fg_gate::diff_bounds::DiffBoundsVerdict) -> ! {
    use std::fmt::Write as _;
    let mut msg = String::from("checkpoint promote rejected by DiffBoundsGovernor:\n");
    for v in &verdict.file_violations {
        let _ = writeln!(msg, "  - [{}] {}: {}", v.rule_id, v.file_path, v.message);
    }
    if let Some(ref b) = verdict.batch_violation {
        let _ = writeln!(msg, "  - [{}] {}", b.rule_id, b.message);
    }
    if let Some(ref a) = verdict.admission_violation {
        let _ = writeln!(msg, "  - [{}] {}", a.rule_id, a.message);
    }
    reject(CliTag::COMMIT_GOVERNANCE_FAIL, msg);
}

pub(super) fn enforce_snapshot_audit(blobs: &[(String, Vec<u8>)]) {
    let file_slices: Vec<SnapshotFileSlice<'_>> = blobs
        .iter()
        .map(|(path, bytes)| SnapshotFileSlice {
            rel_path: path.as_str(),
            content: bytes.as_slice(),
        })
        .collect();
    let bundle = audit_snapshot_slices(&file_slices)
        .unwrap_or_else(|err| reject(CliTag::VERIFY_FAIL, format!("audit engine error: {err}")));
    let mut blocking: Vec<&AuditFinding> = Vec::new();
    for outcome in &bundle.file_outcomes {
        for finding in &outcome.findings {
            if finding.severity == AuditSeverity::Error {
                blocking.push(finding);
            }
        }
    }
    for finding in &bundle.cross_file_findings {
        if finding.severity == AuditSeverity::Error {
            blocking.push(finding);
        }
    }
    if !blocking.is_empty() {
        reject_audit_findings(&blocking);
    }
}

#[cold]
fn reject_audit_findings(findings: &[&AuditFinding]) -> ! {
    let formatted: Vec<String> = findings
        .iter()
        .map(|f| format!("[{}] {}:{}", f.rule_id, f.file, f.message))
        .collect();
    reject(
        CliTag::VERIFY_FAIL,
        format!(
            "checkpoint promote blocked by Ring 0 snapshot audit:\n  {}",
            formatted.join("\n  ")
        ),
    );
}
