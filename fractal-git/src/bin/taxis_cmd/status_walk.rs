//! Module: taxis_cmd::status_walk — Single-Pass Parallel Worktree & Stat Walk Coordinator
//! File Path: src/bin/taxis_cmd/status_walk.rs
//! Architecture Role: Coordinates single-pass parallel worktree traversal using `FastDirEntry`
//!   (`FindFirstFileExW` on Windows), multi-depth work-stealing (`status_walk_subtree`), pathspec
//!   pruning, `-unormal`/`-uall` semantics, and `UNTR` directory recording.
//! Dependencies & Triggers: Consumed by `status_collect::collect_status_entries_with_options`.
//! Responsibilities: Root scan setup, shared `AtomicBool` seen tracking, inline stat checks,
//!   and unseen staged gap probing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use fg_core::error::FractalResult;
use fg_core::models::FileMode;
use fg_index::{FastDirEntry, IgnoreMatcher, IndexEntry, UntrDirRecord};

use super::status::{StatusEntry, UntrackedMode, CODE_UNTRACKED};
#[cfg(windows)]
use super::status_collect::classify_fast_dir_entry;
use super::status_collect::{probe_worktree_stat, StatProbeConfig, StatProbeOutcome};
use super::status_untracked::path_matches_pathspecs;
use super::status_walk_subtree::walk_dirs_parallel;

/// Configuration bundle for one unified single-pass worktree traversal.
pub(super) struct UnifiedWalkConfig<'a> {
    pub(super) work_root: &'a Path,
    pub(super) stage_zero: &'a [&'a IndexEntry],
    pub(super) root_matcher: &'a Arc<IgnoreMatcher>,
    pub(super) stat_cfg: StatProbeConfig,
    pub(super) untracked_mode: UntrackedMode,
    pub(super) pathspecs: &'a [String],
    pub(super) record_untr: bool,
}

/// Combined result of one single-pass worktree traversal.
pub(super) struct UnifiedWalkOutcome {
    pub(super) stat_candidates: Vec<(usize, StatProbeOutcome)>,
    pub(super) untracked: Vec<StatusEntry>,
    pub(super) recorded_untr: Option<BTreeMap<String, UntrDirRecord>>,
}

/// One queued directory traversal unit for the multi-depth work-stealing pool.
pub(super) struct DirWalkTask {
    pub(super) abs_path: PathBuf,
    pub(super) rel_path: String,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) matcher: Arc<IgnoreMatcher>,
}

/// Walks the worktree once via multi-depth work-stealing, validating tracked entries inline
/// (zero extra `stat` syscalls on Windows) and probing any unseen matching staged entries.
pub(super) fn walk_worktree_unified(
    cfg: &UnifiedWalkConfig<'_>,
) -> FractalResult<UnifiedWalkOutcome> {
    let seen: Vec<AtomicBool> = (0..cfg.stage_zero.len())
        .map(|_| AtomicBool::new(false))
        .collect();
    let root_task = DirWalkTask {
        abs_path: cfg.work_root.to_path_buf(),
        rel_path: String::new(),
        start: 0,
        end: cfg.stage_zero.len(),
        matcher: Arc::clone(cfg.root_matcher),
    };

    let worker_parts = walk_dirs_parallel(root_task, cfg, &seen)?;

    let mut stat_candidates: Vec<(usize, StatProbeOutcome)> = Vec::new();
    let mut untracked_paths: Vec<String> = Vec::new();
    let mut recorded_untr = cfg.record_untr.then(BTreeMap::new);

    for part in worker_parts {
        stat_candidates.extend(part.stat_candidates);
        untracked_paths.extend(part.untracked);
        if let Some(ref mut map) = recorded_untr {
            map.extend(part.recorded_untr);
        }
    }

    probe_unseen_staged(cfg, &seen, &mut stat_candidates);

    let mut untracked: Vec<StatusEntry> = untracked_paths
        .into_iter()
        .map(|path| StatusEntry::new(CODE_UNTRACKED, CODE_UNTRACKED, path))
        .collect();
    untracked.sort_unstable_by(|left, right| left.path.cmp(&right.path));

    Ok(UnifiedWalkOutcome {
        stat_candidates,
        untracked,
        recorded_untr,
    })
}

fn probe_unseen_staged(
    cfg: &UnifiedWalkConfig<'_>,
    seen: &[AtomicBool],
    stat_candidates: &mut Vec<(usize, StatProbeOutcome)>,
) {
    for (idx, staged) in cfg.stage_zero.iter().enumerate() {
        if seen[idx].load(Ordering::Relaxed) {
            continue;
        }
        if !path_matches_pathspecs(&staged.path, cfg.pathspecs) {
            continue;
        }
        let outcome = probe_worktree_stat(cfg.work_root, staged, cfg.stat_cfg);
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

/// Validates a tracked entry encountered during directory enumeration without extra syscalls on Windows.
#[inline]
pub(super) fn check_inline_fast_entry(
    work_root: &Path,
    entry: &FastDirEntry,
    staged: &IndexEntry,
    idx: usize,
    stat_cfg: StatProbeConfig,
    stat_candidates: &mut Vec<(usize, StatProbeOutcome)>,
) -> bool {
    if staged.mode == FileMode::Gitlink || staged.skip_worktree {
        return true;
    }
    #[cfg(windows)]
    {
        let _ = work_root;
        if entry.is_symlink {
            return false;
        }
        let outcome = classify_fast_dir_entry(staged, entry, stat_cfg);
        if !matches!(outcome, StatProbeOutcome::Clean) {
            stat_candidates.push((idx, outcome));
        }
        true
    }
    #[cfg(not(windows))]
    {
        let _ = entry;
        let outcome = probe_worktree_stat(work_root, staged, stat_cfg);
        if !matches!(outcome, StatProbeOutcome::Clean) {
            stat_candidates.push((idx, outcome));
        }
        true
    }
}
