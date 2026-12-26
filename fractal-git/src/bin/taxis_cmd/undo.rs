//! Module: taxis_cmd::undo — Operation Graph Time-Travel Undo
//! File Path: src/bin/taxis_cmd/undo.rs
//! Architecture Role: Restores repository reference topology and worktree state to the
//!   predecessor snapshot recorded in the OperationGraph (Jujutsu-style undo).
//! Dependencies & Triggers: Dispatched by `taxis undo`.
//! Responsibilities: Operation graph traversal, atomic reference/HEAD reconciliation, and
//!   worktree/index synchronization in a single-lock transaction.
//! Exit Semantics & Design Rationale:
//!   - Atomically rolls back references, symbolic/detached HEAD, and created/deleted branches.
//!   - Safe idempotent operation; exits 0 when already at root operation.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::BTreeMap;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_gate::{BranchGovernanceFloor, BranchGuard};
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::indx::IndxSection;
use fg_native::sections::refs::{RefRecord, RefsSection};
use fg_native::{MutationOutcome, RepoDocument, SectionTxn};
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, Operation, OperationGraph, RefStore};

use super::checkout::{
    build_native_index_section, materialize_files, preflight_worktree_paths, remove_stale_files,
    save_staging_index,
};
use super::common::{fail_fatal, fail_io, print_json, reject, CliContext};
use super::container_transaction::{run_container_txn, OPHEAD_CONF_SECTION};
use super::native_index::StagingIndex;
use super::repo_view::RepoView;
use super::repo_view_locate::{is_linked_worktree, resolve_common_dir};
use super::tree_view::{flatten_commit_tree, TreeEntry};

/// Peeks the target predecessor operation without mutating or persisting the operation graph.
fn peek_undo_target(op_graph: &OperationGraph) -> FractalResult<Option<Operation>> {
    let Some(active_head) = op_graph.current_head else {
        return Ok(None);
    };
    let current_op = op_graph.operations.get(&active_head).ok_or_else(|| {
        FractalError::CorruptStore(format!(
            "Corrupt operation graph: active head '{}' not found",
            active_head.to_hex()
        ))
    })?;
    if current_op.parent_ids.is_empty() {
        return Ok(None);
    }
    let previous_head = current_op.parent_ids[0];
    let previous_op = op_graph.operations.get(&previous_head).ok_or_else(|| {
        FractalError::CorruptStore(format!(
            "Corrupt operation graph: parent op '{}' not found",
            previous_head.to_hex()
        ))
    })?;
    Ok(Some(previous_op.clone()))
}

/// Validates target paths, trees, blobs, and references before mutating worktree, index, or oplog.
fn prepare_undo_trees(
    view: &RepoView,
    restored_op: &Operation,
) -> Option<(BTreeMap<String, TreeEntry>, BTreeMap<String, TreeEntry>)> {
    for ref_name in restored_op.view.branches.keys() {
        if let Err(err) = fg_topology::refs::validate_ref_name(ref_name) {
            reject_undo_invalid_ref(ref_name, &err);
        }
    }

    let head_oid = restored_op.view.head_oid?;
    let current_files = match view.effective_head_commit() {
        Ok(Some((_, oid))) => flatten_commit_tree(view, &oid).unwrap_or_else(|err| {
            fail_fatal(format!(
                "Undo aborted: failed to read current HEAD tree {}: {err}",
                oid.to_hex()
            ))
        }),
        Ok(None) => BTreeMap::new(),
        Err(err) => fail_fatal(format!("Undo aborted: failed to resolve HEAD: {err}")),
    };

    let target_files = flatten_commit_tree(view, &head_oid).unwrap_or_else(|err| {
        fail_fatal(format!(
            "Undo aborted: failed to read predecessor tree {}: {err}",
            head_oid.to_hex()
        ))
    });

    if let Err(err) = preflight_worktree_paths(
        view.work_root(),
        current_files
            .keys()
            .chain(target_files.keys())
            .map(String::as_str),
    ) {
        reject(CliTag::FAIL, format!("Undo aborted: {err}"));
    }

    for entry in target_files.values() {
        if let Err(err) = view.blob_payload(&entry.oid) {
            fail_fatal(format!(
                "Undo aborted: missing target blob {}: {err}",
                entry.oid.to_hex()
            ));
        }
    }

    Some((current_files, target_files))
}

