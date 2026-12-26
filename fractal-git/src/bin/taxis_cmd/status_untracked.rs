//! Module: taxis_cmd::status_untracked — Fast Untracked Worktree Path Discovery
//! File Path: src/bin/taxis_cmd/status_untracked.rs
//! Architecture Role: Discovers untracked files and collapsed directory records under scoped
//!   `.gitignore` rules using `fg_index::for_each_dir_entry_fast` (`FindFirstFileExW` on Windows),
//!   multi-depth work-stealing (`status_walk_pool`), and zero-sort early-exit directory probing.
//! Dependencies & Triggers: Consumed by `status_collect`, `status_walk`, and `status_walk_subtree`.
//! Responsibilities: Fast directory enumeration, pathspec pruning predicates, `Arc<IgnoreMatcher>`
//!   scoping, and `-unormal` vs `-uall` untracked discovery with optional `UNTR` reuse.

use std::io::ErrorKind;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use fg_core::error::{FractalError, FractalResult};
use fg_index::{for_each_dir_entry_fast, FastDirEntry, IgnoreMatcher};

use super::status::UntrackedMode;
use super::status_sidecar::read_dir_untr_stamp;
use super::status_walk_pool::run_dir_work_queue;

#[path = "status_untracked_untr.rs"]
mod untr;
use untr::{
    did_local_gitignore_change, record_untr_dir_stamp, try_reuse_untr_dir, UntrackedWorkerState,
};
pub(super) use untr::{
    dir_fully_covered_by_pathspecs, dir_intersects_pathspecs, find_untracked_entries,
    path_matches_pathspecs, UntrackedScanOptions,
};

pub(super) const SCAN_SKIP_NAMES: [&str; 2] = [".git", ".taxis"];
pub(super) const MAX_WALK_WORKERS: usize = 8;

/// Canonical Git tree ordering where directory names compare as if terminated by `/`.
pub(super) fn cmp_canonical_entry(left: (&str, bool), right: (&str, bool)) -> std::cmp::Ordering {
    let (a_name, a_dir) = left;
    let (b_name, b_dir) = right;
    let (a_bytes, b_bytes) = (a_name.as_bytes(), b_name.as_bytes());
    let shared = a_bytes.len().min(b_bytes.len());
    match a_bytes[..shared].cmp(&b_bytes[..shared]) {
        std::cmp::Ordering::Equal => {
            let a_next = a_bytes.get(shared).copied().or(a_dir.then_some(b'/'));
            let b_next = b_bytes.get(shared).copied().or(b_dir.then_some(b'/'));
            a_next.cmp(&b_next)
        }
        other => other,
    }
}

/// Reads all immediate non-VCS entries of `directory` using `for_each_dir_entry_fast` and sorts
/// canonically. Returns `Ok(None)` if missing, or `Ok(Some(has_gitignore))`.
pub(super) fn read_dir_entries_fast_sorted(
    directory: &Path,
    entries_buf: &mut Vec<FastDirEntry>,
) -> FractalResult<Option<bool>> {
    entries_buf.clear();
    let mut has_gitignore = false;
    let scan_result = for_each_dir_entry_fast(directory, |entry| {
        if SCAN_SKIP_NAMES.contains(&entry.name.as_str()) {
            return ControlFlow::Continue(());
        }
        if !entry.is_dir && entry.name == ".gitignore" {
            has_gitignore = true;
        }
        entries_buf.push(entry);
        ControlFlow::Continue(())
    });
    match scan_result {
        Ok(()) => {}
        Err(io_err) if io_err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(io_err) => return Err(FractalError::Io(io_err)),
    }
    entries_buf.sort_unstable_by(|left, right| {
        cmp_canonical_entry((&left.name, left.is_dir), (&right.name, right.is_dir))
    });
    Ok(Some(has_gitignore))
}

/// Returns `parent_matcher` via O(1) `Arc::clone` when `has_gitignore == false`, or clones and
/// appends `<directory>/.gitignore` rules when present.
pub(super) fn resolve_scoped_matcher(
    directory: &Path,
    relative: &str,
    has_gitignore: bool,
    parent_matcher: &Arc<IgnoreMatcher>,
) -> FractalResult<Arc<IgnoreMatcher>> {
    if !has_gitignore {
        return Ok(Arc::clone(parent_matcher));
    }
    let mut scoped = (**parent_matcher).clone();
    scoped.add_file(&directory.join(".gitignore"), relative)?;
    Ok(Arc::new(scoped))
}

