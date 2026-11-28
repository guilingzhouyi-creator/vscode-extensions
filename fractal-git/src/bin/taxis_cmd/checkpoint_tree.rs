//! Module: taxis_cmd::checkpoint_tree — Ephemeral MCTS Checkpoint Tree & Rewind Helpers
//! File Path: src/bin/taxis_cmd/checkpoint_tree.rs
//! Architecture Role: Validates `refs/fractal/ephemeral/...` coordinates, snapshots VFS overlays
//!   or working-tree state into loose Git trees without Ring 0 gates, diffs trees, and rewinds
//!   via `reslice_slot_incremental`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use fg_core::constants::refs::REF_EPHEMERAL_PREFIX;
use fg_core::models::{current_unix_seconds, FileMode, GitSignature, Oid};
use fg_core::traits::OdbStore;
use fg_index::InMemoryIndexTree;
use fg_object::GitCommit;
use fg_storage::{persist_commit_object, persist_index_tree, OverlayEntry, OverlayStore};
use fg_topology::{DiskRefStore, FractalRef, HeadState};
use fractal_git::LooseOdb;

use super::common::{fail_io, fail_usage, find_arg_value};
use super::native_index::StagingIndex;
use super::repo_view::RepoView;
use super::repo_view_locate::resolve_common_dir;
use super::tree_view::{flatten_commit_tree, TreeEntry};
use super::worktree_projection::resolve_active_worktree_record;

pub(super) fn validate_segment(label: &str, raw: &str) {
    if raw.is_empty()
        || raw.len() > 64
        || raw == "."
        || raw == ".."
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        fail_usage(format!("checkpoint: invalid {label} segment '{raw}'"));
    }
}

#[derive(Clone, Debug)]
pub(super) struct CheckpointCoords {
    pub(super) cell: String,
    pub(super) card: String,
    pub(super) agent: String,
}

pub(super) fn build_checkpoint_ref(coords: &CheckpointCoords, id: &str) -> String {
    validate_segment("cell", &coords.cell);
    validate_segment("card", &coords.card);
    validate_segment("agent", &coords.agent);
    validate_segment("id", id);
    format!(
        "{REF_EPHEMERAL_PREFIX}{}/{}/{}/{}",
        coords.cell, coords.card, coords.agent, id
    )
}

pub(super) fn resolve_coords(view: &RepoView, args: &[String]) -> CheckpointCoords {
    let explicit_cell = find_arg_value(args, &["--cell"]);
    let explicit_card = find_arg_value(args, &["--card"]);
    let explicit_agent = find_arg_value(args, &["--agent"]);
    let head_ref = match DiskRefStore::new(view.git_dir()).head() {
        Ok(HeadState::Symbolic { name, .. }) => FractalRef::parse(&name),
        _ => None,
    };
    let (h_cell, h_card, h_agent) = match head_ref {
        Some(FractalRef::SubAgentWorktree {
            cell_id,
            card_id,
            subagent_id,
        }) => (Some(cell_id), Some(card_id), Some(subagent_id)),
        Some(FractalRef::CardWorktree { cell_id, card_id }) => (Some(cell_id), Some(card_id), None),
        Some(FractalRef::CellMain { cell_id }) => (Some(cell_id), None, None),
        _ => (None, None, None),
    };
    let wt_rec = resolve_active_worktree_record(view.git_dir(), view.work_root());
    let cell = explicit_cell
        .map(str::to_owned)
        .or(h_cell)
        .unwrap_or_else(|| "default".to_owned());
    let card = explicit_card
        .map(str::to_owned)
        .or(h_card)
        .or_else(|| {
            wt_rec
                .as_ref()
                .and_then(|rec| rec.fractal_ref.as_deref())
                .and_then(FractalRef::parse)
                .and_then(|parsed| match parsed {
                    FractalRef::CardWorktree { card_id, .. }
                    | FractalRef::SubAgentWorktree { card_id, .. } => Some(card_id),
                    _ => None,
                })
        })
        .unwrap_or_else(|| "default".to_owned());
    let agent = explicit_agent
        .map(str::to_owned)
        .or(h_agent)
        .or_else(|| std::env::var(fg_core::constants::env::ENV_AGENT_ID).ok())
        .unwrap_or_else(|| "agent-primary".to_owned());
    CheckpointCoords { cell, card, agent }
}

