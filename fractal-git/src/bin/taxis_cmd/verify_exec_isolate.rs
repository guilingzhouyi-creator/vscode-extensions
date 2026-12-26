//! Module: taxis_cmd::verify_exec_isolate — Verify Failure Quarantine & Rollback
//! File Path: src/bin/taxis_cmd/verify_exec_isolate.rs
//! Architecture Role: Handles `--quarantine-on-fail` isolation and `--rollback-on-fail` cleanup
//!   when `taxis verify --exec` fails, honoring blackboard lease containment and symlink checks.
//! Dependencies & Triggers: Invoked exclusively by `super::verify_exec`.
//! Responsibilities: Quarantine dirty workspace entries cleanly and restore tracked files.
//! Exit Semantics & Design Rationale: Separates worktree recovery from command execution.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-QRN-001`: Pre-Review Zone quarantine isolation and Bayesian credit circuit-breaker guard

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use fg_core::models::current_unix_seconds;
use fg_index::quarantine::{default_quarantine_dir, IsolateMutationRequest, QuarantineRegistry};
use fg_index::IndexEntry;
use fractal_git::Oid;

use super::checkout::load_index_entries;
use super::common::{fail_io, CliContext};
use super::repo_view::RepoView;
use super::status::collect_status_with_untracked;

struct IsolateContext<'a> {
    view: &'a RepoView,
    work_root: &'a Path,
    q_dir: &'a Path,
    index_map: &'a BTreeMap<String, IndexEntry>,
    reason: &'a str,
    now_secs: u64,
}

fn is_internal_vcs_path(rel_path: &str) -> bool {
    rel_path.split(['/', '\\']).next().is_some_and(|head| {
        let trimmed = head.trim_end_matches('.');
        trimmed.eq_ignore_ascii_case(".git") || trimmed.eq_ignore_ascii_case(".taxis")
    })
}

pub(super) fn quarantine_dirty_workspace(
    ctx: &CliContext,
    work_root: &Path,
    cmd_str: &str,
) -> Vec<String> {
    let dummy = CliContext {
        git_dir: ctx.git_dir.clone(),
        json_mode: false,
        args: Vec::new(),
    };
    let Ok(view) = RepoView::open(&dummy) else {
        return Vec::new();
    };
    let entries = collect_status_with_untracked(&view, true).unwrap_or_default();
    let target_paths: Vec<&str> = entries
        .iter()
        .map(|e| e.path.as_str())
        .filter(|path| !is_internal_vcs_path(path))
        .collect();
    super::blackboard::assert_blackboard_paths_permitted(&ctx.git_dir, &target_paths);

    let q_dir = default_quarantine_dir(&ctx.git_dir);
    let now_secs = u64::try_from(current_unix_seconds()).unwrap_or(0);
    let index_map = load_index_entries(&ctx.git_dir);
    let reason = format!("verify --exec failure: {cmd_str}");
    let iso_ctx = IsolateContext {
        view: &view,
        work_root,
        q_dir: &q_dir,
        index_map: &index_map,
        reason: &reason,
        now_secs,
    };

    target_paths
        .into_iter()
        .enumerate()
        .filter_map(|(idx, rel_path)| isolate_and_revert_one(&iso_ctx, rel_path, idx as u64))
        .collect()
}

fn isolate_and_revert_one(iso: &IsolateContext<'_>, rel_path: &str, nonce: u64) -> Option<String> {
    let full = fg_core::safe_join(iso.work_root, rel_path).ok()?;
    if fs::symlink_metadata(&full).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return None;
    }
    let content = fs::read_to_string(&full).ok()?;
    let rec = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: iso.q_dir,
        project_id: "verify-exec",
        agent_id: "taxis-verify",
        rel_path,
        file_uid: None,
        patch_or_content: &content,
        reason: iso.reason,
        current_time: iso.now_secs,
        nonce: nonce ^ 0x51A7,
    })
    .ok()?;
    restore_or_remove_worktree_file(iso.view, &full, iso.index_map.get(rel_path).map(|e| e.oid));
    Some(rec.quarantine_id)
}

fn restore_or_remove_worktree_file(view: &RepoView, full_path: &Path, index_oid: Option<Oid>) {
    if let Some(oid) = index_oid {
        if let Ok(blob) = view.blob_payload(&oid) {
            if let Err(err) = fg_core::write_file_atomic(full_path, &blob, true) {
                fail_io("restore quarantined file", err);
            }
            return;
        }
    }
    if full_path.is_file() {
        let _ = fs::remove_file(full_path);
    }
}

pub(super) fn try_rollback_tracked_dirty(ctx: &CliContext, work_root: &Path) -> bool {
    let dummy = CliContext {
        git_dir: ctx.git_dir.clone(),
        json_mode: false,
        args: Vec::new(),
    };
    let Ok(view) = RepoView::open(&dummy) else {
        return false;
    };
    let index_map = load_index_entries(&ctx.git_dir);
    let dirty = collect_status_with_untracked(&view, false).unwrap_or_default();
    let rollback_paths: Vec<&str> = dirty
        .iter()
        .map(|entry| entry.path.as_str())
        .filter(|path| !is_internal_vcs_path(path) && index_map.contains_key(*path))
        .collect();
    super::blackboard::assert_blackboard_paths_permitted(&ctx.git_dir, &rollback_paths);

    let mut restored_any = false;
    for path in rollback_paths {
        let Ok(full_path) = fg_core::safe_join(work_root, path) else {
            continue;
        };
        if fs::symlink_metadata(&full_path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            continue;
        }
        if let Some(idx_entry) = index_map.get(path) {
            restore_or_remove_worktree_file(&view, &full_path, Some(idx_entry.oid));
            restored_any = true;
        }
    }
    restored_any
}
