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
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::refs::RefRecord;
use fg_native::RepoDocument;
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, RefStore};

use super::checkout::{build_native_index_section, CheckoutOptions};
use super::common::reject;
use super::switch::record_prev_head;

fn legacy_compat_cell_ref(git_dir: &Path, branch: &str) -> Option<String> {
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
            let cell_ref = legacy_compat_cell_ref(ref_store.git_dir(), branch);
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

/// Updates HEAD and branch references on disk under `reference-transaction` hooks.
pub(super) fn write_references_with_hooks(
    git_dir: &Path,
    work_root: &Path,
    target_commit: Oid,
    branch_name: Option<&str>,
) {
    let ref_store = DiskRefStore::new(git_dir);
    record_prev_head(git_dir, &ref_store, branch_name, Some(target_commit));
    let hook_runner = super::git_hooks::discover(git_dir, work_root);
    let previous_head = ref_store.get_ref("HEAD").ok().flatten();
    let branch_update = branch_name.map(|branch| {
        let reference = if branch.starts_with("refs/") {
            branch.to_string()
        } else {
            format!("refs/heads/{branch}")
        };
        let previous = ref_store.get_ref(&reference).ok().flatten();
        super::git_hooks::ReferenceUpdate {
            previous,
            next: target_commit.to_hex(),
            name: reference,
        }
    });
    let head_next = branch_update
        .as_ref()
        .map(|update| format!("ref: {}", update.name))
        .unwrap_or_else(|| target_commit.to_hex());
    let head_update = [super::git_hooks::ReferenceUpdate {
        previous: previous_head,
        next: head_next,
        name: "HEAD".to_string(),
    }];
    let prepared_updates = branch_update
        .clone()
        .map(|update| vec![update])
        .unwrap_or_else(|| head_update.to_vec());

    if !super::git_hooks::run_reference_transaction(&hook_runner, "preparing", &head_update) {
        let _ = super::git_hooks::run_reference_transaction(&hook_runner, "aborted", &head_update);
        reject(
            CliTag::ERROR,
            "reference-transaction hook rejected the reference update",
        );
    }
    if !super::git_hooks::run_reference_transaction(&hook_runner, "prepared", &prepared_updates) {
        let _ =
            super::git_hooks::run_reference_transaction(&hook_runner, "aborted", &prepared_updates);
        reject(
            CliTag::ERROR,
            "reference-transaction hook rejected the reference update",
        );
    }

    let write_error = write_references(&ref_store, target_commit, branch_name);
    if let Some(detail) = write_error {
        let _ =
            super::git_hooks::run_reference_transaction(&hook_runner, "aborted", &prepared_updates);
        reject(CliTag::ERROR, detail);
    }
    let _ =
        super::git_hooks::run_reference_transaction(&hook_runner, "committed", &prepared_updates);
}

fn apply_container_refs(
    doc: &mut RepoDocument,
    git_dir: &Path,
    target_commit: Oid,
    branch_name: Option<&str>,
) {
    if let Some(branch) = branch_name {
        let target_ref = if branch.starts_with("refs/") {
            branch.to_string()
        } else {
            format!("refs/heads/{branch}")
        };
        let cell_ref = legacy_compat_cell_ref(git_dir, branch);
        let head_in_doc = doc.refs.get(&target_ref).is_some();
        let cell_in_doc = cell_ref.as_deref().and_then(|c| doc.refs.get(c)).is_some();

        if !head_in_doc && cell_in_doc {
            if let Some(c_ref) = cell_ref {
                let _ = doc.refs.upsert(RefRecord {
                    name: c_ref,
                    oid: target_commit,
                    peeled: None,
                });
            }
        } else {
            let _ = doc.refs.upsert(RefRecord {
                name: target_ref.clone(),
                oid: target_commit,
                peeled: None,
            });
            if cell_in_doc {
                if let Some(c_ref) = cell_ref {
                    let _ = doc.refs.upsert(RefRecord {
                        name: c_ref,
                        oid: target_commit,
                        peeled: None,
                    });
                }
            }
        }
        doc.head = NativeHeadState::Symbolic { target: target_ref };
    } else {
        doc.head = NativeHeadState::Detached { oid: target_commit };
    }
}

pub(super) fn sync_container_index_and_refs(
    git_dir: &Path,
    entries: &[IndexEntry],
    target_commit: Oid,
    branch_name: Option<&str>,
) {
    let container_path = fg_native::container_path(git_dir);
    if container_path.is_file() {
        if let Ok(mut doc) = RepoDocument::load(&container_path) {
            doc.indx = build_native_index_section(entries);
            apply_container_refs(&mut doc, git_dir, target_commit, branch_name);
            let _ = doc.save_atomic(&container_path);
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

    let container_path = fg_native::container_path(git_dir);
    if container_path.is_file() {
        if let Ok(mut doc) = RepoDocument::load(&container_path) {
            apply_container_refs(&mut doc, git_dir, target_commit, branch_name);
            let _ = doc.save_atomic(&container_path);
        }
    }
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
