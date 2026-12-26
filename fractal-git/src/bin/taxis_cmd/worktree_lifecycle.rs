//! Module: taxis_cmd::worktree_lifecycle — Worktree Remove, Lock, Unlock & Safe Recursive Cleanup
//! File Path: src/bin/taxis_cmd/worktree_lifecycle.rs
//! Architecture Role: Implements `taxis worktree remove`, `taxis worktree lock`, and
//!   `taxis worktree unlock` atop atomic `WKTR` + `OPLG` transactions while preserving
//!   `GUARD-DESTR-001` Path Jail invariants and symlink-safe Windows read-only cleanup.
//! Dependencies & Triggers: Dispatched by `taxis_cmd::worktree`.
//! Responsibilities: Clear Windows read-only attributes without following symlinks, orchestrate
//!   worktree deletion/locking, remove `projections/<wt_id>`, and update `WKTR` + `OPLG`.

use std::path::Path;

use fg_core::models::Oid;
use fg_native::{MutationOutcome, SectionTxn};
use fractal_git::constants::cli::CliTag;

use super::common::{fail_io, print_json, reject, CliContext};
use super::container_transaction::{record_op_in_txn, run_container_txn};
use super::worktree_lifecycle_args::{parse_lock_args, parse_remove_args, parse_single_target};
use super::worktree_lifecycle_target::{
    assert_cwd_outside_target, assert_worktree_clean, reject_locked_removal,
    resolve_registered_target,
};
use super::worktree_projection::cleanup_linked_worktree_metadata;

struct LifecycleOp<'a> {
    command: &'a str,
    description: String,
}

/// Removes a directory or file tree safely on Windows NTFS by clearing read-only attributes
/// without following symlinks or directory junctions.
pub(crate) fn remove_tree_clearing_readonly(root: &Path) -> std::io::Result<()> {
    fg_storage::warm_slot_ring::remove_slot_tree_safe(root)
}

/// Dispatches `taxis worktree remove [-f | --force] <worktree>`.
pub fn handle_worktree_remove(ctx: &CliContext) {
    let parsed = parse_remove_args(&ctx.args[1..]);
    let resolved = resolve_registered_target(ctx, &parsed.target);
    assert_cwd_outside_target(&resolved.disk_path);

    if resolved.record.locked && parsed.force_count < 2 {
        reject_locked_removal(&resolved.record);
    }
    if parsed.force_count == 0 && resolved.disk_path.exists() {
        assert_worktree_clean(&resolved);
    }

    let target_rel = resolved.record.path.clone();
    let force_count = parsed.force_count;
    let was_locked = resolved.record.locked;
    let should_recycle = parsed.recycle.unwrap_or_else(|| {
        super::worktree_projection::is_auto_recycle_enabled(&resolved.common_dir)
    }) && resolved.record.mode != fg_native::WorktreeMode::Virtual;
    let recycle_bundle = if should_recycle && resolved.disk_path.is_dir() {
        let (manifest, base_oid) = super::worktree_projection::build_manifest_from_linked_worktree(
            &resolved.common_dir,
            &resolved.record,
        );
        let scope_proj = if resolved.record.is_full {
            fg_topology::ScopeProjection::full()
        } else {
            fg_topology::ScopeProjection::scoped(resolved.record.scopes.clone())
        }
        .with_excludes(resolved.record.exclude_patterns.clone());
        let scope_hash = super::worktree_projection::compute_scope_hash(&scope_proj);
        Some((manifest, base_oid, scope_hash, resolved.record.mode.to_u8()))
    } else {
        None
    };

    let op_desc = format!("worktree remove {target_rel}");
    if let Err(err) = run_container_txn(&resolved.common_dir, |txn| {
        if let Some(current) = txn.wktr()?.get(&target_rel) {
            if current.locked && force_count < 2 {
                return Ok(MutationOutcome::Unchanged(Err(format!(
                    "cannot remove locked working tree '{target_rel}'; retry with '-f -f'"
                ))));
            }
        }
        let _ = txn.wktr_mut()?.remove(&target_rel);
        let op = LifecycleOp {
            command: "worktree remove",
            description: op_desc,
        };
        if let Err(detail) = append_worktree_oplog(txn, &op) {
            return Ok(MutationOutcome::Unchanged(Err(detail)));
        }
        Ok(MutationOutcome::Commit(Ok(())))
    }) {
        fail_io("unregister removed worktree in container", err);
    }

    let mut recycled_slot_id: Option<u64> = None;
    if let Some((expected_manifest, base_tree_oid, scope_hash, mode_disc)) = recycle_bundle {
        let ring = super::worktree_projection::open_warm_slot_ring_for_repo(&resolved.common_dir);
        if let Ok(Some(slot_id)) = ring.recycle_worktree(
            &resolved.disk_path,
            fg_storage::RecycleSlotMeta {
                base_tree_oid,
                scope_hash,
                mode_discriminant: mode_disc,
            },
            &expected_manifest,
            true,
        ) {
            recycled_slot_id = Some(slot_id);
        }
    }
    if recycled_slot_id.is_none() {
        if let Err(err) = remove_tree_clearing_readonly(&resolved.disk_path) {
            fail_io(
                format!(
                    "remove worktree directory '{}'",
                    resolved.disk_path.display()
                ),
                err,
            );
        }
    }
    cleanup_linked_worktree_metadata(&resolved.common_dir, &resolved.record.path);

    if ctx.json_mode {
        let mut payload = serde_json::json!({
            "engine": "taxis",
            "operation": "worktree_remove",
            "path": target_rel,
            "forced": force_count > 0,
            "was_locked": was_locked,
        });
        if let Some(slot_id) = recycled_slot_id {
            payload["recycled_slot_id"] = serde_json::json!(slot_id);
        }
        print_json(&payload);
    } else if let Some(slot_id) = recycled_slot_id {
        println!("Removed worktree '{target_rel}' (recycled into warm slot #{slot_id})");
    } else {
        println!("Removed worktree '{target_rel}'");
    }
}

