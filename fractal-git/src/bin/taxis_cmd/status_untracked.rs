//! Module: taxis_cmd::status_untracked — Untracked Worktree Path Discovery
//! File Path: src/bin/taxis_cmd/status_untracked.rs
//! Architecture Role: Discovers untracked files and collapsed directory records under scoped
//!   `.gitignore` rules in a single parallel pass without pre-walking the repository.
//! Dependencies & Triggers: Consumed by `status_collect::collect_status_with_untracked`.
//! Responsibilities: Walk worktree directories once, push/pop nested `.gitignore` rules on descent,
//!   and collapse untracked directory subtrees matching Git porcelain v1.
//! Exit Semantics & Design Rationale:
//!   - Collapses untracked directories with trailing slashes matching Git porcelain v1.
//!   - Reuses per-worker path and directory buffers to avoid per-file heap allocations (`FGT-PRF-001`).
//!   - Parallelizes top-level tracked directory subtrees via `std::thread::scope`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_index::IgnoreMatcher;

use super::repo_view::RepoView;
use super::status::{StatusEntry, CODE_UNTRACKED};

const SCAN_SKIP_NAMES: [&str; 2] = [".git", ".taxis"];
const PARALLEL_DIR_THRESHOLD: usize = 4;
const MAX_WALK_WORKERS: usize = 4;

enum WalkFrame {
    Enter(PathBuf, String, usize, usize),
    Leave(usize),
}

enum ScanFrame {
    Enter(PathBuf, String),
    Leave(usize),
}

