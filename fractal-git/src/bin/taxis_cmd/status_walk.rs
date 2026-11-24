//! Module: taxis_cmd::status_walk — Single-Pass Parallel Worktree & Stat Walk Coordinator
//! File Path: src/bin/taxis_cmd/status_walk.rs
//! Architecture Role: Scans repository root entries, probes unvisited root-level staged gaps,
//!   and dispatches top-level subtree tasks to parallel workers so Windows NTFS avoids double
//!   full-tree filesystem walks.
//! Dependencies & Triggers: Consumed by `status_collect::collect_status_with_untracked`.
//! Responsibilities: Root scan coordination, gap fallback, and shared inline stat-probe helpers.

use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::FractalResult;
use fg_core::models::FileMode;
use fg_index::{IgnoreMatcher, IndexEntry};

use super::repo_view::RepoView;
use super::status::{StatusEntry, CODE_UNTRACKED};
use super::status_collect::{
    classify_stat_metadata, probe_worktree_stat, stat_probe_config, StatProbeConfig,
    StatProbeOutcome,
};
use super::status_untracked::{
    contains_untracked_file_scoped, read_dir_entries_raw, ScannedDirEntry,
};
use super::status_walk_subtree::walk_top_unified;

/// Combined result of one single-pass worktree traversal.
pub(super) struct UnifiedWalkOutcome {
    pub(super) stat_candidates: Vec<(usize, StatProbeOutcome)>,
    pub(super) untracked: Vec<StatusEntry>,
}

pub(super) struct TopDirTask {
    pub(super) path: PathBuf,
    pub(super) relative: String,
    pub(super) start: usize,
    pub(super) end: usize,
}

struct RootScanOutput {
    top_dirs: Vec<TopDirTask>,
    untracked: Vec<String>,
    stat_candidates: Vec<(usize, StatProbeOutcome)>,
    matched_root_indices: Vec<usize>,
}

/// Walks the worktree once in parallel, validating tracked `DirEntry::metadata()` inline while
/// collecting untracked paths and falling back unvisited entries to `probe_worktree_stat`.
pub(super) fn walk_worktree_unified(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    root_matcher: &IgnoreMatcher,
) -> FractalResult<UnifiedWalkOutcome> {
    let stat_cfg = stat_probe_config(view);
    let mut root_local_matcher = root_matcher.clone();
    let root_out = scan_root_unified(
        view.work_root(),
        stage_zero,
        &mut root_local_matcher,
        stat_cfg,
    )?;

    let mut stat_candidates = root_out.stat_candidates;
    probe_root_gaps(
        view.work_root(),
        stage_zero,
        &root_out.top_dirs,
        (
            &root_out.matched_root_indices,
            stat_cfg,
            &mut stat_candidates,
        ),
    );

    let mut paths = root_out.untracked;
    for part in walk_top_unified(
        &root_out.top_dirs,
        stage_zero,
        (root_matcher, view.work_root(), stat_cfg),
    )? {
        paths.extend(part.untracked);
        stat_candidates.extend(part.stat_candidates);
    }

    let mut untracked: Vec<StatusEntry> = paths
        .into_iter()
        .map(|path| StatusEntry::new(CODE_UNTRACKED, CODE_UNTRACKED, path))
        .collect();
    untracked.sort_unstable_by(|a, b| a.path.cmp(&b.path));

    Ok(UnifiedWalkOutcome {
        stat_candidates,
        untracked,
    })
}

fn probe_root_gaps(
    work_root: &Path,
    stage_zero: &[&IndexEntry],
    top_dirs: &[TopDirTask],
    ctx: (
        &[usize],
        StatProbeConfig,
        &mut Vec<(usize, StatProbeOutcome)>,
    ),
) {
    let (matched_root_indices, cfg, stat_candidates) = ctx;
    let mut matched_cursor = 0usize;
    let mut gap_start = 0usize;
    for dir_task in top_dirs {
        probe_gap_range(
            work_root,
            stage_zero,
            (gap_start, dir_task.start),
            (matched_root_indices, &mut matched_cursor, cfg),
            stat_candidates,
        );
        gap_start = dir_task.end;
    }
    probe_gap_range(
        work_root,
        stage_zero,
        (gap_start, stage_zero.len()),
        (matched_root_indices, &mut matched_cursor, cfg),
        stat_candidates,
    );
}

