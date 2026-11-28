//! Module: taxis_cmd::checkout_refs — Checkout Reference & Container Sync Helpers
//! File Path: src/bin/taxis_cmd/checkout_refs.rs
//! Architecture Role: Implements HEAD/branch reference updates with `reference-transaction` hooks,
//!   predecessor compatibility cell-ref routing, `repo.txc` container synchronization, path-level blob
//!   restoration, and Git-compatible checkout verdict reporting.
//! Dependencies & Triggers: Consumed by `taxis_cmd::checkout`, `taxis_cmd::merge`, and `taxis_cmd::reset`.
//! Responsibilities: Atomically update disk refs and native containers while honoring hook vetoes.
//! Exit Semantics & Design Rationale: Fails closed and invokes `aborted` reference-transaction
//!   hooks on any veto or write failure before reporting diagnostics to stderr.

use std::path::Path;

use fg_core::models::Oid;
use fg_index::IndexEntry;
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, RefStore};

use super::checkout::CheckoutOptions;
use super::common::{fail_io, reject};
use super::container_transaction::{commit_checkout_txn, CheckoutPatch};
use super::native_index::StagingIndex;
use super::repo_view_locate::is_linked_worktree;
use super::switch::record_prev_head;
use super::workflow_state::has_native_container;

pub(crate) fn compat_cell_ref_for_branch(git_dir: &Path, branch: &str) -> Option<String> {
    if branch.starts_with("refs/") || branch.starts_with("cell/") || branch == "integration" {
        return None;
    }
    let floor = fg_gate::BranchGovernanceFloor::resolve(git_dir);
    if floor.tier == fg_core::models::BranchEnforcementTier::Strict
        || floor.spec.is_allowed_facade(branch)
    {
        return None;
    }
    Some(format!(
        "refs/fractal/cell/{}/{branch}",
        fg_core::constants::policy::DEFAULT_CELL_ID
    ))
}

/// Builds a [`CheckoutPatch`] and stores any resolved compatibility cell reference in `compat_slot`.
pub(crate) fn build_checkout_patch<'a>(
    git_dir: &Path,
    target_commit: Oid,
    branch_name: Option<&'a str>,
    index_entries: Option<&'a [IndexEntry]>,
    compat_slot: &'a mut Option<String>,
) -> CheckoutPatch<'a> {
    *compat_slot = branch_name.and_then(|b| compat_cell_ref_for_branch(git_dir, b));
    CheckoutPatch {
        compat_cell_ref: compat_slot.as_deref(),
        target_commit,
        branch_name,
        index_entries,
        linked_worktree: is_linked_worktree(git_dir),
    }
}

/// Writes the branch reference and HEAD through the ref store, returning the first failure.
fn write_references(
    ref_store: &DiskRefStore,
    target_commit: Oid,
    branch_name: Option<&str>,
) -> Option<String> {
    match branch_name {
        Some(branch) => {
            let reference = if branch.starts_with("refs/") {
                branch.to_string()
            } else {
                format!("refs/heads/{branch}")
            };
            let cell_ref = compat_cell_ref_for_branch(ref_store.git_dir(), branch);
            let head_ref_exists = ref_store.get_ref(&reference).ok().flatten().is_some();
            let cell_ref_exists = cell_ref
                .as_deref()
                .and_then(|c| ref_store.get_ref(c).ok().flatten())
                .is_some();

            if !head_ref_exists && cell_ref_exists {
                if let Some(ref c_ref) = cell_ref {
                    if let Err(err) = ref_store.update_ref(c_ref, &target_commit, None) {
                        return Some(format!("update cell reference '{c_ref}': {err}"));
                    }
                }
            } else {
                if let Err(err) = ref_store.update_ref(&reference, &target_commit, None) {
                    return Some(format!("update branch reference '{reference}': {err}"));
                }
                if cell_ref_exists {
                    if let Some(ref c_ref) = cell_ref {
                        let _ = ref_store.update_ref(c_ref, &target_commit, None);
                    }
                }
            }
            if let Err(err) = ref_store.update_head_symbolic(&reference) {
                return Some(format!("update symbolic HEAD '{reference}': {err}"));
            }
        }
        None => {
            if let Err(err) = ref_store.update_head_detached(&target_commit) {
                return Some(format!("update detached HEAD: {err}"));
            }
        }
    }
    None
}

/// Updates HEAD and branch references atomically.
pub(super) fn write_references_with_hooks(
    git_dir: &Path,
    _work_root: &Path,
    target_commit: Oid,
    branch_name: Option<&str>,
) {
    if has_native_container(git_dir) {
        let mut compat_cell = None;
        let patch =
            build_checkout_patch(git_dir, target_commit, branch_name, None, &mut compat_cell);
        if let Err(err) = commit_checkout_txn(git_dir, &patch) {
            reject(CliTag::ERROR, err);
        }
        return;
    }
    let ref_store = DiskRefStore::new(git_dir);
    record_prev_head(git_dir, &ref_store, branch_name, Some(target_commit));
    if let Some(detail) = write_references(&ref_store, target_commit, branch_name) {
        reject(CliTag::ERROR, detail);
    }
}

/// Atomically updates `WKFL.prev_head`, `REFS`, `HEAD`, and `INDX` (or linked `HEAD`/`index.txi`/`workflow.txw`).
pub(super) fn sync_container_index_and_refs(
    git_dir: &Path,
    entries: &[IndexEntry],
    target_commit: Oid,
    branch_name: Option<&str>,
) {
    if has_native_container(git_dir) {
        let mut compat_cell = None;
        let patch = build_checkout_patch(
            git_dir,
            target_commit,
            branch_name,
            Some(entries),
            &mut compat_cell,
        );
        if let Err(err) = commit_checkout_txn(git_dir, &patch) {
            fail_io(
                format!("write checkout state in '{}'", git_dir.display()),
                err,
            );
        }
        return;
    }
    let ref_store = DiskRefStore::new(git_dir);
    record_prev_head(git_dir, &ref_store, branch_name, Some(target_commit));
    if let Some(detail) = write_references(&ref_store, target_commit, branch_name) {
        reject(CliTag::ERROR, detail);
    }
    if fg_native::container_path(git_dir).is_file() {
        if let Err(err) = StagingIndex::save_atomic(git_dir, entries) {
            fail_io(
                format!("write staging index in '{}'", git_dir.display()),
                err,
            );
        }
    }
}

pub(crate) fn update_references(
    git_dir: &Path,
    work_root: &Path,
    target_commit: Oid,
    branch_name: Option<&str>,
) {
    write_references_with_hooks(git_dir, work_root, target_commit, branch_name);
}

/// Prints the confirmation Git writes to stderr after a successful checkout.
pub(super) fn print_checkout_verdict(
    opts: &CheckoutOptions,
    target_commit: Oid,
    branch_name: Option<&str>,
    subject: Option<&str>,
) {
    match branch_name {
        Some(branch) if opts.was_reset => {
            eprintln!("Switched to and reset branch '{branch}'");
        }
        Some(branch) if opts.new_branch.is_some() => {
            eprintln!("Switched to a new branch '{branch}'");
        }
        Some(branch) => eprintln!("Switched to branch '{branch}'"),
        None => {
            let short = &target_commit.to_hex()[..7];
            match subject {
                Some(subject) => eprintln!("HEAD is now at {short} {subject}"),
                None => eprintln!("HEAD is now at {short}"),
            }
        }
    }
}
