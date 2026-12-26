//! Module: taxis_cmd::status_untracked_untr — Pathspec Pruning & `UNTR` Cache Reuse Helpers
//! File Path: src/bin/taxis_cmd/status_untracked_untr.rs
//! Architecture Role: Provides pathspec matching/pruning predicates and `UNTR` / FSMonitor
//!   directory reuse and stamp recording helpers for `status_untracked`.
//! Dependencies & Triggers: Submodule of `status_untracked`, re-exported to `status_collect`,
//!   `status_walk`, and `status_walk_subtree`.
//! Responsibilities: Pathspec prefix matching, `UNTR` subtree reuse, ignore-change propagation,
//!   and `UntrDirRecord` persistence assembly.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use fg_core::error::FractalResult;
use fg_index::{FastDirEntry, IgnoreMatcher, UntrDirRecord, UntrackedCache};

use super::super::repo_view::RepoView;
use super::super::status::{StatusEntry, UntrackedMode, CODE_UNTRACKED};
use super::super::status_sidecar::{is_untr_subtree_fresh, DirUntrStamp};
use super::super::status_walk_pool::run_dir_work_queue;
use super::{process_untracked_task, UntrackedDirTask, MAX_WALK_WORKERS};

/// Returns `true` if `path` matches at least one normalized pathspec (or if `pathspecs` is empty).
#[inline]
pub(in super::super) fn path_matches_pathspecs(path: &str, pathspecs: &[String]) -> bool {
    if pathspecs.is_empty() {
        return true;
    }
    for spec in pathspecs {
        if spec.is_empty() || path == spec.as_str() {
            return true;
        }
        if path.starts_with(spec.as_str()) && path.as_bytes().get(spec.len()) == Some(&b'/') {
            return true;
        }
    }
    false
}

/// Returns `true` if directory `dir_rel` (without trailing `/`) can contain or match any pathspec.
#[inline]
pub(in super::super) fn dir_intersects_pathspecs(dir_rel: &str, pathspecs: &[String]) -> bool {
    if pathspecs.is_empty() || dir_rel.is_empty() {
        return true;
    }
    for spec in pathspecs {
        if spec.is_empty() || dir_rel == spec.as_str() {
            return true;
        }
        if dir_rel.starts_with(spec.as_str()) && dir_rel.as_bytes().get(spec.len()) == Some(&b'/') {
            return true;
        }
        if spec.starts_with(dir_rel) && spec.as_bytes().get(dir_rel.len()) == Some(&b'/') {
            return true;
        }
    }
    false
}

/// Returns `true` if every descendant of `dir_rel` is matched by `pathspecs` (safe to collapse).
#[inline]
pub(in super::super) fn dir_fully_covered_by_pathspecs(
    dir_rel: &str,
    pathspecs: &[String],
) -> bool {
    if pathspecs.is_empty() {
        return true;
    }
    for spec in pathspecs {
        if spec.is_empty() || dir_rel == spec.as_str() {
            return true;
        }
        if dir_rel.starts_with(spec.as_str()) && dir_rel.as_bytes().get(spec.len()) == Some(&b'/') {
            return true;
        }
    }
    false
}

/// Options for standalone untracked discovery (used for conflict fallback and FSMonitor refreshes).
pub(in super::super) struct UntrackedScanOptions<'a> {
    pub(in super::super) tracked: &'a [&'a str],
    pub(in super::super) root_matcher: &'a Arc<IgnoreMatcher>,
    pub(in super::super) mode: UntrackedMode,
    pub(in super::super) pathspecs: &'a [String],
    pub(in super::super) prev_untr: Option<&'a UntrackedCache>,
    pub(in super::super) fsmon_dirty_dirs: Option<&'a std::collections::BTreeSet<String>>,
    pub(in super::super) record_untr: bool,
}

/// Output of standalone untracked discovery.
pub(in super::super) struct UntrackedScanOutput {
    pub(in super::super) entries: Vec<StatusEntry>,
    pub(in super::super) recorded_untr: Option<BTreeMap<String, UntrDirRecord>>,
}

pub(super) struct UntrackedWorkerState {
    pub(super) entries_buf: Vec<FastDirEntry>,
    pub(super) path_buf: String,
    pub(super) untracked: Vec<String>,
    pub(super) recorded: BTreeMap<String, UntrDirRecord>,
}

fn collect_cached_subtree_entries(
    rel_dir: &str,
    untr: &UntrackedCache,
    out_paths: &mut Vec<String>,
    out_records: &mut BTreeMap<String, UntrDirRecord>,
    record_untr: bool,
) {
    let Some(record) = untr.dirs.get(rel_dir) else {
        return;
    };
    out_paths.extend(record.untracked_entries.iter().cloned());
    if record_untr {
        out_records.insert(rel_dir.to_owned(), record.clone());
    }
    let mut child_rel = String::with_capacity(rel_dir.len() + 32);
    for sub in &record.subdirs {
        child_rel.clear();
        if !rel_dir.is_empty() {
            child_rel.push_str(rel_dir);
            child_rel.push('/');
        }
        child_rel.push_str(sub);
        collect_cached_subtree_entries(&child_rel, untr, out_paths, out_records, record_untr);
    }
}

