//! Module: taxis_cmd::status_walk_subtree — Multi-Depth Work-Stealing Subtree Worker
//! File Path: src/bin/taxis_cmd/status_walk_subtree.rs
//! Architecture Role: Executes dynamic multi-depth work-stealing traversal over worktree
//!   directories using `fg_index::for_each_dir_entry_fast` (`FindFirstFileExW` on Windows),
//!   recording inline stat candidates, untracked paths, and optional `UNTR` directory stamps.
//! Dependencies & Triggers: Invoked by `status_walk::walk_worktree_unified`.
//! Responsibilities: Dynamic fan-out across CPU cores at every directory depth, pathspec pruning,
//!   `-unormal` vs `-uall` handling, and `Arc<IgnoreMatcher>` scoping.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use fg_core::error::FractalResult;
use fg_index::{FastDirEntry, UntrDirRecord};

use super::status::UntrackedMode;
use super::status_collect::StatProbeOutcome;
use super::status_sidecar::read_dir_untr_stamp;
use super::status_untracked::{
    contains_untracked_file_scoped, dir_fully_covered_by_pathspecs, dir_intersects_pathspecs,
    path_matches_pathspecs, read_dir_entries_fast_sorted, resolve_scoped_matcher, MAX_WALK_WORKERS,
};
use super::status_walk::{
    advance_entries_to, check_inline_fast_entry, DirWalkTask, UnifiedWalkConfig,
};
use super::status_walk_pool::run_dir_work_queue;

/// Per-worker accumulated output merged after the work-stealing pool joins.
pub(super) struct WorkerWalkOutput {
    pub(super) untracked: Vec<String>,
    pub(super) stat_candidates: Vec<(usize, StatProbeOutcome)>,
    pub(super) recorded_untr: BTreeMap<String, UntrDirRecord>,
}

struct WorkerScratch {
    dir_entries: Vec<FastDirEntry>,
    path_buf: String,
    untracked: Vec<String>,
    stat_candidates: Vec<(usize, StatProbeOutcome)>,
    recorded_untr: BTreeMap<String, UntrDirRecord>,
}

/// Dispatches `root_task` into the multi-depth work-stealing pool so even single-root repositories
/// fan out across all CPU cores without static top-level chunking.
pub(super) fn walk_dirs_parallel(
    root_task: DirWalkTask,
    cfg: &UnifiedWalkConfig<'_>,
    seen: &[AtomicBool],
) -> FractalResult<Vec<WorkerWalkOutput>> {
    let workers = run_dir_work_queue(
        vec![root_task],
        MAX_WALK_WORKERS,
        None,
        || WorkerScratch {
            dir_entries: Vec::with_capacity(128),
            path_buf: String::with_capacity(256),
            untracked: Vec::new(),
            stat_candidates: Vec::new(),
            recorded_untr: BTreeMap::new(),
        },
        |task, scratch, spawned| process_unified_dir(task, cfg, seen, scratch, spawned),
    )?;

    Ok(workers
        .into_iter()
        .map(|scratch| WorkerWalkOutput {
            untracked: scratch.untracked,
            stat_candidates: scratch.stat_candidates,
            recorded_untr: scratch.recorded_untr,
        })
        .collect())
}

fn process_unified_dir(
    task: DirWalkTask,
    cfg: &UnifiedWalkConfig<'_>,
    seen: &[AtomicBool],
    scratch: &mut WorkerScratch,
    spawned: &mut Vec<DirWalkTask>,
) -> FractalResult<()> {
    let Some(has_gitignore) =
        read_dir_entries_fast_sorted(&task.abs_path, &mut scratch.dir_entries)?
    else {
        return Ok(());
    };
    let matcher = resolve_scoped_matcher(
        &task.abs_path,
        &task.rel_path,
        has_gitignore && !task.rel_path.is_empty(),
        &task.matcher,
    )?;

    scratch.path_buf.clear();
    if !task.rel_path.is_empty() {
        scratch.path_buf.push_str(&task.rel_path);
        scratch.path_buf.push('/');
    }
    let base_len = scratch.path_buf.len();
    let (mut cursor, end) = (task.start, task.end);
    let mut local_untracked: Vec<String> = Vec::new();
    let mut local_subdirs: Vec<String> = Vec::new();
    let mut has_untracked_subdir = false;
    let is_root = task.rel_path.is_empty();

    for entry in &scratch.dir_entries {
        let is_dir = entry.is_dir;
        scratch.path_buf.truncate(base_len);
        scratch.path_buf.push_str(&entry.name);

        if is_dir {
            if !dir_intersects_pathspecs(&scratch.path_buf, cfg.pathspecs)
                || matcher.is_ignored_direct(&scratch.path_buf, true)
            {
                continue;
            }
            let dir_rel = scratch.path_buf.clone();
            let dir_abs = task.abs_path.join(&entry.name);
            scratch.path_buf.push('/');
            advance_entries_to(cfg.stage_zero, (&mut cursor, end), &scratch.path_buf);
            let sub_end = cursor
                + cfg.stage_zero[cursor..end]
                    .partition_point(|staged| staged.path.starts_with(scratch.path_buf.as_str()));

            let should_descend = cursor < sub_end
                || cfg.untracked_mode == UntrackedMode::All
                || !dir_fully_covered_by_pathspecs(&dir_rel, cfg.pathspecs);
            if should_descend {
                if cursor < sub_end {
                    local_subdirs.push(entry.name.clone());
                } else {
                    has_untracked_subdir = true;
                }
                spawned.push(DirWalkTask {
                    abs_path: dir_abs,
                    rel_path: dir_rel,
                    start: cursor,
                    end: sub_end,
                    matcher: Arc::clone(&matcher),
                });
                cursor = sub_end;
            } else {
                has_untracked_subdir = true;
                if contains_untracked_file_scoped(&dir_abs, &dir_rel, &matcher, is_root)? {
                    local_untracked.push(scratch.path_buf.clone());
                }
            }
        } else {
            advance_entries_to(cfg.stage_zero, (&mut cursor, end), &scratch.path_buf);
            let is_tracked =
                cursor < end && cfg.stage_zero[cursor].path == scratch.path_buf.as_str();
            if is_tracked {
                if path_matches_pathspecs(&scratch.path_buf, cfg.pathspecs)
                    && check_inline_fast_entry(
                        cfg.work_root,
                        entry,
                        cfg.stage_zero[cursor],
                        cursor,
                        cfg.stat_cfg,
                        &mut scratch.stat_candidates,
                    )
                {
                    seen[cursor].store(true, Ordering::Relaxed);
                }
                cursor += 1;
            } else if path_matches_pathspecs(&scratch.path_buf, cfg.pathspecs)
                && !matcher.is_ignored_direct(&scratch.path_buf, false)
            {
                local_untracked.push(scratch.path_buf.clone());
            }
        }
    }

    if cfg.record_untr {
        if let Some(stamp) = read_dir_untr_stamp(&task.abs_path) {
            scratch.recorded_untr.insert(
                task.rel_path,
                UntrDirRecord {
                    dir_mtime_secs: stamp.dir_mtime_secs,
                    dir_mtime_nanos: stamp.dir_mtime_nanos,
                    local_gitignore_hash: stamp.gitignore_hash,
                    local_gitignore_mtime_secs: stamp.gitignore_mtime_secs,
                    local_gitignore_mtime_nanos: stamp.gitignore_mtime_nanos,
                    untracked_entries: local_untracked.clone(),
                    subdirs: local_subdirs,
                    valid: !has_untracked_subdir,
                },
            );
        }
    }
    scratch.untracked.extend(local_untracked);
    Ok(())
}