/// Dispatches `taxis worktree lock [--reason <text>] <worktree>`.
pub fn handle_worktree_lock(ctx: &CliContext) {
    let parsed = parse_lock_args(&ctx.args[1..]);
    let resolved = resolve_registered_target(ctx, &parsed.target);
    let target_rel = resolved.record.path.clone();
    let normalized_reason = parsed
        .reason
        .map(|raw| raw.trim().to_owned())
        .filter(|trimmed| !trimmed.is_empty());

    let reason_for_txn = normalized_reason.clone();
    let op_desc = format!("worktree lock {target_rel}");
    let outcome = run_container_txn(&resolved.common_dir, |txn| {
        let Some(rec) = txn.wktr_mut()?.get_mut(&target_rel) else {
            return Ok(MutationOutcome::Unchanged(Err(format!(
                "'{target_rel}' is not a registered working tree"
            ))));
        };
        if rec.locked {
            return Ok(MutationOutcome::Unchanged(Err(format!(
                "'{target_rel}' is already locked"
            ))));
        }
        rec.locked = true;
        rec.lock_reason = reason_for_txn;
        let op = LifecycleOp {
            command: "worktree lock",
            description: op_desc,
        };
        if let Err(detail) = append_worktree_oplog(txn, &op) {
            return Ok(MutationOutcome::Unchanged(Err(detail)));
        }
        Ok(MutationOutcome::Commit(Ok(())))
    });
    if let Err(err) = outcome {
        reject(CliTag::ERROR, err);
    }

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "worktree_lock",
            "path": target_rel,
            "locked": true,
            "lock_reason": normalized_reason,
        }));
    } else {
        println!("Locked worktree '{target_rel}'");
    }
}

/// Dispatches `taxis worktree unlock <worktree>`.
pub fn handle_worktree_unlock(ctx: &CliContext) {
    let raw_target = parse_single_target(&ctx.args[1..], "taxis worktree unlock <worktree>");
    let resolved = resolve_registered_target(ctx, &raw_target);
    let target_rel = resolved.record.path.clone();
    let op_desc = format!("worktree unlock {target_rel}");
    let outcome = run_container_txn(&resolved.common_dir, |txn| {
        let Some(rec) = txn.wktr_mut()?.get_mut(&target_rel) else {
            return Ok(MutationOutcome::Unchanged(Err(format!(
                "'{target_rel}' is not a registered working tree"
            ))));
        };
        if !rec.locked {
            return Ok(MutationOutcome::Unchanged(Err(format!(
                "'{target_rel}' is not locked"
            ))));
        }
        rec.locked = false;
        rec.lock_reason = None;
        let op = LifecycleOp {
            command: "worktree unlock",
            description: op_desc,
        };
        if let Err(detail) = append_worktree_oplog(txn, &op) {
            return Ok(MutationOutcome::Unchanged(Err(detail)));
        }
        Ok(MutationOutcome::Commit(Ok(())))
    });
    if let Err(err) = outcome {
        reject(CliTag::ERROR, err);
    }

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "worktree_unlock",
            "path": target_rel,
            "locked": false,
        }));
    } else {
        println!("Unlocked worktree '{target_rel}'");
    }
}

fn append_worktree_oplog(txn: &mut SectionTxn<'_>, op: &LifecycleOp<'_>) -> Result<(), String> {
    let head_clone = txn
        .head()
        .map_err(|err| format!("read HEAD for worktree oplog: {err}"))?
        .clone();
    let head_oid = match head_clone {
        fg_native::sections::head::HeadState::Detached { oid } => oid,
        fg_native::sections::head::HeadState::Symbolic { target } => {
            let refs = txn
                .refs()
                .map_err(|err| format!("read REFS for worktree oplog: {err}"))?;
            refs.get(&target).map(|rec| rec.oid).unwrap_or(Oid::ZERO)
        }
    };
    let actor = std::env::var(fg_core::constants::env::ENV_AGENT_ID)
        .ok()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| "operator".to_owned());
    record_op_in_txn(txn, head_oid, &actor, op.command, op.description.clone()).map(|_| ())
}
