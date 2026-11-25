//! Module: taxis_cmd::status_walk_subtree — Parallel Subtree Traversal Worker
//! File Path: src/bin/taxis_cmd/status_walk_subtree.rs
//! Architecture Role: Executes worker-chunked iterative DFS over top-level tracked subtrees,
//!   recording inline stat candidates and falling back unseen index entries via `probe_worktree_stat`.
//! Dependencies & Triggers: Invoked by `status_walk::walk_worktree_unified`.
//! Responsibilities: Bounded thread pool dispatch, iterative subtree traversal, and directory scan.

use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_index::{IgnoreMatcher, IndexEntry};

use super::status_collect::{probe_worktree_stat, StatProbeConfig, StatProbeOutcome};
use super::status_untracked::{
    contains_untracked_file_scoped, read_scoped_dir_entries, ScannedDirEntry, MAX_WALK_WORKERS,
    PARALLEL_DIR_THRESHOLD,
};
use super::status_walk::{advance_entries_to, check_inline_entry_stat, TopDirTask};

enum WalkFrame {
    Enter(PathBuf, String, usize, usize),
    Leave(usize),
}

pub(super) struct ChunkWalkOutput {
    pub(super) untracked: Vec<String>,
    pub(super) stat_candidates: Vec<(usize, StatProbeOutcome)>,
}

struct UnifiedScratch {
    dir_entries: Vec<ScannedDirEntry>,
    path_buf: String,
    stack: Vec<WalkFrame>,
    untracked: Vec<String>,
    stat_candidates: Vec<(usize, StatProbeOutcome)>,
    dir_seen: Vec<bool>,
    base_offset: usize,
}

/// Walks top-level tracked directories in parallel chunks and merges per-chunk results.
pub(super) fn walk_top_unified(
    top_dirs: &[TopDirTask],
    stage_zero: &[&IndexEntry],
    ctx: (&IgnoreMatcher, &Path, StatProbeConfig),
) -> FractalResult<Vec<ChunkWalkOutput>> {
    if top_dirs.is_empty() {
        return Ok(Vec::new());
    }
    let (root_matcher, work_root, stat_cfg) = ctx;
    let workers = if top_dirs.len() >= PARALLEL_DIR_THRESHOLD {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, MAX_WALK_WORKERS)
            .min(top_dirs.len())
    } else {
        1
    };
    if workers <= 1 {
        let mut matcher = root_matcher.clone();
        return Ok(vec![walk_subtree_unified(
            top_dirs,
            stage_zero,
            (&mut matcher, work_root, stat_cfg),
        )?]);
    }

    let chunk_size = top_dirs.len().div_ceil(workers);
    let mut results = Vec::with_capacity(workers);
    std::thread::scope(|scope| -> FractalResult<()> {
        let mut handles = Vec::with_capacity(workers);
        for chunk in top_dirs.chunks(chunk_size) {
            handles.push(scope.spawn(move || {
                let mut local_matcher = root_matcher.clone();
                walk_subtree_unified(chunk, stage_zero, (&mut local_matcher, work_root, stat_cfg))
            }));
        }
        for handle in handles {
            let outcome = handle
                .join()
                .map_err(|_| FractalError::CorruptStore("unified walk worker panicked".into()))?;
            results.push(outcome?);
        }
        Ok(())
    })?;
    Ok(results)
}

