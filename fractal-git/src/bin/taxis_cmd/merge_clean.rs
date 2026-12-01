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
use fg_core::models::{
    EnforcementTier, FileArtifactKind, FileMode, FileTaxonomyPolicy, GitSignature, ObjectKind, Oid,
};
use fg_core::traits::OdbStore;
use fg_gate::audit_engine::rule_registry::is_test_or_fixture_path;
use fg_gate::audit_engine::{scan_content_secrets, scan_destructive_taint};
use fg_gate::ConflictGuard;
use fg_index::InMemoryIndexTree;
use fg_object::GitCommit;
use fg_storage::commit_materializer::{persist_commit_object, persist_index_tree};
use fg_storage::LooseOdb;
use fractal_git::constants::cli::CliTag;

use super::super::checkout::{
    load_index_entries, materialize_files_preserving, preflight_worktree_paths, remove_stale_files,
};
use super::super::checkout_refs::build_checkout_patch;
use super::super::common::{fail_io, print_json, reject, CliContext};
use super::super::container_transaction::{
    apply_checkout_in_txn, record_op_in_txn, run_container_txn, sync_linked_checkout_state,
};
use super::super::merge_lineage::{
    maybe_reclaim_merged_source, record_merge_lineage, MergeLineageContext,
};
use super::super::repo_view::RepoView;
use super::super::tree_view::TreeEntry;
use super::super::workflow_state::{clear_merge_and_transplant_wkfl, mutate_wkfl_section};
use super::{collect_tree_changed_paths, compute_carried_and_check_blackboard, MergeOptions};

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

/// Context parameter object for completing a clean merge.
pub(super) struct CleanMergeContext<'a> {
    pub(super) view: &'a RepoView,
    pub(super) opts: &'a MergeOptions,
    pub(super) ours_files: &'a BTreeMap<String, TreeEntry>,
    pub(super) theirs_files: &'a BTreeMap<String, TreeEntry>,
    pub(super) ours_commit: Oid,
    pub(super) theirs_commit: Oid,
    pub(super) branch_name: Option<&'a str>,
    pub(super) ctx: &'a CliContext,
}