pub(super) fn try_reuse_untr_dir(
    work_root: &Path,
    rel_path: &str,
    opts: &UntrackedScanOptions<'_>,
    state: &mut UntrackedWorkerState,
) -> bool {
    if opts.mode != UntrackedMode::Normal || !opts.pathspecs.is_empty() {
        return false;
    }
    let Some(prev_untr) = opts.prev_untr else {
        return false;
    };
    let can_reuse = if let Some(dirty_dirs) = opts.fsmon_dirty_dirs {
        !rel_path.is_empty()
            && !dirty_dirs.contains(rel_path)
            && prev_untr.dirs.contains_key(rel_path)
    } else {
        prev_untr.fs_mtime_verified && is_untr_subtree_fresh(work_root, rel_path, prev_untr)
    };
    if !can_reuse {
        return false;
    }
    collect_cached_subtree_entries(
        rel_path,
        prev_untr,
        &mut state.untracked,
        &mut state.recorded,
        opts.record_untr,
    );
    true
}

pub(super) fn did_local_gitignore_change(
    ancestor_changed: bool,
    prev_untr: Option<&UntrackedCache>,
    rel_path: &str,
    dir_stamp: Option<DirUntrStamp>,
) -> bool {
    if ancestor_changed {
        return true;
    }
    let Some(prev) = prev_untr else {
        return false;
    };
    match (prev.dirs.get(rel_path), dir_stamp) {
        (Some(prev_rec), Some(live)) => {
            live.gitignore_hash != prev_rec.local_gitignore_hash
                || live.gitignore_mtime_secs != prev_rec.local_gitignore_mtime_secs
                || live.gitignore_mtime_nanos != prev_rec.local_gitignore_mtime_nanos
        }
        _ => true,
    }
}

pub(super) fn record_untr_dir_stamp(
    recorded: &mut BTreeMap<String, UntrDirRecord>,
    rel_path: String,
    dir_stamp: Option<DirUntrStamp>,
    local_untracked: &[String],
    local_subdirs: Vec<String>,
    has_untracked_subdir: bool,
) {
    let Some(stamp) = dir_stamp else {
        return;
    };
    recorded.insert(
        rel_path,
        UntrDirRecord {
            dir_mtime_secs: stamp.dir_mtime_secs,
            dir_mtime_nanos: stamp.dir_mtime_nanos,
            local_gitignore_hash: stamp.gitignore_hash,
            local_gitignore_mtime_secs: stamp.gitignore_mtime_secs,
            local_gitignore_mtime_nanos: stamp.gitignore_mtime_nanos,
            untracked_entries: local_untracked.to_vec(),
            subdirs: local_subdirs,
            valid: !has_untracked_subdir,
        },
    );
}

/// Discovers untracked paths in parallel via multi-depth work-stealing and optional `UNTR` reuse.
pub(in super::super) fn find_untracked_entries(
    view: &RepoView,
    opts: &UntrackedScanOptions<'_>,
) -> FractalResult<UntrackedScanOutput> {
    if opts.mode == UntrackedMode::No {
        return Ok(UntrackedScanOutput {
            entries: Vec::new(),
            recorded_untr: None,
        });
    }
    let root_task = UntrackedDirTask {
        abs_path: view.work_root().to_path_buf(),
        rel_path: String::new(),
        start: 0,
        end: opts.tracked.len(),
        matcher: Arc::clone(opts.root_matcher),
        ancestor_ignore_changed: false,
    };
    let work_root = view.work_root();
    let worker_outputs = run_dir_work_queue(
        vec![root_task],
        MAX_WALK_WORKERS,
        None,
        || UntrackedWorkerState {
            entries_buf: Vec::with_capacity(64),
            path_buf: String::with_capacity(256),
            untracked: Vec::new(),
            recorded: BTreeMap::new(),
        },
        |task, state, spawned| process_untracked_task(work_root, task, opts, state, spawned),
    )?;

    let mut all_paths: Vec<String> = Vec::new();
    let mut merged_records = opts.record_untr.then(BTreeMap::new);
    for bucket in worker_outputs {
        all_paths.extend(bucket.untracked);
        if let Some(ref mut map) = merged_records {
            map.extend(bucket.recorded);
        }
    }
    let mut entries: Vec<StatusEntry> = all_paths
        .into_iter()
        .map(|path| StatusEntry::new(CODE_UNTRACKED, CODE_UNTRACKED, path))
        .collect();
    entries.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    Ok(UntrackedScanOutput {
        entries,
        recorded_untr: merged_records,
    })
}