fn walk_subtree_unified(
    roots: &[TopDirTask],
    stage_zero: &[&IndexEntry],
    ctx: (&mut IgnoreMatcher, &Path, StatProbeConfig),
) -> FractalResult<ChunkWalkOutput> {
    let (matcher, work_root, stat_cfg) = ctx;
    let base_rules = matcher.rule_count();
    let mut scratch = UnifiedScratch {
        dir_entries: Vec::with_capacity(128),
        path_buf: String::with_capacity(256),
        stack: Vec::with_capacity(32),
        untracked: Vec::new(),
        stat_candidates: Vec::new(),
        dir_seen: Vec::new(),
        base_offset: 0,
    };

    for root in roots {
        matcher.truncate_rules(base_rules);
        scratch.stack.clear();
        scratch.base_offset = root.start;
        scratch.dir_seen.clear();
        scratch.dir_seen.resize(root.end - root.start, false);
        scratch.stack.push(WalkFrame::Enter(
            root.path.clone(),
            root.relative.clone(),
            root.start,
            root.end,
        ));

        while let Some(frame) = scratch.stack.pop() {
            match frame {
                WalkFrame::Leave(saved_len) => matcher.truncate_rules(saved_len),
                WalkFrame::Enter(directory, relative, start, end) => {
                    process_unified_dir(
                        &directory,
                        &relative,
                        (stage_zero, (start, end), matcher, stat_cfg),
                        &mut scratch,
                    )?;
                }
            }
        }

        for (local_idx, &was_seen) in scratch.dir_seen.iter().enumerate() {
            if !was_seen {
                let global_idx = root.start + local_idx;
                let outcome = probe_worktree_stat(work_root, stage_zero[global_idx], stat_cfg);
                if !matches!(outcome, StatProbeOutcome::Clean) {
                    scratch.stat_candidates.push((global_idx, outcome));
                }
            }
        }
    }

    matcher.truncate_rules(base_rules);
    Ok(ChunkWalkOutput {
        untracked: scratch.untracked,
        stat_candidates: scratch.stat_candidates,
    })
}

fn process_unified_dir(
    directory: &Path,
    relative: &str,
    ctx: (
        &[&IndexEntry],
        (usize, usize),
        &mut IgnoreMatcher,
        StatProbeConfig,
    ),
    scratch: &mut UnifiedScratch,
) -> FractalResult<()> {
    let (stage_zero, range, matcher, stat_cfg) = ctx;
    let Some(saved) =
        read_scoped_dir_entries(directory, relative, matcher, &mut scratch.dir_entries)?
    else {
        return Ok(());
    };
    if saved != usize::MAX {
        scratch.stack.push(WalkFrame::Leave(saved));
    }

    scratch.path_buf.clear();
    scratch.path_buf.push_str(relative);
    scratch.path_buf.push('/');
    let base_len = scratch.path_buf.len();
    let (mut cursor, end) = range;

    for idx in 0..scratch.dir_entries.len() {
        let is_dir = scratch.dir_entries[idx].is_dir;
        scratch.path_buf.truncate(base_len);
        scratch
            .path_buf
            .push_str(&scratch.dir_entries[idx].file_name);

        if is_dir {
            if matcher.is_ignored_direct(&scratch.path_buf, true) {
                continue;
            }
            let dir_path = scratch.dir_entries[idx].dir_entry.path();
            let dir_rel = scratch.path_buf.clone();
            scratch.path_buf.push('/');
            advance_entries_to(stage_zero, (&mut cursor, end), &scratch.path_buf);
            let sub_end = cursor
                + stage_zero[cursor..end]
                    .partition_point(|entry| entry.path.starts_with(&scratch.path_buf));
            if cursor < sub_end {
                scratch
                    .stack
                    .push(WalkFrame::Enter(dir_path, dir_rel, cursor, sub_end));
                cursor = sub_end;
            } else if contains_untracked_file_scoped(&dir_path, &dir_rel, matcher)? {
                scratch.untracked.push(scratch.path_buf.clone());
            }
        } else {
            advance_entries_to(stage_zero, (&mut cursor, end), &scratch.path_buf);
            let is_tracked = cursor < end && stage_zero[cursor].path == scratch.path_buf.as_str();
            if is_tracked {
                let local_item = &scratch.dir_entries[idx];
                if !local_item.is_symlink
                    && check_inline_entry_stat(
                        &local_item.dir_entry,
                        stage_zero[cursor],
                        cursor,
                        stat_cfg,
                        &mut scratch.stat_candidates,
                    )
                {
                    scratch.dir_seen[cursor - scratch.base_offset] = true;
                }
                cursor += 1;
            } else if !matcher.is_ignored_direct(&scratch.path_buf, false) {
                scratch.untracked.push(scratch.path_buf.clone());
            }
        }
    }
    Ok(())
}