/// Loads optional `<directory>/.gitignore` before an unsorted streaming scan.
fn resolve_matcher_probing_gitignore(
    directory: &Path,
    relative: &str,
    parent_matcher: &Arc<IgnoreMatcher>,
) -> FractalResult<Arc<IgnoreMatcher>> {
    let ignore_path = directory.join(".gitignore");
    if !ignore_path.is_file() {
        return Ok(Arc::clone(parent_matcher));
    }
    let mut scoped = (**parent_matcher).clone();
    scoped.add_file(&ignore_path, relative)?;
    Ok(Arc::new(scoped))
}

struct ProbeDirTask {
    abs_path: PathBuf,
    rel_path: String,
    matcher: Arc<IgnoreMatcher>,
}

fn scan_untracked_probe_dir(
    task: ProbeDirTask,
    path_buf: &mut String,
    stop_flag: Option<&AtomicBool>,
    child_dirs: &mut Vec<ProbeDirTask>,
) -> FractalResult<bool> {
    if stop_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Ok(true);
    }
    let matcher = resolve_matcher_probing_gitignore(&task.abs_path, &task.rel_path, &task.matcher)?;
    path_buf.clear();
    path_buf.push_str(&task.rel_path);
    path_buf.push('/');
    let base_len = path_buf.len();
    let mut found = false;

    let scan_result = for_each_dir_entry_fast(&task.abs_path, |entry| {
        if stop_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            found = true;
            return ControlFlow::Break(());
        }
        if SCAN_SKIP_NAMES.contains(&entry.name.as_str()) {
            return ControlFlow::Continue(());
        }
        path_buf.truncate(base_len);
        path_buf.push_str(&entry.name);
        if entry.is_dir {
            if !matcher.is_ignored_direct(path_buf, true) {
                child_dirs.push(ProbeDirTask {
                    abs_path: task.abs_path.join(&entry.name),
                    rel_path: path_buf.clone(),
                    matcher: Arc::clone(&matcher),
                });
            }
        } else if !matcher.is_ignored_direct(path_buf, false) {
            found = true;
            if let Some(flag) = stop_flag {
                flag.store(true, Ordering::Release);
            }
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });

    match scan_result {
        Ok(()) => Ok(found),
        Err(io_err) if io_err.kind() == ErrorKind::NotFound => Ok(false),
        Err(io_err) => Err(FractalError::Io(io_err)),
    }
}

/// Reports whether an untracked directory subtree holds at least one non-ignored file.
///
/// Uses unsorted `for_each_dir_entry_fast` with `ControlFlow::Break(())` on the first hit, and
/// fans out across work-stealing threads with `AtomicBool` early-exit when `allow_parallel` is true.
pub(super) fn contains_untracked_file_scoped(
    directory: &Path,
    repo_relative: &str,
    parent_matcher: &Arc<IgnoreMatcher>,
    allow_parallel: bool,
) -> FractalResult<bool> {
    let mut path_buf = String::with_capacity(256);
    let mut first_children: Vec<ProbeDirTask> = Vec::new();
    let root_task = ProbeDirTask {
        abs_path: directory.to_path_buf(),
        rel_path: repo_relative.to_owned(),
        matcher: Arc::clone(parent_matcher),
    };
    if scan_untracked_probe_dir(root_task, &mut path_buf, None, &mut first_children)? {
        return Ok(true);
    }
    if first_children.is_empty() {
        return Ok(false);
    }
    if allow_parallel && first_children.len() >= 2 {
        let found_flag = AtomicBool::new(false);
        run_dir_work_queue(
            first_children,
            MAX_WALK_WORKERS,
            Some(&found_flag),
            || String::with_capacity(256),
            |task, scratch_path, spawned| {
                let _ = scan_untracked_probe_dir(task, scratch_path, Some(&found_flag), spawned)?;
                Ok(())
            },
        )?;
        return Ok(found_flag.load(Ordering::Acquire));
    }

    let mut stack = first_children;
    let mut next_children: Vec<ProbeDirTask> = Vec::with_capacity(16);
    while let Some(task) = stack.pop() {
        next_children.clear();
        if scan_untracked_probe_dir(task, &mut path_buf, None, &mut next_children)? {
            return Ok(true);
        }
        stack.append(&mut next_children);
    }
    Ok(false)
}