/// Finds worktree paths that are neither staged nor ignored, returning them as `StatusEntry` items.
///
/// Expects `tracked` to be sorted in ascending lexicographical order and `root_matcher` to hold
/// `info/exclude` + root `.gitignore`. Nested `.gitignore` files are discovered inline during the
/// single pass via two-pointer merge-join against `tracked` slices.
pub(super) fn find_untracked_entries(
    view: &RepoView,
    tracked: &[&str],
    root_matcher: &IgnoreMatcher,
) -> FractalResult<Vec<StatusEntry>> {
    let mut top_tracked_dirs: Vec<(PathBuf, String, usize, usize)> = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    let mut root_local_matcher = root_matcher.clone();

    scan_root_level(
        view.work_root(),
        tracked,
        &mut root_local_matcher,
        &mut top_tracked_dirs,
        &mut paths,
    )?;

    for part in walk_top_directories(&top_tracked_dirs, tracked, root_matcher)? {
        paths.extend(part);
    }

    let mut entries: Vec<StatusEntry> = paths
        .into_iter()
        .map(|path| StatusEntry::new(CODE_UNTRACKED, CODE_UNTRACKED, path))
        .collect();
    entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

/// Finds worktree paths that are neither staged nor ignored.
#[allow(dead_code)]
pub fn find_untracked(
    view: &RepoView,
    tracked: &[&str],
    root_matcher: &IgnoreMatcher,
) -> FractalResult<BTreeMap<String, StatusEntry>> {
    let mut untracked = BTreeMap::new();
    for entry in find_untracked_entries(view, tracked, root_matcher)? {
        untracked.insert(entry.path.clone(), entry);
    }
    Ok(untracked)
}

fn cmp_canonical_entry(left: (&str, bool), right: (&str, bool)) -> std::cmp::Ordering {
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

fn advance_tracked_to(tracked: &[&str], span: (&mut usize, usize), target: &str) {
    let (cursor, end) = span;
    while *cursor < end && tracked[*cursor] < target {
        *cursor += 1;
    }
}

fn scan_root_level(
    work_root: &Path,
    tracked: &[&str],
    matcher: &mut IgnoreMatcher,
    top_tracked_dirs: &mut Vec<(PathBuf, String, usize, usize)>,
    untracked_paths: &mut Vec<String>,
) -> FractalResult<()> {
    let read = match fs::read_dir(work_root) {
        Ok(entries) => entries,
        Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(io_err) => return Err(FractalError::Io(io_err)),
    };
    let mut entries: Vec<(String, PathBuf, bool)> = Vec::new();
    for entry in read {
        let entry = entry?;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if SCAN_SKIP_NAMES.contains(&file_name.as_str()) {
            continue;
        }
        let ft = entry.file_type()?;
        entries.push((file_name, entry.path(), ft.is_dir() && !ft.is_symlink()));
    }
    entries.sort_by(|a, b| cmp_canonical_entry((&a.0, a.2), (&b.0, b.2)));

    let mut prefix_buf = String::with_capacity(64);
    let mut cursor = 0usize;
    let end = tracked.len();
    for (file_name, path, is_dir) in entries {
        if is_dir {
            if matcher.is_ignored(&file_name, true) {
                continue;
            }
            prefix_buf.clear();
            prefix_buf.push_str(&file_name);
            prefix_buf.push('/');
            advance_tracked_to(tracked, (&mut cursor, end), &prefix_buf);
            let sub_end =
                cursor + tracked[cursor..end].partition_point(|p| p.starts_with(&prefix_buf));
            if cursor < sub_end {
                top_tracked_dirs.push((path, file_name, cursor, sub_end));
                cursor = sub_end;
            } else if contains_untracked_file_scoped(&path, &file_name, matcher)? {
                untracked_paths.push(prefix_buf.clone());
            }
        } else {
            advance_tracked_to(tracked, (&mut cursor, end), &file_name);
            let is_tracked = tracked
                .get(cursor)
                .is_some_and(|item| *item == file_name.as_str());
            if !is_tracked && !matcher.is_ignored(&file_name, false) {
                untracked_paths.push(file_name);
            }
        }
    }
    Ok(())
}

fn walk_top_directories(
    top_dirs: &[(PathBuf, String, usize, usize)],
    tracked: &[&str],
    root_matcher: &IgnoreMatcher,
) -> FractalResult<Vec<Vec<String>>> {
    if top_dirs.is_empty() {
        return Ok(Vec::new());
    }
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
        return Ok(vec![walk_subtree_chunk(top_dirs, tracked, &mut matcher)?]);
    }

    let chunk_size = top_dirs.len().div_ceil(workers);
    let mut results = Vec::with_capacity(workers);
    std::thread::scope(|scope| -> FractalResult<()> {
        let mut handles = Vec::with_capacity(workers);
        for chunk in top_dirs.chunks(chunk_size) {
            handles.push(scope.spawn(move || {
                let mut local_matcher = root_matcher.clone();
                walk_subtree_chunk(chunk, tracked, &mut local_matcher)
            }));
        }
        for handle in handles {
            let outcome = handle
                .join()
                .map_err(|_| FractalError::CorruptStore("untracked walk worker panicked".into()))?;
            results.push(outcome?);
        }
        Ok(())
    })?;
    Ok(results)
}

struct WalkScratch {
    dir_entries: Vec<(String, PathBuf, bool)>,
    path_buf: String,
    stack: Vec<WalkFrame>,
    untracked: Vec<String>,
}

fn walk_subtree_chunk(
    roots: &[(PathBuf, String, usize, usize)],
    tracked: &[&str],
    matcher: &mut IgnoreMatcher,
) -> FractalResult<Vec<String>> {
    let mut scratch = WalkScratch {
        dir_entries: Vec::with_capacity(128),
        path_buf: String::with_capacity(256),
        stack: Vec::with_capacity(roots.len() * 2),
        untracked: Vec::new(),
    };
    for (dir_path, rel_path, start, end) in roots.iter().rev() {
        scratch.stack.push(WalkFrame::Enter(
            dir_path.clone(),
            rel_path.clone(),
            *start,
            *end,
        ));
    }

    while let Some(frame) = scratch.stack.pop() {
        match frame {
            WalkFrame::Leave(saved_len) => {
                matcher.truncate_rules(saved_len);
            }
            WalkFrame::Enter(directory, relative, start, end) => {
                process_tracked_directory(
                    &directory,
                    &relative,
                    tracked,
                    (start, end),
                    matcher,
                    &mut scratch,
                )?;
            }
        }
    }
    Ok(scratch.untracked)
}

fn read_scoped_dir_entries(
    directory: &Path,
    relative: &str,
    matcher: &mut IgnoreMatcher,
    entries_buf: &mut Vec<(String, PathBuf, bool)>,
) -> FractalResult<Option<usize>> {
    let read = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(io_err) => return Err(FractalError::Io(io_err)),
    };
    entries_buf.clear();
    let mut has_gitignore = false;
    for entry in read {
        let entry = entry?;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if SCAN_SKIP_NAMES.contains(&file_name.as_str()) {
            continue;
        }
        let ft = entry.file_type()?;
        let is_dir = ft.is_dir() && !ft.is_symlink();
        if !is_dir && file_name == ".gitignore" {
            has_gitignore = true;
        }
        entries_buf.push((file_name, entry.path(), is_dir));
    }
    entries_buf.sort_by(|a, b| cmp_canonical_entry((&a.0, a.2), (&b.0, b.2)));
    if has_gitignore {
        let saved_len = matcher.rule_count();
        matcher.add_file(&directory.join(".gitignore"), relative)?;
        return Ok(Some(saved_len));
    }
    Ok(Some(usize::MAX))
}