fn is_reconcilable_branch_ref(name: &str) -> bool {
    name.starts_with("refs/heads/")
        || name.starts_with("refs/fractal/cell/")
        || name == fg_core::constants::refs::REF_FRACTAL_TRUNK
        || name == "refs/fractal/integration"
}

fn is_protected_ref(name: &str) -> bool {
    name.starts_with(fg_core::constants::refs::REF_TELEMETRY_PREFIX)
        || name.starts_with("refs/fractal/audit/")
}

struct UndoTxnPatch {
    expected_restored_op_id: Oid,
    prepared_index: Option<IndxSection>,
    linked_worktree: bool,
    floor: BranchGovernanceFloor,
    human_authorized: bool,
}

fn apply_undo_in_txn(txn: &mut SectionTxn<'_>, patch: UndoTxnPatch) -> Result<Operation, String> {
    let mut graph = OperationGraph::from_oplog_section(
        txn.oplog().map_err(|err| format!("read OPLG: {err}"))?,
        None,
    );
    let restored_op = graph
        .undo_in_memory()
        .map_err(|err| format!("pop operation graph: {err}"))?
        .ok_or_else(|| "No previous operation to undo.".to_owned())?;
    if restored_op.op_id != patch.expected_restored_op_id {
        return Err("Operation log changed concurrently; retry `taxis undo`.".to_owned());
    }
    let next_oplog = graph
        .to_oplog_section()
        .map_err(|err| format!("encode OPLG: {err}"))?;
    *txn.oplog_mut()
        .map_err(|err| format!("write OPLG: {err}"))? = next_oplog;

    let uses_native_modes = txn
        .oplog()
        .map_err(|err| format!("read OPLG: {err}"))?
        .records_head_modes();
    let ophead_hint = if restored_op.view.head_target.is_some() || uses_native_modes {
        None
    } else {
        txn.conf()
            .map_err(|err| format!("read CONF: {err}"))?
            .get(OPHEAD_CONF_SECTION, None, &restored_op.op_id.to_hex())
            .map(str::to_owned)
    };
    let has_legacy_opheads = txn
        .conf()
        .map_err(|err| format!("read CONF: {err}"))?
        .entries()
        .iter()
        .any(|entry| entry.section == OPHEAD_CONF_SECTION);
    if has_legacy_opheads {
        let stale_opheads: Vec<String> = txn
            .conf()
            .map_err(|err| format!("read CONF: {err}"))?
            .entries()
            .iter()
            .filter(|entry| {
                entry.section == OPHEAD_CONF_SECTION
                    && entry.subsection.is_none()
                    && !Oid::from_hex(&entry.name)
                        .is_ok_and(|id| graph.operations.contains_key(&id))
            })
            .map(|entry| entry.name.clone())
            .collect();
        if !stale_opheads.is_empty() {
            let conf_mut = txn.conf_mut().map_err(|err| format!("write CONF: {err}"))?;
            stale_opheads.iter().for_each(|name| {
                conf_mut.unset(OPHEAD_CONF_SECTION, None, name, None);
            });
        }
    }

    reconcile_refs_in_txn(
        txn,
        &restored_op.view.branches,
        (&patch.floor, patch.human_authorized),
    )?;
    if !patch.linked_worktree {
        restore_head_in_txn(txn, &restored_op, uses_native_modes, ophead_hint.as_deref())?;
        if let Some(indx) = patch.prepared_index {
            *txn.indx_mut().map_err(|err| format!("write INDX: {err}"))? = indx;
        }
    }
    Ok(restored_op)
}

