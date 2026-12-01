//! Module: taxis_cmd::merge_clean — Clean Merge Finalization & Conflict Auto-Resolution
//! File Path: src/bin/taxis_cmd/merge_clean.rs
//! Architecture Role: Helper submodule for `taxis merge` encapsulating text/block 3-way conflict
//!   auto-resolution, policy-gated `.taxis-lww` resolution, clean merge commit creation, and
//!   post-merge hygiene auditing.
//! Dependencies & Triggers: Loaded as a private submodule of `src/bin/taxis_cmd/merge.rs`.
//! Responsibilities: Auto-resolve eligible conflict entries, audit changed blobs, synthesize the
//!   merged tree & 2-parent merge commit, and dispatch atomic TAXC/lineage/hook updates.
//! Exit Semantics & Design Rationale:
//!   - Preserves clean-merge security/governance checks (`verify_clean_merge_blobs`, rewrite guard)
//!     while keeping `merge.rs` under the workspace ELOC budget.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-ALG-001`: Algorithmic three-way tree equivalence guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::BTreeMap;

use fg_algorithms::merge::{
    evaluate_lww_eligibility, select_lww_winner, BlockThreeWayMerge, ConflictEntry, LwwDecision,
    LwwRuleSet, TextThreeWayMerge,
};
use fg_core::constants::git::OBJ_BLOB;
use fg_core::models::{EnforcementTier, FileArtifactKind, FileTaxonomyPolicy, ObjectKind, Oid};
use fg_core::traits::OdbStore;
use fg_gate::audit_engine::rule_registry::is_test_or_fixture_path;
use fg_gate::audit_engine::{scan_content_secrets, scan_destructive_taint};
use fg_gate::ConflictGuard;
use fg_storage::LooseOdb;
use fractal_git::constants::cli::CliTag;

use super::super::common::reject;
use super::super::repo_view::RepoView;
use super::super::tree_view::TreeEntry;

/// Attempts text 3-way merge, semantic block fallback, and policy-gated `.taxis-lww` resolution.
pub(super) fn resolve_auto_mergable_conflicts(
    view: &RepoView,
    target_label: &str,
    commits: (&Oid, &Oid),
    tree_and_conflicts: (&mut BTreeMap<String, Oid>, Vec<ConflictEntry>),
) -> Vec<ConflictEntry> {
    let (ours_commit, theirs_commit) = commits;
    let (merged_tree, conflicts) = tree_and_conflicts;
    let mut remaining_conflicts = Vec::new();
    let odb = LooseOdb::new(view.git_dir());
    let lww_ctx = load_lww_merge_context(view, ours_commit, theirs_commit);

    for conflict in conflicts {
        if let Some(new_oid) = try_auto_merge_conflict_blob(view, &odb, (&conflict, target_label)) {
            merged_tree.insert(conflict.path.clone(), new_oid);
        } else if let Some(lww_oid) = try_lww_conflict_resolution(&lww_ctx, &conflict) {
            merged_tree.insert(conflict.path.clone(), lww_oid);
        } else {
            remaining_conflicts.push(conflict);
        }
    }
    remaining_conflicts
}

struct LwwMergeContext {
    rules: LwwRuleSet,
    policy_enabled: bool,
    taxonomy: FileTaxonomyPolicy,
    ours_epoch: i64,
    theirs_epoch: i64,
}

fn load_lww_merge_context(
    view: &RepoView,
    ours_commit: &Oid,
    theirs_commit: &Oid,
) -> LwwMergeContext {
    let common_dir = super::super::repo_view_locate::resolve_common_dir(view.git_dir());
    let policy_enabled = super::super::config::load_repo_config(view.git_dir()).allow_lww();
    let lww_path = view.work_root().join(".taxis-lww");
    let rules = std::fs::read_to_string(&lww_path)
        .map(|text| LwwRuleSet::parse(&text))
        .unwrap_or_default();
    let (taxonomy, _) =
        super::super::worktree_projection::load_policy_taxonomy_and_limits(&common_dir);
    let ours_epoch = read_commit_epoch(view, ours_commit);
    let theirs_epoch = read_commit_epoch(view, theirs_commit);
    LwwMergeContext {
        rules,
        policy_enabled,
        taxonomy,
        ours_epoch,
        theirs_epoch,
    }
}

fn read_commit_epoch(view: &RepoView, commit_oid: &Oid) -> i64 {
    view.object(commit_oid)
        .ok()
        .filter(|obj| obj.kind == ObjectKind::Commit)
        .and_then(|obj| {
            fg_object::borrowed::GitCommitRef::parse(&obj.payload)
                .ok()
                .and_then(|commit| {
                    commit
                        .committer()
                        .rsplit_once('>')
                        .and_then(|(_, ts_text)| ts_text.split_whitespace().next())
                        .and_then(|seconds| seconds.parse::<i64>().ok())
                })
        })
        .unwrap_or(0)
}