fn process_tracked_directory(
    directory: &Path,
    relative: &str,
    tracked: &[&str],
    range: (usize, usize),
    matcher: &mut IgnoreMatcher,
    scratch: &mut WalkScratch,
) -> FractalResult<()> {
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
        let is_dir = scratch.dir_entries[idx].2;
        scratch.path_buf.truncate(base_len);
        scratch.path_buf.push_str(&scratch.dir_entries[idx].0);

        if is_dir {
            if matcher.is_ignored(&scratch.path_buf, true) {
                continue;
            }
            let dir_rel = scratch.path_buf.clone();
            scratch.path_buf.push('/');
            advance_tracked_to(tracked, (&mut cursor, end), &scratch.path_buf);
            let sub_end =
                cursor + tracked[cursor..end].partition_point(|p| p.starts_with(&scratch.path_buf));
            if cursor < sub_end {
                scratch.stack.push(WalkFrame::Enter(
                    scratch.dir_entries[idx].1.clone(),
                    dir_rel,
                    cursor,
                    sub_end,
                ));
                cursor = sub_end;
            } else if contains_untracked_file_scoped(
                &scratch.dir_entries[idx].1,
                &dir_rel,
                matcher,
            )? {
                scratch.untracked.push(scratch.path_buf.clone());
            }
        } else {
            advance_tracked_to(tracked, (&mut cursor, end), &scratch.path_buf);
            let is_tracked = tracked
                .get(cursor)
                .is_some_and(|item| *item == scratch.path_buf.as_str());
            if !is_tracked && !matcher.is_ignored(&scratch.path_buf, false) {
                scratch.untracked.push(scratch.path_buf.clone());
            }
        }
    }
    Ok(())
}

/// Reports whether an untracked directory subtree holds at least one non-ignored file,
/// loading nested `.gitignore` files lazily on descent.
fn contains_untracked_file_scoped(
    directory: &Path,
    repo_relative: &str,
    matcher: &mut IgnoreMatcher,
) -> FractalResult<bool> {
    let initial_rules = matcher.rule_count();
    let mut stack: Vec<ScanFrame> = vec![ScanFrame::Enter(
        directory.to_path_buf(),
        repo_relative.to_string(),
    )];
    let mut entries_buf: Vec<(String, PathBuf, bool)> = Vec::new();
    let mut path_buf = String::with_capacity(256);
    let mut found = false;

    while let Some(frame) = stack.pop() {
        match frame {
            ScanFrame::Leave(saved_len) => matcher.truncate_rules(saved_len),
            ScanFrame::Enter(current, relative) => {
                let Some(saved) =
                    read_scoped_dir_entries(&current, &relative, matcher, &mut entries_buf)?
                else {
                    continue;
                };
                if saved != usize::MAX {
                    stack.push(ScanFrame::Leave(saved));
                }
                path_buf.clear();
                path_buf.push_str(&relative);
                path_buf.push('/');
                let base_len = path_buf.len();
                for (file_name, child_path, is_dir) in entries_buf.iter() {
                    path_buf.truncate(base_len);
                    path_buf.push_str(file_name);
                    if *is_dir {
                        if !matcher.is_ignored(&path_buf, true) {
                            stack.push(ScanFrame::Enter(child_path.clone(), path_buf.clone()));
                        }
                    } else if !matcher.is_ignored(&path_buf, false) {
                        found = true;
                        break;
                    }
                }
                if found {
                    break;
                }
            }
        }
    }

    matcher.truncate_rules(initial_rules);
    Ok(found)
}
