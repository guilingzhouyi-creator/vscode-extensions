//! Module: taxis_cmd::container_txn — Single-Lock TAXC Container Transaction Helpers
//! File Path: src/bin/taxis_cmd/container_transaction.rs
//! Architecture Role: Collapses multi-section container updates (`HEAD`, `REFS`, `INDX`, `CONF`,
//!   `OPLG`, `WKFL`) into single-lock `RepoDocument::mutate_sections_atomic` transactions with
//!   zero disk write on no-op/error outcomes and exact `ophead` metadata tracking for `taxis undo`.
//! Dependencies & Triggers: Consumed by `checkout_refs`, `commit`, `commit_ops`, `merge`,
//!   `merge_finish`, `cherry_pick`, `cherry_pick_state`, `rebase`, `rebase_state`, `reset`,
//!   `stash`, `stash_stack`, `switch`, `operation`, and `undo`.
//! Responsibilities: Atomic multi-section writes, OPLG/ophead recording, checkout/commit/stash txns.
//! Exit Semantics & Design Rationale: Propagates `Result<R, String>` cleanly without touching disk
//!   if validation fails inside a transaction.

use std::collections::BTreeMap;
use std::path::Path;

use fg_core::models::{current_unix_seconds, Oid};
use fg_index::IndexEntry;
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::indx::IndxSection;
use fg_native::sections::refs::{RefRecord, RefsSection};
use fg_native::{MutationOutcome, RepoDocument, SectionTxn};
use fg_topology::DiskRefStore;
use fg_topology::{OperationGraph, RepoViewSnapshot};

use super::native_index::StagingIndex;
use super::workflow_state::{
    clear_merge_and_transplant_wkfl, mutate_wkfl_section, prev_head_from_disk,
    prev_head_from_native,
};

/// Internal `CONF` section recording `HEAD` symbolic/detached mode per operation ID.
pub(crate) const OPHEAD_CONF_SECTION: &str = "ophead";

fn txn_err<E: std::fmt::Display>(ctx: &str, err: E) -> String {
    format!("{ctx}: {err}")
}

fn upsert_ref(refs: &mut RefsSection, name: String, oid: Oid) -> Result<(), String> {
    refs.upsert(RefRecord {
        name,
        oid,
        peeled: None,
    })
    .map_err(|err| txn_err("upsert ref", err))
}

/// Runs a single-lock `RepoDocument::mutate_sections_atomic` transaction mapping errors to `String`.
pub(crate) fn run_container_txn<R, F>(git_dir: &Path, mutate: F) -> Result<R, String>
where
    F: FnOnce(&mut SectionTxn<'_>) -> fg_native::NativeResult<MutationOutcome<Result<R, String>>>,
{
    let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
    let container = fg_native::container_path(&common_dir);
    RepoDocument::mutate_sections_atomic(&container, mutate)
        .map_err(|err| format!("container transaction '{}': {err}", container.display()))?
}

/// Records an operation into `OPLG` and its exact `HEAD` symbolic/detached mode into `CONF`.
pub(crate) fn record_op_in_txn(
    txn: &mut SectionTxn<'_>,
    head_oid: Oid,
    actor: &str,
    command: &str,
    description: String,
) -> Result<Oid, String> {
    let head_mode = match txn.head().map_err(|e| txn_err("read HEAD", e))? {
        NativeHeadState::Symbolic { target } => format!("sym:{target}"),
        NativeHeadState::Detached { .. } => "detached".to_owned(),
    };
    let branches: BTreeMap<String, Oid> = txn
        .refs()
        .map_err(|e| txn_err("read REFS", e))?
        .records()
        .iter()
        .filter(|rec| rec.name.starts_with("refs/"))
        .map(|rec| (rec.name.clone(), rec.oid))
        .collect();
    let ts_ms = current_unix_seconds().saturating_mul(1000);
    let mut graph =
        OperationGraph::from_oplog_section(txn.oplog().map_err(|e| txn_err("read OPLG", e))?, None);
    let view = RepoViewSnapshot {
        head_oid: Some(head_oid),
        branches,
        staged_promotions: Vec::new(),
        timestamp_ms: ts_ms,
    };
    let op_id = graph
        .record_operation_in_memory(view, actor, command, description, ts_ms)
        .map_err(|e| txn_err("record operation", e))?;
    *txn.oplog_mut().map_err(|e| txn_err("write OPLG", e))? = graph
        .to_oplog_section()
        .map_err(|e| txn_err("encode OPLG", e))?;
    txn.conf_mut()
        .map_err(|e| txn_err("write CONF ophead", e))?
        .set(OPHEAD_CONF_SECTION, None, &op_id.to_hex(), head_mode)
        .map_err(|e| txn_err("set ophead entry", e))?;
    Ok(op_id)
}

/// Normalized checkout/reset/merge/rebase state patch applied across `REFS` and worktree state.
pub(crate) struct CheckoutPatch<'a> {
    pub(crate) compat_cell_ref: Option<&'a str>,
    pub(crate) target_commit: Oid,
    pub(crate) branch_name: Option<&'a str>,
    pub(crate) index_entries: Option<&'a [IndexEntry]>,
    pub(crate) linked_worktree: bool,
}

