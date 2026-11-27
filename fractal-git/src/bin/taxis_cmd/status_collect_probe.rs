//! Module: taxis_cmd::status_collect_probe — Parallel Worktree `lstat` Probing
//! File Path: src/bin/taxis_cmd/status_collect_probe.rs
//! Architecture Role: Loads repo stat-probe configuration and executes bounded multi-threaded
//!   `symlink_metadata` candidate collection over stage-0 index entries.
//! Dependencies & Triggers: Submodule of `status_collect`, re-exported to `status_walk` and
//!   `diff_worktree`.
//! Responsibilities: `core.trustctime`/attribute config lookup, single-entry `lstat` probing,
//!   and parallel pathspec-filtered chunk collection.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::FileMode;
use fg_index::{IgnoreMatcher, IndexEntry, UntrackedCache};

use super::super::native_index::StagingIndex;
use super::super::repo_view::RepoView;
use super::super::status::{StatusOptions, UntrackedMode};
use super::super::status_sidecar::verify_or_probe_mtime_reliability;
use super::super::status_untracked::{
    find_untracked_entries, path_matches_pathspecs, UntrackedScanOptions,
};
use super::super::status_walk::{walk_worktree_unified, UnifiedWalkConfig};
use super::fsmon::WorktreePassOutcome;
use super::hash::resolve_stat_candidates_with_refresh;
use super::stat::classify_stat_metadata;
use super::{
    has_symlink_ancestor, has_symlink_ancestor_memoized, is_missing_or_not_dir, StatProbeConfig,
    StatProbeOutcome,
};

const PARALLEL_STAT_THRESHOLD: usize = 128;
const MAX_STAT_WORKERS: usize = 8;

pub(in super::super) fn probe_worktree_stat(
    work_root: &Path,
    staged: &IndexEntry,
    cfg: StatProbeConfig,
) -> StatProbeOutcome {
    probe_worktree_stat_inner(work_root, staged, cfg, None)
}

fn probe_worktree_stat_inner<'a>(
    work_root: &Path,
    staged: &'a IndexEntry,
    cfg: StatProbeConfig,
    symlink_cache: Option<(&mut HashSet<&'a str>, &mut PathBuf)>,
) -> StatProbeOutcome {
    if staged.mode == FileMode::Gitlink || staged.skip_worktree {
        return StatProbeOutcome::Clean;
    }
    let has_symlink = match symlink_cache {
        Some((verified_dirs, cursor)) => {
            has_symlink_ancestor_memoized(work_root, &staged.path, verified_dirs, cursor)
        }
        None => has_symlink_ancestor(work_root, &staged.path),
    };
    if has_symlink {
        return StatProbeOutcome::Missing;
    }
    let absolute = work_root.join(&staged.path);
    let metadata = match fs::symlink_metadata(&absolute) {
        Ok(found) => found,
        Err(io_err) if is_missing_or_not_dir(&io_err) => {
            return StatProbeOutcome::Missing;
        }
        Err(io_err) => return StatProbeOutcome::IoError(io_err),
    };
    if metadata.file_type().is_dir() {
        return StatProbeOutcome::Missing;
    }
    classify_stat_metadata(staged, &metadata, cfg)
}

fn load_trust_ctime(view: &RepoView) -> bool {
    match view.conf_value("core", None, "trustctime") {
        Some(raw) => !matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "false" | "no" | "off" | "0"
        ),
        None => true,
    }
}

fn repo_has_attributes(view: &RepoView) -> bool {
    view.work_root().join(".gitattributes").is_file()
        || view.common_dir().join("info").join("attributes").is_file()
}

pub(in super::super) fn stat_probe_config(view: &RepoView) -> StatProbeConfig {
    StatProbeConfig {
        trust_exec: view.config().trust_executable_bit(),
        trust_ctime: load_trust_ctime(view),
        allow_size_shortcut: view.config().auto_crlf() == fg_index::AutoCrlf::False
            && !repo_has_attributes(view),
        index_timestamp: view.index_file_timestamp_nanos(),
    }
}

fn probe_indexed_chunk(
    work_root: &Path,
    stage_zero: &[&IndexEntry],
    indices: &[usize],
    cfg: StatProbeConfig,
) -> Vec<(usize, StatProbeOutcome)> {
    let mut candidates = Vec::new();
    let mut verified_dirs: HashSet<&str> = HashSet::with_capacity(indices.len().min(64));
    let mut dir_cursor = PathBuf::with_capacity(work_root.as_os_str().len() + 128);
    for &idx in indices {
        let outcome = probe_worktree_stat_inner(
            work_root,
            stage_zero[idx],
            cfg,
            Some((&mut verified_dirs, &mut dir_cursor)),
        );
        if !matches!(outcome, StatProbeOutcome::Clean) {
            candidates.push((idx, outcome));
        }
    }
    candidates
}

