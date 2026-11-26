//! Module: taxis_cmd::checkpoint_rewind — Incremental Checkpoint Rewind Helper
//! File Path: src/bin/taxis_cmd/checkpoint_rewind.rs
//! Architecture Role: Applies an ephemeral checkpoint or promoted commit tree to a target
//!   worktree incrementally via `reslice_slot_incremental` and updates `StagingIndex`.

use std::path::Path;

use fg_core::models::{compute_object_oid, ObjectKind, Oid};
use fg_index::entry::EntryStat;
use fg_index::IndexEntry;
use fg_storage::{reslice_slot_incremental, ResliceTargetEntry, SlotManifestEntry};

use super::checkout::worktree_stat;
use super::checkpoint_tree::resolve_head_oid_and_tree;
use super::common::{fail_io, CliContext};
use super::native_index::StagingIndex;
use super::repo_view::RepoView;
use super::tree_view::flatten_commit_tree;
use super::worktree_projection::open_materialized_pool_for_repo;

fn observed_disk_oid(
    wt_root: &Path,
    rel_path: &str,
    cached_stat: Option<EntryStat>,
    expected_oid: Oid,
) -> Option<Oid> {
    let full = fg_core::safe_join(wt_root, rel_path).ok()?;
    if !full.is_file() {
        return None;
    }
    if let Some(expected_stat) = cached_stat {
        if expected_stat.size > 0 && worktree_stat(&full, 0) == expected_stat {
            return Some(expected_oid);
        }
    }
    Some(
        std::fs::read(&full)
            .map(|bytes| compute_object_oid(ObjectKind::Blob, &bytes))
            .unwrap_or(Oid::ZERO),
    )
}

pub(super) fn apply_tree_to_worktree(
    _ctx: &CliContext,
    view: &RepoView,
    wt_root: &Path,
    target_commit: Oid,
) -> (usize, usize, usize) {
    let target_map = flatten_commit_tree(view, &target_commit)
        .unwrap_or_else(|err| fail_io("flatten target commit tree", err));
    let mut targets = Vec::with_capacity(target_map.len());
    for (rel_path, tree_entry) in &target_map {
        targets.push(ResliceTargetEntry {
            rel_path: rel_path.clone(),
            oid: tree_entry.oid,
            mode: tree_entry.mode,
            size: 0,
            in_scope: true,
        });
    }

    let prev_manifest: Vec<SlotManifestEntry> = if wt_root == view.work_root() {
        StagingIndex::load(view.git_dir())
            .ok()
            .flatten()
            .map(|staging| {
                staging
                    .entries()
                    .iter()
                    .filter_map(|entry| {
                        let oid =
                            observed_disk_oid(wt_root, &entry.path, Some(entry.stat()), entry.oid)?;
                        Some(SlotManifestEntry {
                            rel_path: entry.path.clone(),
                            oid,
                            mode: entry.mode,
                            size: entry.size,
                            in_scope: !entry.skip_worktree,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        resolve_head_oid_and_tree(view)
            .1
            .iter()
            .filter_map(|(rel_path, tree_entry)| {
                let oid = observed_disk_oid(wt_root, rel_path, None, tree_entry.oid)?;
                Some(SlotManifestEntry {
                    rel_path: rel_path.clone(),
                    oid,
                    mode: tree_entry.mode,
                    size: 0,
                    in_scope: true,
                })
            })
            .collect()
    };

    let cas_pool = open_materialized_pool_for_repo(view.git_dir());
    let stats = reslice_slot_incremental(
        wt_root,
        &prev_manifest,
        &targets,
        view.odb_router(),
        &cas_pool,
    )
    .unwrap_or_else(|err| fail_io("reslice worktree on checkpoint rewind", err));

    if wt_root == view.work_root() {
        let mut idx_entries = Vec::with_capacity(targets.len());
        for target in &targets {
            let stat = fg_core::safe_join(wt_root, &target.rel_path)
                .ok()
                .filter(|full| full.is_file())
                .map_or_else(EntryStat::default, |full| worktree_stat(&full, 0));
            idx_entries.push(IndexEntry {
                path: target.rel_path.clone(),
                mode: target.mode,
                oid: target.oid,
                stage: fg_core::models::IndexStage::Normal,
                size: stat.size,
                mtime_seconds: stat.mtime_seconds,
                mtime_nanos: stat.mtime_nanos,
                ctime_seconds: stat.ctime_seconds,
                ctime_nanos: stat.ctime_nanos,
                dev: stat.dev,
                ino: stat.ino,
                assume_valid: false,
                skip_worktree: false,
                intent_to_add: false,
            });
        }
        if let Err(err) = StagingIndex::save_atomic(view.git_dir(), &idx_entries) {
            fail_io("update StagingIndex after checkpoint rewind", err);
        }
    }
    (stats.diff_written, stats.removed, stats.noop_files)
}