fn probe_gap_range(
    work_root: &Path,
    stage_zero: &[&IndexEntry],
    range: (usize, usize),
    ctx: (&[usize], &mut usize, StatProbeConfig),
    stat_candidates: &mut Vec<(usize, StatProbeOutcome)>,
) {
    let (start, end) = range;
    let (matched, matched_cursor, cfg) = ctx;
    for (offset, staged) in stage_zero[start..end].iter().enumerate() {
        let idx = start + offset;
        while *matched_cursor < matched.len() && matched[*matched_cursor] < idx {
            *matched_cursor += 1;
        }
        if *matched_cursor < matched.len() && matched[*matched_cursor] == idx {
            *matched_cursor += 1;
            continue;
        }
        let outcome = probe_worktree_stat(work_root, staged, cfg);
        if !matches!(outcome, StatProbeOutcome::Clean) {
            stat_candidates.push((idx, outcome));
        }
    }
}

#[inline]
pub(super) fn advance_entries_to(entries: &[&IndexEntry], span: (&mut usize, usize), target: &str) {
    let (cursor, end) = span;
    while *cursor < end && entries[*cursor].path.as_str() < target {
        *cursor += 1;
    }
}

#[inline]
pub(super) fn check_inline_entry_stat(
    dir_entry: &fs::DirEntry,
    staged: &IndexEntry,
    idx: usize,
    stat_cfg: StatProbeConfig,
    stat_candidates: &mut Vec<(usize, StatProbeOutcome)>,
) -> bool {
    if staged.mode == FileMode::Gitlink || staged.skip_worktree {
        return true;
    }
    let Ok(metadata) = dir_entry.metadata() else {
        return false;
    };
    let outcome = classify_stat_metadata(staged, &metadata, stat_cfg);
    if !matches!(outcome, StatProbeOutcome::Clean) {
        stat_candidates.push((idx, outcome));
    }
    true
}

fn scan_root_unified(
    work_root: &Path,
    stage_zero: &[&IndexEntry],
    matcher: &mut IgnoreMatcher,
    stat_cfg: StatProbeConfig,
) -> FractalResult<RootScanOutput> {
    let mut out = RootScanOutput {
        top_dirs: Vec::new(),
        untracked: Vec::new(),
        stat_candidates: Vec::new(),
        matched_root_indices: Vec::new(),
    };
    let mut entries: Vec<ScannedDirEntry> = Vec::with_capacity(64);
    if read_dir_entries_raw(work_root, &mut entries)?.is_none() {
        return Ok(out);
    }

    let mut prefix_buf = String::with_capacity(64);
    let mut cursor = 0usize;
    let end = stage_zero.len();
    for item in entries {
        if item.is_dir {
            if matcher.is_ignored(&item.file_name, true) {
                continue;
            }
            let path = item.dir_entry.path();
            prefix_buf.clear();
            prefix_buf.push_str(&item.file_name);
            prefix_buf.push('/');
            advance_entries_to(stage_zero, (&mut cursor, end), &prefix_buf);
            let sub_end = cursor
                + stage_zero[cursor..end]
                    .partition_point(|entry| entry.path.starts_with(&prefix_buf));
            if cursor < sub_end {
                out.top_dirs.push(TopDirTask {
                    path,
                    relative: item.file_name,
                    start: cursor,
                    end: sub_end,
                });
                cursor = sub_end;
            } else if contains_untracked_file_scoped(&path, &item.file_name, matcher)? {
                out.untracked.push(prefix_buf.clone());
            }
        } else {
            advance_entries_to(stage_zero, (&mut cursor, end), &item.file_name);
            let is_tracked = cursor < end && stage_zero[cursor].path == item.file_name.as_str();
            if is_tracked {
                if !item.is_symlink
                    && check_inline_entry_stat(
                        &item.dir_entry,
                        stage_zero[cursor],
                        cursor,
                        stat_cfg,
                        &mut out.stat_candidates,
                    )
                {
                    out.matched_root_indices.push(cursor);
                }
                cursor += 1;
            } else if !matcher.is_ignored(&item.file_name, false) {
                out.untracked.push(item.file_name);
            }
        }
    }
    Ok(out)
}