pub(super) fn resolve_head_oid_and_tree(
    view: &RepoView,
) -> (Option<Oid>, BTreeMap<String, TreeEntry>) {
    match view.effective_head_commit() {
        Ok(Some((_, oid))) => {
            let tree = flatten_commit_tree(view, &oid)
                .unwrap_or_else(|err| fail_io("flatten HEAD tree for checkpoint", err));
            (Some(oid), tree)
        }
        Ok(None) => (None, BTreeMap::new()),
        Err(err) => fail_io("resolve HEAD for checkpoint", err),
    }
}

pub(super) fn collect_snapshot_entries(
    view: &RepoView,
    head_oid: Option<Oid>,
    head_tree: &BTreeMap<String, TreeEntry>,
    from_vfs_session: Option<&str>,
) -> Vec<(String, FileMode, Oid)> {
    let odb = LooseOdb::new(view.git_dir());
    let mut tree_map: BTreeMap<String, (FileMode, Oid)> = head_tree
        .iter()
        .map(|(path, entry)| (path.clone(), (entry.mode, entry.oid)))
        .collect();

    if let Some(session_id) = from_vfs_session {
        let store = OverlayStore::open_default(&resolve_common_dir(view.git_dir()));
        let base_oid = head_oid.unwrap_or(Oid::ZERO);
        let overlay = store
            .load_or_init(session_id, base_oid, 0)
            .unwrap_or_else(|err| fail_io("load VFS overlay for checkpoint", err));
        for (rel_path, entry) in &overlay.entries {
            match entry {
                OverlayEntry::Delete => {
                    tree_map.remove(rel_path);
                }
                OverlayEntry::Upsert { bytes, mode } => {
                    let blob_oid = odb
                        .write_object("blob", bytes)
                        .unwrap_or_else(|err| fail_io("write checkpoint overlay blob", err));
                    tree_map.insert(rel_path.clone(), (*mode, blob_oid));
                }
            }
        }
    } else {
        if let Ok(Some(staged)) = StagingIndex::load(view.git_dir()) {
            let mut staged_paths = std::collections::BTreeSet::new();
            for idx_entry in staged.entries() {
                staged_paths.insert(idx_entry.path.clone());
                tree_map.insert(idx_entry.path.clone(), (idx_entry.mode, idx_entry.oid));
            }
            if !staged.entries().is_empty() {
                tree_map.retain(|rel_path, _| staged_paths.contains(rel_path));
            }
        }
        let work_root = view.work_root();
        let keys: Vec<String> = tree_map.keys().cloned().collect();
        for rel_path in keys {
            let Ok(abs_path) = fg_core::safe_join(work_root, &rel_path) else {
                continue;
            };
            if abs_path.is_file() {
                let bytes = fs::read(&abs_path)
                    .unwrap_or_else(|err| fail_io("read worktree file for checkpoint", err));
                let blob_oid = odb
                    .write_object("blob", &bytes)
                    .unwrap_or_else(|err| fail_io("write worktree blob for checkpoint", err));
                let mode = tree_map
                    .get(&rel_path)
                    .map_or(FileMode::RegularFile, |(m, _)| *m);
                tree_map.insert(rel_path, (mode, blob_oid));
            } else {
                tree_map.remove(&rel_path);
            }
        }
    }

    tree_map
        .into_iter()
        .map(|(rel_path, (mode, oid))| (rel_path, mode, oid))
        .collect()
}

pub(super) fn persist_raw_tree_and_commit(
    git_dir: &Path,
    entries: &[(String, FileMode, Oid)],
    parents: Vec<Oid>,
    message: String,
    existing_tree_oid: Option<Oid>,
) -> (Oid, Oid) {
    let odb = LooseOdb::new(git_dir);
    let tree_oid = if let Some(ready) = existing_tree_oid {
        ready
    } else {
        let mut idx_tree = InMemoryIndexTree::new();
        for (rel_path, mode, oid) in entries {
            idx_tree
                .stage_oid(rel_path, *mode, *oid)
                .unwrap_or_else(|err| fail_io("stage entry into checkpoint tree", err));
        }
        persist_index_tree(&idx_tree, &odb)
            .unwrap_or_else(|err| fail_io("persist checkpoint tree", err))
    };
    let sig = GitSignature::new(
        "Taxis Operator",
        "operator@taxis.local",
        current_unix_seconds() as i64,
    );
    let commit = GitCommit::new(tree_oid, parents, sig.clone(), sig, message, None);
    let commit_oid = persist_commit_object(&commit, &odb)
        .unwrap_or_else(|err| fail_io("persist checkpoint commit", err));
    (commit_oid, tree_oid)
}