fn normalize_branch_ref(branch: &str) -> String {
    if branch.starts_with("refs/") {
        branch.to_owned()
    } else {
        format!("refs/heads/{branch}")
    }
}

/// Updates shared `REFS`, and updates primary `WKFL.prev_head`, `HEAD`, and `INDX` when `!patch.linked_worktree`.
pub(crate) fn apply_checkout_in_txn(
    txn: &mut SectionTxn<'_>,
    patch: &CheckoutPatch<'_>,
) -> Result<(), String> {
    if !patch.linked_worktree {
        if let Some(prev) = prev_head_from_native(
            txn.head().map_err(|e| txn_err("read HEAD", e))?,
            patch.branch_name,
            Some(patch.target_commit),
        ) {
            txn.wkfl_mut()
                .map_err(|e| txn_err("write WKFL prev_head", e))?
                .prev_head = Some(prev);
        }
    }

    match patch.branch_name {
        Some(branch) => {
            let reference = normalize_branch_ref(branch);
            let (head_exists, cell_exists) = {
                let refs = txn.refs().map_err(|e| txn_err("read REFS", e))?;
                (
                    refs.get(&reference).is_some(),
                    patch
                        .compat_cell_ref
                        .is_some_and(|cell| refs.get(cell).is_some()),
                )
            };
            let refs_mut = txn.refs_mut().map_err(|e| txn_err("write REFS", e))?;
            if !head_exists && cell_exists {
                if let Some(cell) = patch.compat_cell_ref {
                    upsert_ref(refs_mut, cell.to_owned(), patch.target_commit)?;
                }
            } else {
                upsert_ref(refs_mut, reference.clone(), patch.target_commit)?;
                if cell_exists {
                    if let Some(cell) = patch.compat_cell_ref {
                        let _ = upsert_ref(refs_mut, cell.to_owned(), patch.target_commit);
                    }
                }
            }
            if !patch.linked_worktree {
                *txn.head_mut().map_err(|e| txn_err("write HEAD", e))? =
                    NativeHeadState::Symbolic { target: reference };
            }
        }
        None => {
            if !patch.linked_worktree {
                *txn.head_mut().map_err(|e| txn_err("write HEAD", e))? =
                    NativeHeadState::Detached {
                        oid: patch.target_commit,
                    };
            }
        }
    }

    if !patch.linked_worktree {
        if let Some(entries) = patch.index_entries {
            *txn.indx_mut().map_err(|e| txn_err("write INDX", e))? =
                StagingIndex::to_native_section(entries).map_err(|e| txn_err("encode INDX", e))?;
        }
    }
    Ok(())
}