fn try_lww_conflict_resolution(ctx: &LwwMergeContext, conflict: &ConflictEntry) -> Option<Oid> {
    let (ours_oid, theirs_oid) = (conflict.ours_oid?, conflict.theirs_oid?);
    let kind = ctx.taxonomy.classify_path(&conflict.path, false).kind;
    match evaluate_lww_eligibility(&conflict.path, kind, &ctx.rules, ctx.policy_enabled) {
        LwwDecision::Admitted => {
            let (winner_oid, winner_side) =
                select_lww_winner(ours_oid, theirs_oid, ctx.ours_epoch, ctx.theirs_epoch);
            fg_core::diag_info!(
                "merge",
                "resolved '{}' via .taxis-lww winner={} (ours_epoch={}, theirs_epoch={})",
                conflict.path,
                winner_side,
                ctx.ours_epoch,
                ctx.theirs_epoch
            );
            Some(winner_oid)
        }
        LwwDecision::ForbiddenSourceCode => {
            fg_core::diag_warn!(
                "merge",
                ".taxis-lww refused SourceCode file '{}'; keeping explicit conflict",
                conflict.path
            );
            None
        }
        LwwDecision::DisabledByPolicy => {
            fg_core::diag_warn!(
                "merge",
                ".taxis-lww matched '{}' but merge.allowlww=true is not enabled",
                conflict.path
            );
            None
        }
        LwwDecision::NotMatched => None,
    }
}

/// Attempts text or block-level 3-way merge for a single conflicting file.
fn try_auto_merge_conflict_blob(
    view: &RepoView,
    odb: &LooseOdb,
    conflict_and_label: (&ConflictEntry, &str),
) -> Option<Oid> {
    let (conflict, target_label) = conflict_and_label;
    let (ours_oid, theirs_oid) = (conflict.ours_oid?, conflict.theirs_oid?);
    let base_payload = conflict
        .base_oid
        .and_then(|oid| view.blob_payload(&oid).ok())
        .unwrap_or_default();
    let ours_payload = view.blob_payload(&ours_oid).unwrap_or_default();
    let theirs_payload = view.blob_payload(&theirs_oid).unwrap_or_default();

    let merge_res = TextThreeWayMerge::merge(
        &base_payload,
        &ours_payload,
        &theirs_payload,
        "HEAD",
        target_label,
    );
    if merge_res.is_clean {
        return odb.write_object(OBJ_BLOB, &merge_res.content).ok();
    }

    let block_res = BlockThreeWayMerge::merge(
        &base_payload,
        &ours_payload,
        &theirs_payload,
        "HEAD",
        target_label,
    );
    if block_res.is_clean {
        return odb.write_object(OBJ_BLOB, &block_res.content).ok();
    }
    None
}
/// Audits changed or added blobs in `merged` for conflict markers, secret leaks, and shell taint
/// without re-scanning untouched files carried unchanged from `ours`.
pub(super) fn verify_clean_merge_blobs(
    view: &RepoView,
    ours: &BTreeMap<String, TreeEntry>,
    merged: &BTreeMap<String, Oid>,
) -> Result<(), String> {
    for (path, oid) in merged {
        if ours.get(path).is_some_and(|entry| entry.oid == *oid) {
            continue;
        }
        if let Some(reason) = check_single_merge_blob(view, path, oid) {
            return Err(reason);
        }
    }
    Ok(())
}

/// Inspects one changed merge blob payload outside loop bodies to satisfy FGT-PRF-001.
fn check_single_merge_blob(view: &RepoView, path: &str, oid: &Oid) -> Option<String> {
    const MAX_MERGE_AUDIT_BLOB_BYTES: u64 = 2 * 1024 * 1024;
    let is_text_or_code = FileTaxonomyPolicy::default()
        .classify_path(path, false)
        .kind
        != FileArtifactKind::InvalidOther
        || path.ends_with(".env")
        || path.ends_with(".json")
        || path.ends_with(".toml")
        || path.ends_with(".yaml")
        || path.ends_with(".yml");
    match view.object_size(oid) {
        Ok(Some(len)) if len > MAX_MERGE_AUDIT_BLOB_BYTES => {
            if is_text_or_code {
                return Some(format!(
                    "merge security audit rejected oversized text blob '{path}' ({len} bytes > {MAX_MERGE_AUDIT_BLOB_BYTES})"
                ));
            }
            return None;
        }
        Err(err) => {
            return Some(format!(
                "merge security audit failed sizing '{path}' ({}): {err}",
                oid.to_hex()
            ));
        }
        _ => {}
    }
    let (kind, payload_arc) = match view.object_shared(oid) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            return Some(format!(
                "merge security audit missing blob '{path}' ({})",
                oid.to_hex()
            ));
        }
        Err(err) => {
            return Some(format!(
                "merge security audit failed reading '{path}' ({}): {err}",
                oid.to_hex()
            ));
        }
    };
    let payload = payload_arc.as_ref();
    if kind != ObjectKind::Blob || payload.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    if let Err(err) = ConflictGuard::assert_clean_content(path, payload) {
        return Some(format!("merge conflict/hygiene failure on '{path}': {err}"));
    }
    if !is_test_or_fixture_path(path) {
        let Ok(text) = std::str::from_utf8(payload) else {
            if is_text_or_code {
                return Some(format!(
                    "merge security audit rejected invalid UTF-8 in text file '{path}'"
                ));
            }
            return None;
        };
        if let Some((line, reason)) = scan_content_secrets(text).into_iter().next() {
            return Some(format!("[HC-SECRET] {path}:{line} {reason}"));
        }
        if let Some((line, rule_id, msg)) = scan_destructive_taint(path, text).into_iter().next() {
            return Some(format!("[{rule_id}] {path}:{line} {msg}"));
        }
    }
    None
}

#[cold]
pub(super) fn reject_merge_stage_err(path: &str, stage_err: &dyn std::fmt::Display) -> ! {
    reject(CliTag::ERROR, format!("cannot stage '{path}': {stage_err}"))
}
