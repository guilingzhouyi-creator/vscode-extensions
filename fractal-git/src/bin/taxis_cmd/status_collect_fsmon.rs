//! Module: taxis_cmd::status_collect_fsmon — Daemon FSMonitor Fast-Path Gate & Delta Pass
//! File Path: src/bin/taxis_cmd/status_collect_fsmon.rs
//! Architecture Role: Evaluates daemon FSMonitor eligibility and runs incremental dirty-path
//!   stat probes plus `UNTR` dirty-directory untracked scans when safe.
//! Dependencies & Triggers: Submodule of `status_collect`.
//! Responsibilities: Case-insensitive/POSIX path matching, ignore/attribute control-file invalidation,
//!   safety gating, and bounded incremental worktree/untracked fast passes.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use fg_core::error::FractalResult;
use fg_index::{IgnoreMatcher, IndexEntry, UntrackedCache};

use super::super::daemon_fsmonitor::FsMonitorDelta;
use super::super::native_index::StatRefreshUpdate;
use super::super::repo_view::RepoView;
use super::super::status::{StatusEntry, StatusOptions, UntrackedMode};
use super::super::status_sidecar::collect_untr_entries;
use super::super::status_untracked::{find_untracked_entries, UntrackedScanOptions};
use super::hash::resolve_stat_candidates_with_refresh;
use super::{probe_worktree_stat, StatProbeConfig, StatProbeOutcome};

const MAX_FSMONITOR_DIRTY_ENTRIES: usize = 512;

pub(super) fn fsmonitor_path_matches_entry(staged_path: &str, dirty_paths: &[String]) -> bool {
    for dirty in dirty_paths {
        #[cfg(windows)]
        {
            if staged_path.eq_ignore_ascii_case(dirty.as_str()) {
                return true;
            }
            if staged_path.as_bytes().get(dirty.len()) == Some(&b'/')
                && staged_path
                    .as_bytes()
                    .get(..dirty.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(dirty.as_bytes()))
            {
                return true;
            }
        }
        #[cfg(not(windows))]
        {
            if staged_path == dirty.as_str() {
                return true;
            }
            if staged_path.starts_with(dirty.as_str())
                && staged_path.as_bytes().get(dirty.len()) == Some(&b'/')
            {
                return true;
            }
        }
    }
    false
}

pub(super) fn path_touches_control_file(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    #[cfg(windows)]
    {
        base.eq_ignore_ascii_case(".gitignore") || base.eq_ignore_ascii_case(".gitattributes")
    }
    #[cfg(not(windows))]
    {
        base == ".gitignore" || base == ".gitattributes"
    }
}

pub(super) fn untr_contains_dir_key(untr: &UntrackedCache, candidate: &str) -> bool {
    #[cfg(windows)]
    {
        untr.dirs.contains_key(candidate)
            || untr
                .dirs
                .keys()
                .any(|key| key.eq_ignore_ascii_case(candidate))
    }
    #[cfg(not(windows))]
    {
        untr.dirs.contains_key(candidate)
    }
}

pub(super) struct FsMonitorGate<'a> {
    pub(super) work_root: &'a Path,
    pub(super) options: &'a StatusOptions,
    pub(super) has_conflicts: bool,
    pub(super) prev_instance_id: u64,
    pub(super) prev_epoch: u64,
    pub(super) delta: Option<&'a FsMonitorDelta>,
    pub(super) prev_untr: Option<&'a UntrackedCache>,
    pub(super) global_exclude_hash: [u8; 32],
}