/// Persists isolated `workflow.txw` (`prev_head`), `<git_dir>/HEAD`, and `<git_dir>/index.txi` for linked worktrees.
pub(crate) fn sync_linked_checkout_state(
    git_dir: &Path,
    patch: &CheckoutPatch<'_>,
) -> Result<(), String> {
    if !patch.linked_worktree {
        return Ok(());
    }
    let ref_store = DiskRefStore::new(git_dir);
    if let Ok(current_head) = ref_store.head() {
        if let Some(prev) =
            prev_head_from_disk(&current_head, patch.branch_name, Some(patch.target_commit))
        {
            mutate_wkfl_section(git_dir, |wkfl| {
                let changed = wkfl.prev_head.as_deref() != Some(prev.as_str());
                if changed {
                    wkfl.prev_head = Some(prev);
                }
                changed
            })?;
        }
    }

    match patch.branch_name {
        Some(branch) => {
            let reference = normalize_branch_ref(branch);
            ref_store
                .update_head_symbolic(&reference)
                .map_err(|e| txn_err("update linked symbolic HEAD", e))?;
        }
        None => {
            ref_store
                .update_head_detached(&patch.target_commit)
                .map_err(|e| txn_err("update linked detached HEAD", e))?;
        }
    }

    if let Some(entries) = patch.index_entries {
        StagingIndex::save_atomic(git_dir, entries)
            .map_err(|e| txn_err("write linked staging index", e))?;
    }
    Ok(())
}

/// Executes an atomic checkout/switch container update plus linked-worktree `HEAD`/`index.txi`/`workflow.txw` sync.
pub(crate) fn commit_checkout_txn(git_dir: &Path, patch: &CheckoutPatch<'_>) -> Result<(), String> {
    if !(patch.linked_worktree && patch.branch_name.is_none()) {
        run_container_txn(git_dir, |txn| {
            let outcome = apply_checkout_in_txn(txn, patch);
            Ok(match outcome {
                Ok(()) => MutationOutcome::Commit(Ok(())),
                Err(detail) => MutationOutcome::Unchanged(Err(detail)),
            })
        })?;
    }
    sync_linked_checkout_state(git_dir, patch)
}

/// Parameters for finalizing a commit transaction across `REFS`, `HEAD`, `INDX`, `WKFL`, `OPLG`, `CONF`.
pub(crate) struct CommitContainerPatch<'a> {
    pub(crate) target_ref: &'a str,
    pub(crate) commit_oid: Oid,
    pub(crate) active_head_sync: Option<&'a str>,
    pub(crate) detached_head: bool,
    pub(crate) linked_worktree: bool,
    pub(crate) bypass_audit_ref: Option<(&'a str, Oid)>,
    pub(crate) replacement_indx: Option<IndxSection>,
    pub(crate) actor: &'a str,
    pub(crate) description: String,
}

/// Finalizes all native container sections for a commit inside one `SectionTxn`.
pub(crate) fn apply_commit_in_txn(
    txn: &mut SectionTxn<'_>,
    patch: CommitContainerPatch<'_>,
) -> Result<(), String> {
    let refs_mut = txn.refs_mut().map_err(|e| txn_err("write REFS", e))?;
    if !patch.detached_head {
        upsert_ref(refs_mut, patch.target_ref.to_owned(), patch.commit_oid)?;
        if let Some(head_ref) = patch.active_head_sync {
            upsert_ref(refs_mut, head_ref.to_owned(), patch.commit_oid)?;
        }
    }
    if let Some((audit_ref, receipt_oid)) = patch.bypass_audit_ref {
        if refs_mut.get(audit_ref).is_some() {
            return Err(format!(
                "commit bypass audit ref '{audit_ref}' already exists"
            ));
        }
        upsert_ref(refs_mut, audit_ref.to_owned(), receipt_oid)?;
    }

    if !patch.linked_worktree
        && (patch.detached_head || matches!(txn.head(), Ok(NativeHeadState::Detached { .. })))
    {
        *txn.head_mut().map_err(|e| txn_err("write HEAD", e))? = NativeHeadState::Detached {
            oid: patch.commit_oid,
        };
    }
    if let Some(indx) = patch.replacement_indx {
        *txn.indx_mut().map_err(|e| txn_err("write INDX", e))? = indx;
    }

    if !patch.linked_worktree {
        let needs_wkfl_clear = {
            let wkfl = txn.wkfl().map_err(|e| txn_err("read WKFL", e))?;
            !wkfl.merge_heads.is_empty()
                || wkfl.merge_msg.is_some()
                || wkfl.cherry_pick_head.is_some()
                || wkfl.revert_head.is_some()
        };
        if needs_wkfl_clear {
            clear_merge_and_transplant_wkfl(txn.wkfl_mut().map_err(|e| txn_err("write WKFL", e))?);
        }
    }

    record_op_in_txn(
        txn,
        patch.commit_oid,
        patch.actor,
        "commit",
        patch.description,
    )?;
    Ok(())
}