fn restore_linked_head_after_undo(git_dir: &std::path::Path, restored_op: &Operation) {
    let Some(oid) = restored_op.view.head_oid else {
        return;
    };
    let ref_store = DiskRefStore::new(git_dir);
    let keep_symbolic = matches!(
        ref_store.head(),
        Ok(fg_topology::HeadState::Symbolic { ref name, .. })
            if restored_op.view.branches.get(name) == Some(&oid)
    );
    if !keep_symbolic {
        if let Err(head_err) = ref_store.update_head_detached(&oid) {
            fail_io("restore linked detached HEAD", head_err);
        }
    }
}

fn assert_undo_refs_permitted(
    floor: &BranchGovernanceFloor,
    current_refs: &RefsSection,
    target_branches: &BTreeMap<String, Oid>,
    human_authorized: bool,
) -> Result<(), String> {
    for rec in current_refs.records() {
        if !is_reconcilable_branch_ref(&rec.name) {
            continue;
        }
        let target_opt = target_branches.get(&rec.name);
        if target_opt.is_none() {
            BranchGuard::check_ref_mutation(floor, &rec.name, true, human_authorized)
                .map_err(|err| err.to_string())?;
        } else if target_opt != Some(&rec.oid) {
            BranchGuard::check_ref_mutation(floor, &rec.name, false, human_authorized)
                .map_err(|err| err.to_string())?;
        }
    }
    for (ref_name, ref_oid) in target_branches {
        if is_protected_ref(ref_name) && current_refs.get(ref_name).is_some() {
            continue;
        }
        let existing_oid = current_refs.get(ref_name).map(|rec| rec.oid);
        if existing_oid != Some(*ref_oid) {
            BranchGuard::check_ref_mutation(floor, ref_name, false, human_authorized)
                .map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

fn reconcile_refs_in_txn(
    txn: &mut SectionTxn<'_>,
    target_branches: &BTreeMap<String, Oid>,
    auth: (&BranchGovernanceFloor, bool),
) -> Result<(), String> {
    let (floor, human_authorized) = auth;
    assert_undo_refs_permitted(
        floor,
        txn.refs().map_err(|err| format!("read REFS: {err}"))?,
        target_branches,
        human_authorized,
    )?;
    let to_remove: Vec<String> = txn
        .refs()
        .map_err(|err| format!("read REFS: {err}"))?
        .records()
        .iter()
        .filter(|rec| {
            is_reconcilable_branch_ref(&rec.name) && !target_branches.contains_key(&rec.name)
        })
        .map(|rec| rec.name.clone())
        .collect();
    let refs_mut = txn.refs_mut().map_err(|err| format!("write REFS: {err}"))?;
    to_remove.iter().for_each(|name| {
        refs_mut.remove(name);
    });
    target_branches.iter().try_for_each(|(ref_name, ref_oid)| {
        if is_protected_ref(ref_name) && refs_mut.get(ref_name).is_some() {
            return Ok(());
        }
        refs_mut
            .upsert(RefRecord {
                name: ref_name.clone(),
                oid: *ref_oid,
                peeled: None,
            })
            .map_err(|err| format!("upsert ref '{ref_name}': {err}"))
    })
}

fn restore_head_in_txn(
    txn: &mut SectionTxn<'_>,
    restored_op: &Operation,
    uses_native_modes: bool,
    ophead_hint: Option<&str>,
) -> Result<(), String> {
    let next_head = if let Some(ref target) = restored_op.view.head_target {
        if target.is_empty() {
            None
        } else {
            Some(NativeHeadState::Symbolic {
                target: target.clone(),
            })
        }
    } else if uses_native_modes {
        restored_op
            .view
            .head_oid
            .map(|oid| NativeHeadState::Detached { oid })
    } else {
        match ophead_hint {
            Some(hint) if hint.starts_with("sym:") => {
                let target = &hint["sym:".len()..];
                if target.is_empty() {
                    None
                } else {
                    Some(NativeHeadState::Symbolic {
                        target: target.to_owned(),
                    })
                }
            }
            Some("detached") => restored_op
                .view
                .head_oid
                .map(|oid| NativeHeadState::Detached { oid }),
            _ => restored_op.view.head_oid.map(|oid| {
                let current = txn.head().ok();
                match current {
                    Some(NativeHeadState::Symbolic { target })
                        if restored_op.view.branches.get(target) == Some(&oid) =>
                    {
                        NativeHeadState::Symbolic {
                            target: target.clone(),
                        }
                    }
                    _ => NativeHeadState::Detached { oid },
                }
            }),
        }
    };
    if let Some(target_head) = next_head {
        let already_same = txn.head().map_err(|err| format!("read HEAD: {err}"))? == &target_head;
        if !already_same {
            *txn.head_mut().map_err(|err| format!("write HEAD: {err}"))? = target_head;
        }
    }
    Ok(())
}

fn restore_fallback_refs_and_oplog(
    ctx: &CliContext,
    op_graph: &mut OperationGraph,
    restored_op: &Operation,
) {
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    let existing_refs = ref_store.list_all().unwrap_or_default();
    for (ref_name, _) in existing_refs {
        if is_reconcilable_branch_ref(&ref_name)
            && !restored_op.view.branches.contains_key(&ref_name)
        {
            if let Err(del_err) = ref_store.delete_ref(&ref_name) {
                fail_delete_branch_io(&ref_name, del_err);
            }
        }
    }
    for (ref_name, ref_oid) in &restored_op.view.branches {
        if is_protected_ref(ref_name) && ref_store.get_ref(ref_name).ok().flatten().is_some() {
            continue;
        }
        if let Err(ref_err) = ref_store.update_ref(ref_name, ref_oid, None) {
            fail_restore_ref_io(ref_name, ref_err);
        }
    }
    if let Some(oid) = restored_op.view.head_oid {
        let keep_symbolic = matches!(
            ref_store.head(),
            Ok(fg_topology::HeadState::Symbolic { ref name, .. })
                if restored_op.view.branches.get(name) == Some(&oid)
        );
        if !keep_symbolic {
            if let Err(head_err) = ref_store.update_head_detached(&oid) {
                fail_io("restore detached HEAD", head_err);
            }
        }
    }
    if let Err(undo_err) = op_graph.undo() {
        eprintln!(
            "{} Failed to persist operation graph undo: {}",
            CliTag::FAIL,
            undo_err
        );
        std::process::exit(1);
    }
}

#[cold]
fn reject_undo_invalid_ref(ref_name: &str, err: impl std::fmt::Display) -> ! {
    reject(
        CliTag::FAIL,
        format!("Undo aborted: invalid reference '{ref_name}': {err}"),
    );
}

#[cold]
fn fail_delete_branch_io(ref_name: &str, err: impl std::fmt::Display) -> ! {
    fail_io(format!("delete branch '{ref_name}'"), err)
}

#[cold]
fn fail_restore_ref_io(ref_name: &str, err: impl std::fmt::Display) -> ! {
    fail_io(format!("restore reference '{ref_name}'"), err)
}

/// Dispatches time-travel undo operation, restoring branch heads and worktree to previous snapshot.
pub fn handle_undo(ctx: &CliContext) {
    let mut op_graph = match OperationGraph::load_or_init(&ctx.git_dir) {
        Ok(graph) => graph,
        Err(load_err) => {
            eprintln!(
                "{} Failed to load operation graph: {}",
                CliTag::ERROR,
                load_err
            );
            std::process::exit(1);
        }
    };

    let restored_op = match peek_undo_target(&op_graph) {
        Ok(Some(op)) => op,
        Ok(None) => {
            if ctx.json_mode {
                println!(r#"{{"status": "noop", "message": "At root operation"}}"#);
            } else {
                println!("{} No previous operation to undo.", CliTag::INFO);
            }
            return;
        }
        Err(undo_err) => {
            eprintln!("{} Undo failed: {}", CliTag::FAIL, undo_err);
            std::process::exit(1);
        }
    };

    let view = RepoView::open_or_exit(ctx);
    let common_dir = resolve_common_dir(&ctx.git_dir);
    let is_linked = is_linked_worktree(&ctx.git_dir);
    let container_path = fg_native::container_path(&common_dir);
    let prepared_trees = prepare_undo_trees(&view, &restored_op);

    if let Some((ref current_files, ref target_files)) = prepared_trees {
        let mutated_paths: Vec<&str> = current_files
            .iter()
            .filter_map(|(path, entry)| {
                let same = target_files
                    .get(path)
                    .is_some_and(|t| t.oid == entry.oid && t.mode == entry.mode);
                (!same).then_some(path.as_str())
            })
            .chain(
                target_files
                    .keys()
                    .filter(|path| !current_files.contains_key(*path))
                    .map(String::as_str),
            )
            .collect();
        super::blackboard::assert_blackboard_paths_permitted(view.git_dir(), &mutated_paths);
    } else {
        super::blackboard::assert_blackboard_full_permitted(view.git_dir());
    }

    let branch_floor = BranchGovernanceFloor::resolve(view.git_dir());
    if let Err(err) = BranchGuard::assert_vault_healthy(&branch_floor) {
        reject(CliTag::VERIFY_FAIL, err.to_string());
    }
    let human_authorized = fg_gate::authority::verify_human_authority(
        view.git_dir(),
        super::common::find_arg_value(&ctx.args, &["--token"]),
    )
    .is_ok();

    let is_native = container_path.is_file();
    if is_native {
        let (_, refs_sec) =
            RepoDocument::load_head_and_refs(&container_path).unwrap_or_else(|load_err| {
                fail_io(
                    format!("load repository container '{}'", container_path.display()),
                    load_err,
                )
            });
        if let Err(err) = assert_undo_refs_permitted(
            &branch_floor,
            &refs_sec,
            &restored_op.view.branches,
            human_authorized,
        ) {
            reject(CliTag::AUTHORITY_BREACH, err);
        }
        if let Err(load_err) = RepoDocument::load_conf_section(&container_path) {
            fail_io(
                format!("load repository container '{}'", container_path.display()),
                load_err,
            );
        }
    }

    let materialized_entries = prepared_trees.map(|(current_files, target_files)| {
        remove_stale_files(view.work_root(), &current_files, &target_files);
        materialize_files(&view, &target_files)
    });
    if !is_native {
        if let Some(ref entries) = materialized_entries {
            save_staging_index(view.git_dir(), entries);
        }
    }

    if is_native {
        let expected_id = restored_op.op_id;
        let prepared_index = (!is_linked)
            .then(|| {
                materialized_entries
                    .as_deref()
                    .map(build_native_index_section)
            })
            .flatten();
        if let Err(err) = run_container_txn(&ctx.git_dir, |txn| {
            let patch = UndoTxnPatch {
                expected_restored_op_id: expected_id,
                prepared_index,
                linked_worktree: is_linked,
                floor: branch_floor.clone(),
                human_authorized,
            };
            Ok(match apply_undo_in_txn(txn, patch) {
                Ok(op) => MutationOutcome::Commit(Ok(op)),
                Err(detail) => MutationOutcome::Unchanged(Err(detail)),
            })
        }) {
            fail_io("execute atomic undo container transaction", err);
        }
        if is_linked {
            if let Some(ref entries) = materialized_entries {
                if let Err(err) = StagingIndex::save_atomic(view.git_dir(), entries) {
                    fail_io("write linked staging index after undo", err);
                }
            }
            restore_linked_head_after_undo(view.git_dir(), &restored_op);
        }
    } else {
        restore_fallback_refs_and_oplog(ctx, &mut op_graph, &restored_op);
    }

    if ctx.json_mode {
        let json_val = serde_json::json!({
            "status": "undone",
            "restored_operation_id": restored_op.op_id.to_hex(),
            "command": restored_op.metadata.command,
            "description": restored_op.metadata.description,
        });
        print_json(&json_val);
    } else {
        let hex_str = restored_op.op_id.to_hex();
        let short_id = if hex_str.len() >= 10 {
            &hex_str[..10]
        } else {
            &hex_str
        };
        println!(
            "{} Restored repository view to operation {} (command: '{}')",
            CliTag::UNDO_OK,
            short_id,
            restored_op.metadata.command
        );
    }
}