pub(super) fn can_use_fsmonitor_fast_path(gate: &FsMonitorGate<'_>) -> bool {
    if !gate.options.pathspecs.is_empty()
        || gate.has_conflicts
        || gate.options.untracked == UntrackedMode::All
        || gate.prev_instance_id == 0
        || gate.prev_epoch == 0
    {
        return false;
    }
    let Some(fs_delta) = gate.delta else {
        return false;
    };
    if !fs_delta.active
        || fs_delta.full_rescan_required
        || fs_delta.monitor_instance_id == 0
        || fs_delta.monitor_instance_id != gate.prev_instance_id
        || fs_delta.dirty_paths.len() + fs_delta.dirty_dirs.len() >= MAX_FSMONITOR_DIRTY_ENTRIES
    {
        return false;
    }
    let Some(untr) = gate.prev_untr else {
        return false;
    };
    if untr.global_exclude_hash != gate.global_exclude_hash || !untr.dirs.contains_key("") {
        return false;
    }
    !fs_delta.dirty_paths.iter().any(|path| {
        path_touches_control_file(path)
            || gate.work_root.join(path).is_dir()
            || untr_contains_dir_key(untr, path)
    })
}

pub(super) struct WorktreePassOutcome {
    pub(super) worktree_entries: Vec<(String, StatusEntry)>,
    pub(super) untracked_entries: Vec<StatusEntry>,
    pub(super) refreshed_clean: Vec<StatRefreshUpdate>,
    pub(super) next_untr: Option<UntrackedCache>,
}

pub(super) fn run_fsmonitor_fast_pass(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    options: &StatusOptions,
    stat_cfg: StatProbeConfig,
    delta: &FsMonitorDelta,
    prev_untr: &UntrackedCache,
    global_exclude_hash: [u8; 32],
) -> FractalResult<WorktreePassOutcome> {
    let mut candidates: Vec<(usize, StatProbeOutcome)> = Vec::new();
    if !delta.dirty_paths.is_empty() {
        for (idx, staged) in stage_zero.iter().enumerate() {
            if fsmonitor_path_matches_entry(&staged.path, &delta.dirty_paths) {
                let outcome = probe_worktree_stat(view.work_root(), staged, stat_cfg);
                if !matches!(outcome, StatProbeOutcome::Clean) {
                    candidates.push((idx, outcome));
                }
            }
        }
    }
    let resolved = resolve_stat_candidates_with_refresh(view, stage_zero, candidates, stat_cfg)?;

    if options.untracked == UntrackedMode::No {
        return Ok(WorktreePassOutcome {
            worktree_entries: resolved.entries,
            untracked_entries: Vec::new(),
            refreshed_clean: resolved.refreshed_clean,
            next_untr: Some(prev_untr.clone()),
        });
    }

    if delta.dirty_paths.is_empty() && delta.dirty_dirs.is_empty() {
        return Ok(WorktreePassOutcome {
            worktree_entries: resolved.entries,
            untracked_entries: collect_untr_entries(prev_untr),
            refreshed_clean: resolved.refreshed_clean,
            next_untr: Some(prev_untr.clone()),
        });
    }

    let root_matcher = Arc::new(IgnoreMatcher::load_root(view.git_dir(), view.work_root())?);
    let tracked_paths: Vec<&str> = stage_zero.iter().map(|entry| entry.path.as_str()).collect();
    let dirty_dir_set: BTreeSet<String> = delta.dirty_dirs.iter().cloned().collect();
    let scan_out = find_untracked_entries(
        view,
        &UntrackedScanOptions {
            tracked: &tracked_paths,
            root_matcher: &root_matcher,
            mode: UntrackedMode::Normal,
            pathspecs: &options.pathspecs,
            prev_untr: Some(prev_untr),
            fsmon_dirty_dirs: Some(&dirty_dir_set),
            record_untr: true,
        },
    )?;
    let next_untr = scan_out.recorded_untr.map(|dirs| UntrackedCache {
        fs_mtime_verified: prev_untr.fs_mtime_verified,
        global_exclude_hash,
        dirs,
    });
    Ok(WorktreePassOutcome {
        worktree_entries: resolved.entries,
        untracked_entries: scan_out.entries,
        refreshed_clean: resolved.refreshed_clean,
        next_untr,
    })
}