pub(in super::super) fn collect_stat_candidates(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
) -> FractalResult<Vec<(usize, StatProbeOutcome)>> {
    collect_stat_candidates_filtered(view, stage_zero, &[])
}

pub(super) fn collect_stat_candidates_filtered(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    pathspecs: &[String],
) -> FractalResult<Vec<(usize, StatProbeOutcome)>> {
    let indices: Vec<usize> = stage_zero
        .iter()
        .enumerate()
        .filter(|(_, staged)| path_matches_pathspecs(&staged.path, pathspecs))
        .map(|(idx, _)| idx)
        .collect();
    if indices.is_empty() {
        return Ok(Vec::new());
    }
    let work_root = view.work_root();
    let cfg = stat_probe_config(view);
    if indices.len() < PARALLEL_STAT_THRESHOLD {
        return Ok(probe_indexed_chunk(work_root, stage_zero, &indices, cfg));
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_STAT_WORKERS);
    fg_pools::try_run_morsel_parallel(&indices, 64, workers, |_, chunk| {
        probe_indexed_chunk(work_root, stage_zero, chunk, cfg)
    })
    .map_err(|msg| FractalError::CorruptStore(msg.to_owned()))
}

pub(super) fn run_standard_worktree_pass(
    view: &RepoView,
    index: &StagingIndex,
    stage_zero: &[&IndexEntry],
    options: &StatusOptions,
    stat_cfg: StatProbeConfig,
    prev_untr: Option<&UntrackedCache>,
    global_exclude_hash: [u8; 32],
) -> FractalResult<WorktreePassOutcome> {
    let has_conflicts = stage_zero.len() < index.entries().len();
    let record_untr = options.untracked == UntrackedMode::Normal
        && options.pathspecs.is_empty()
        && !has_conflicts;

    if options.untracked != UntrackedMode::No && !has_conflicts {
        let root_matcher = Arc::new(IgnoreMatcher::load_root(view.git_dir(), view.work_root())?);
        let walk_outcome = walk_worktree_unified(&UnifiedWalkConfig {
            work_root: view.work_root(),
            stage_zero,
            root_matcher: &root_matcher,
            stat_cfg,
            untracked_mode: options.untracked,
            pathspecs: &options.pathspecs,
            record_untr,
        })?;
        let resolved = resolve_stat_candidates_with_refresh(
            view,
            stage_zero,
            walk_outcome.stat_candidates,
            stat_cfg,
        )?;
        let next_untr = walk_outcome.recorded_untr.map(|dirs| UntrackedCache {
            fs_mtime_verified: verify_or_probe_mtime_reliability(view, prev_untr),
            global_exclude_hash,
            dirs,
        });
        return Ok(WorktreePassOutcome {
            worktree_entries: resolved.entries,
            untracked_entries: walk_outcome.untracked,
            refreshed_clean: resolved.refreshed_clean,
            next_untr,
        });
    }

    let candidates = collect_stat_candidates_filtered(view, stage_zero, &options.pathspecs)?;
    let resolved = resolve_stat_candidates_with_refresh(view, stage_zero, candidates, stat_cfg)?;

    let untracked_entries = if options.untracked != UntrackedMode::No {
        let mut all_paths: Vec<&str> = index.entries().iter().map(|e| e.path.as_str()).collect();
        if !all_paths.windows(2).all(|pair| pair[0] <= pair[1]) {
            all_paths.sort_unstable();
        }
        all_paths.dedup();
        let root_matcher = Arc::new(IgnoreMatcher::load_root(view.git_dir(), view.work_root())?);
        let reusable_untr = prev_untr.filter(|u| u.global_exclude_hash == global_exclude_hash);
        find_untracked_entries(
            view,
            &UntrackedScanOptions {
                tracked: &all_paths,
                root_matcher: &root_matcher,
                mode: options.untracked,
                pathspecs: &options.pathspecs,
                prev_untr: reusable_untr,
                fsmon_dirty_dirs: None,
                record_untr: false,
            },
        )?
        .entries
    } else {
        Vec::new()
    };

    Ok(WorktreePassOutcome {
        worktree_entries: resolved.entries,
        untracked_entries,
        refreshed_clean: resolved.refreshed_clean,
        next_untr: None,
    })
}