struct UntrackedDirTask {
    abs_path: PathBuf,
    rel_path: String,
    start: usize,
    end: usize,
    matcher: Arc<IgnoreMatcher>,
    ancestor_ignore_changed: bool,
}

fn advance_tracked_to(tracked: &[&str], span: (&mut usize, usize), target: &str) {
    let (cursor, end) = span;
    while *cursor < end && tracked[*cursor] < target {
        *cursor += 1;
    }
}

fn process_untracked_task(
    work_root: &Path,
    task: UntrackedDirTask,
    opts: &UntrackedScanOptions<'_>,
    state: &mut UntrackedWorkerState,
    spawned: &mut Vec<UntrackedDirTask>,
) -> FractalResult<()> {
    if !task.ancestor_ignore_changed && try_reuse_untr_dir(work_root, &task.rel_path, opts, state) {
        return Ok(());
    }
    let Some(has_gitignore) = read_dir_entries_fast_sorted(&task.abs_path, &mut state.entries_buf)?
    else {
        return Ok(());
    };
    let dir_stamp = (opts.record_untr || opts.prev_untr.is_some())
        .then(|| read_dir_untr_stamp(&task.abs_path))
        .flatten();
    let child_ignore_changed = did_local_gitignore_change(
        task.ancestor_ignore_changed,
        opts.prev_untr,
        &task.rel_path,
        dir_stamp,
    );
    let matcher = resolve_scoped_matcher(
        &task.abs_path,
        &task.rel_path,
        has_gitignore && !task.rel_path.is_empty(),
        &task.matcher,
    )?;

    state.path_buf.clear();
    if !task.rel_path.is_empty() {
        state.path_buf.push_str(&task.rel_path);
        state.path_buf.push('/');
    }
    let base_len = state.path_buf.len();
    let (mut cursor, end) = (task.start, task.end);
    let mut local_untracked: Vec<String> = Vec::new();
    let mut local_subdirs: Vec<String> = Vec::new();
    let mut has_untracked_subdir = false;

    for entry in &state.entries_buf {
        let is_dir = entry.is_dir;
        state.path_buf.truncate(base_len);
        state.path_buf.push_str(&entry.name);

        if is_dir {
            if !dir_intersects_pathspecs(&state.path_buf, opts.pathspecs)
                || matcher.is_ignored_direct(&state.path_buf, true)
            {
                continue;
            }
            let dir_rel = state.path_buf.clone();
            let dir_abs = task.abs_path.join(&entry.name);
            state.path_buf.push('/');
            advance_tracked_to(opts.tracked, (&mut cursor, end), &state.path_buf);
            let sub_end = cursor
                + opts.tracked[cursor..end]
                    .partition_point(|path| path.starts_with(state.path_buf.as_str()));
            let should_descend = cursor < sub_end
                || opts.mode == UntrackedMode::All
                || !dir_fully_covered_by_pathspecs(&dir_rel, opts.pathspecs);
            if should_descend {
                if cursor < sub_end {
                    local_subdirs.push(entry.name.clone());
                } else {
                    has_untracked_subdir = true;
                }
                spawned.push(UntrackedDirTask {
                    abs_path: dir_abs,
                    rel_path: dir_rel,
                    start: cursor,
                    end: sub_end,
                    matcher: Arc::clone(&matcher),
                    ancestor_ignore_changed: child_ignore_changed,
                });
                cursor = sub_end;
            } else {
                has_untracked_subdir = true;
                if contains_untracked_file_scoped(&dir_abs, &dir_rel, &matcher, false)? {
                    local_untracked.push(state.path_buf.clone());
                }
            }
        } else {
            advance_tracked_to(opts.tracked, (&mut cursor, end), &state.path_buf);
            let is_tracked = opts
                .tracked
                .get(cursor)
                .is_some_and(|tracked_path| *tracked_path == state.path_buf.as_str());
            if !is_tracked
                && path_matches_pathspecs(&state.path_buf, opts.pathspecs)
                && !matcher.is_ignored_direct(&state.path_buf, false)
            {
                local_untracked.push(state.path_buf.clone());
            }
        }
    }

    if opts.record_untr {
        record_untr_dir_stamp(
            &mut state.recorded,
            task.rel_path,
            dir_stamp,
            &local_untracked,
            local_subdirs,
            has_untracked_subdir,
        );
    }
    state.untracked.extend(local_untracked);
    Ok(())
}