/// Completes a clean merge: synthesizes trees and creates 2-parent merge commit.
pub(super) fn finish_clean_merge(
    m_ctx: &CleanMergeContext<'_>,
    merged_tree: &BTreeMap<String, Oid>,
) {
    let mut in_mem_index = InMemoryIndexTree::new();
    let mut new_files = BTreeMap::new();

    for (path, oid) in merged_tree {
        let mode = m_ctx
            .theirs_files
            .get(path)
            .or_else(|| m_ctx.ours_files.get(path))
            .map(|e| e.mode)
            .unwrap_or(FileMode::RegularFile);

        if let Err(stage_err) = in_mem_index.stage_oid(path, mode, *oid) {
            reject_merge_stage_err(path, &stage_err);
        }
        new_files.insert(path.clone(), TreeEntry { mode, oid: *oid });
    }

    let odb = LooseOdb::new(m_ctx.view.git_dir());
    let merged_root_tree = persist_index_tree(&in_mem_index, &odb)
        .unwrap_or_else(|err| fail_io("persist merged tree", err));

    let default_msg = format!("Merge branch '{}'", m_ctx.opts.target);
    let user_authored = m_ctx.opts.message.is_some();
    let commit_msg = m_ctx.opts.message.as_deref().unwrap_or(&default_msg);
    // A merge produces two parents by construction, so the structural exemption always applies to
    // the generated subject. A user-supplied message is authored text and faces the full contract.
    let origin = if user_authored {
        fg_gate::commit_guard::rewrite::MessageOrigin::Authored
    } else {
        fg_gate::commit_guard::rewrite::MessageOrigin::Synthesized
    };
    let is_normal_mode = super::super::repo_mode::resolve_repo_mode(m_ctx.view.git_dir())
        .is_some_and(fg_core::models::RepoMode::is_normal);
    if !is_normal_mode {
        let merge_floor = fg_gate::PolicyFloor::resolve(m_ctx.view.git_dir());
        if let Err(health_err) = merge_floor.assert_healthy() {
            reject(CliTag::VERIFY_FAIL, health_err.to_string());
        }
        let merge_policy = fg_gate::policy_floor::preset_for_tier(merge_floor.tier);
        if merge_policy.enforcement_tier() == EnforcementTier::Strict {
            if let Err(reason) = verify_clean_merge_blobs(m_ctx.view, m_ctx.ours_files, merged_tree)
            {
                reject(CliTag::VERIFY_FAIL, reason);
            }
        }
        if let Err(guard_error) = fg_gate::commit_guard::rewrite::verify_rewrite_message(
            &merge_policy,
            &merge_floor,
            commit_msg,
            origin,
            None,
        ) {
            fg_core::diag_debug!("governance", "merge message rejected: {:?}", guard_error);
            let is_diag = fg_core::diagnostics::is_diagnostic_mode();
            let display_msg = guard_error.user_display(is_diag);
            if is_diag {
                reject(
                    CliTag::COMMIT_GOVERNANCE_FAIL,
                    format!("Merge message rejected:\n{display_msg}"),
                );
            } else {
                reject(
                    CliTag::ERROR,
                    format!("merge message rejected:\n{display_msg}"),
                );
            }
        }
    }
    let timestamp_sec = chrono::Utc::now().timestamp();
    let author = GitSignature::new("Taxis Operator", "operator@taxis.internal", timestamp_sec);

    let commit = GitCommit::new(
        merged_root_tree,
        vec![m_ctx.ours_commit, m_ctx.theirs_commit],
        author.clone(),
        author,
        commit_msg,
        None,
    );

    let commit_oid = persist_commit_object(&commit, &odb)
        .unwrap_or_else(|err| fail_io("persist merge commit", err));

    let carried =
        compute_carried_and_check_blackboard(m_ctx.view.git_dir(), m_ctx.ours_files, &new_files);
    if let Err(detail) =
        preflight_worktree_paths(m_ctx.view.work_root(), new_files.keys().map(String::as_str))
    {
        reject(CliTag::ERROR, detail);
    }
    remove_stale_files(m_ctx.view.work_root(), m_ctx.ours_files, &new_files);
    let existing_index = load_index_entries(m_ctx.view.git_dir());
    let index_entries =
        materialize_files_preserving(m_ctx.view, &new_files, &carried, &existing_index);
    let mut compat_cell = None;
    let checkout_patch = build_checkout_patch(
        m_ctx.view.git_dir(),
        commit_oid,
        m_ctx.branch_name,
        Some(&index_entries),
        &mut compat_cell,
    );
    let is_linked = checkout_patch.linked_worktree;
    let desc = format!("merge: {}", m_ctx.opts.target);
    if let Err(err) = run_container_txn(m_ctx.view.git_dir(), |txn| {
        let outcome = apply_checkout_in_txn(txn, &checkout_patch).and_then(|()| {
            if !is_linked {
                clear_merge_and_transplant_wkfl(
                    txn.wkfl_mut().map_err(|e| format!("write WKFL: {e}"))?,
                );
            }
            record_op_in_txn(txn, commit_oid, "operator", "merge", desc).map(|_| ())
        });
        Ok(match outcome {
            Ok(()) => fg_native::MutationOutcome::Commit(Ok(())),
            Err(detail) => fg_native::MutationOutcome::Unchanged(Err(detail)),
        })
    }) {
        fail_io("finalize clean merge", err);
    }
    if is_linked {
        if let Err(err) = sync_linked_checkout_state(m_ctx.view.git_dir(), &checkout_patch) {
            fail_io("sync linked clean merge state", err);
        }
        if let Err(err) = mutate_wkfl_section(m_ctx.view.git_dir(), clear_merge_and_transplant_wkfl)
        {
            fail_io("clear linked workflow state after clean merge", err);
        }
    }
    record_merge_lineage(
        m_ctx.view,
        &MergeLineageContext {
            source_raw: &m_ctx.opts.target,
            dest_branch: m_ctx.branch_name,
            merged_commit: commit_oid,
        },
    );
    if m_ctx.opts.reclaim {
        maybe_reclaim_merged_source(
            m_ctx.view,
            &MergeLineageContext {
                source_raw: &m_ctx.opts.target,
                dest_branch: m_ctx.branch_name,
                merged_commit: commit_oid,
            },
        );
    }
    let post_merge_paths = collect_tree_changed_paths(m_ctx.ours_files, &new_files);
    super::super::pipeline_hooks::dispatch_lifecycle_phase(
        m_ctx.view.git_dir(),
        m_ctx.view.work_root(),
        fg_core::models::HookPhase::PostMerge,
        m_ctx.branch_name.unwrap_or("HEAD"),
        &post_merge_paths,
        false,
    );

    if m_ctx.ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "merge",
            "status": "clean",
            "merge_commit": commit_oid.to_hex(),
            "target": m_ctx.opts.target,
        }));
    } else {
        println!(
            "Merge made by the 'ort' strategy.\n [{}] {}",
            &commit_oid.to_hex()[..8],
            commit_msg
        );
    }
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
fn reject_merge_stage_err(path: &str, stage_err: &dyn std::fmt::Display) -> ! {
    reject(CliTag::ERROR, format!("cannot stage '{path}': {stage_err}"))
}
