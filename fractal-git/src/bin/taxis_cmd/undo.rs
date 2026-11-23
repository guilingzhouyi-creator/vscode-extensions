//! Module: taxis_cmd::undo — Operation Graph Time-Travel Undo
//! File Path: src/bin/taxis_cmd/undo.rs
//! Architecture Role: Restores repository reference topology and worktree state to the
//!   predecessor snapshot recorded in the OperationGraph (Jujutsu-style undo).
//! Dependencies & Triggers: Dispatched by `taxis undo`.
//! Responsibilities: Operation graph traversal, atomic reference restoration, and worktree/index
//!   synchronization.
//! Exit Semantics & Design Rationale:
//!   - Atomically rolls back references and materializes the predecessor commit tree.
//!   - Safe idempotent operation; exits 0 when already at root operation.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::BTreeMap;

use fg_core::error::{FractalError, FractalResult};
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, Operation, OperationGraph, RefStore};

use super::checkout::{
    materialize_files, preflight_worktree_paths, remove_stale_files, update_dirc_index,
};
use super::common::{fail_fatal, fail_io, print_json, reject, CliContext};
use super::repo_view::RepoView;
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
            reject(
                CliTag::FAIL,
                format!("Undo aborted: invalid reference '{ref_name}': {err}"),
            );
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
    let container_path = fg_native::container_path(&ctx.git_dir);
    let prepared_trees = prepare_undo_trees(&view, &restored_op);

    // Pre-validate container readability and blackboard leases before mutating files or loose refs.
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
    if container_path.is_file() {
        if let Err(load_err) = fg_native::RepoDocument::load(&container_path) {
            fail_io(
                format!("load repository container '{}'", container_path.display()),
                load_err,
            );
        }
    }

    // 1. Restore worktree and index when predecessor snapshot has a HEAD commit.
    if let Some((current_files, target_files)) = prepared_trees {
        remove_stale_files(view.work_root(), &current_files, &target_files);
        let index_entries = materialize_files(&view, &target_files);
        update_dirc_index(view.git_dir(), &index_entries);
    }

    // 2. Restore loose branch references fail-closed.
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    for (ref_name, ref_oid) in &restored_op.view.branches {
        if let Err(ref_err) = ref_store.update_ref(ref_name, ref_oid, None) {
            fail_io(format!("restore reference '{ref_name}'"), ref_err);
        }
    }

    // 3. Synchronize REFS in the native container before finalizing the oplog pop.
    if container_path.is_file() {
        let mut doc = fg_native::RepoDocument::load(&container_path).unwrap_or_else(|load_err| {
            fail_io(
                format!("load repository container '{}'", container_path.display()),
                load_err,
            )
        });
        for (ref_name, ref_oid) in &restored_op.view.branches {
            if let Err(upsert_err) = doc.refs.upsert(fg_native::sections::refs::RefRecord {
                name: ref_name.clone(),
                oid: *ref_oid,
                peeled: None,
            }) {
                fail_io(format!("upsert container ref '{ref_name}'"), upsert_err);
            }
        }
        if let Err(save_err) = doc.save_atomic(&container_path) {
            fail_io(
                format!("save repository container '{}'", container_path.display()),
                save_err,
            );
        }
    }

    // 4. Persist op_graph.undo() ONLY after worktree, index, and refs all succeeded.
    if let Err(undo_err) = op_graph.undo() {
        eprintln!(
            "{} Failed to persist operation graph undo: {}",
            CliTag::FAIL,
            undo_err
        );
        std::process::exit(1);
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
