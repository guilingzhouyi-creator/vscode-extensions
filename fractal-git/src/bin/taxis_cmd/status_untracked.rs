//! Module: taxis_cmd::status_untracked — Untracked Worktree Path Discovery
//! File Path: src/bin/taxis_cmd/status_untracked.rs
//! Architecture Role: Discovers untracked files and collapsed directory records under scoped
//!   `.gitignore` rules in a single parallel pass without pre-walking the repository, and provides
//!   shared directory-entry reading helpers reused by `status_walk`.
//! Dependencies & Triggers: Consumed by `status_collect` and `status_walk`.
//! Responsibilities: Read sorted directory entries without eager `PathBuf` allocations for files,
//!   push/pop nested `.gitignore` rules, and collapse untracked directory subtrees.
//! Exit Semantics & Design Rationale:
//!   - Collapses untracked directories with trailing slashes matching Git porcelain v1.
//!   - Defers `PathBuf` construction to directory entries only (`FGT-PRF-001`).

use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_index::IgnoreMatcher;

use super::repo_view::RepoView;
use super::status::{StatusEntry, CODE_UNTRACKED};

pub(super) const SCAN_SKIP_NAMES: [&str; 2] = [".git", ".taxis"];
pub(super) const PARALLEL_DIR_THRESHOLD: usize = 4;
pub(super) const MAX_WALK_WORKERS: usize = 8;

pub(super) struct ScannedDirEntry {
    pub(super) file_name: String,
    pub(super) is_dir: bool,
    pub(super) is_symlink: bool,
    pub(super) dir_entry: fs::DirEntry,
}

enum WalkFrame {
    Enter(PathBuf, String, usize, usize),
    Leave(usize),
}

enum ScanFrame {
    Enter(PathBuf, String),
    Leave(usize),
}

/// Discovers untracked files/directories alone (used for `-uno`/conflicted fallback paths).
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

fn advance_tracked_to(tracked: &[&str], span: (&mut usize, usize), target: &str) {
    let (cursor, end) = span;
    while *cursor < end && tracked[*cursor] < target {
        *cursor += 1;
    }
}

pub(super) fn read_dir_entries_raw(
    directory: &Path,
    entries_buf: &mut Vec<ScannedDirEntry>,
) -> FractalResult<Option<bool>> {
    let read = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(io_err) => return Err(FractalError::Io(io_err)),
    };
    entries_buf.clear();
    let mut has_gitignore = false;
    for entry_item in read {
        let dir_entry = entry_item?;
        let file_name = dir_entry.file_name().to_string_lossy().into_owned();
        if SCAN_SKIP_NAMES.contains(&file_name.as_str()) {
            continue;
        }
        let ft = dir_entry.file_type()?;
        let is_symlink = ft.is_symlink();
        let is_dir = ft.is_dir() && !is_symlink;
        if !is_dir && file_name == ".gitignore" {
            has_gitignore = true;
        }
        entries_buf.push(ScannedDirEntry {
            file_name,
            is_dir,
            is_symlink,
            dir_entry,
        });
    }
    entries_buf
        .sort_by(|a, b| cmp_canonical_entry((&a.file_name, a.is_dir), (&b.file_name, b.is_dir)));
    Ok(Some(has_gitignore))
}

pub(super) fn read_scoped_dir_entries(
    directory: &Path,
    relative: &str,
    matcher: &mut IgnoreMatcher,
    entries_buf: &mut Vec<ScannedDirEntry>,
) -> FractalResult<Option<usize>> {
    let Some(has_gitignore) = read_dir_entries_raw(directory, entries_buf)? else {
        return Ok(None);
    };
    if has_gitignore {
        let saved_len = matcher.rule_count();
        matcher.add_file(&directory.join(".gitignore"), relative)?;
        return Ok(Some(saved_len));
    }
    Ok(Some(usize::MAX))
}

fn scan_root_level(
    work_root: &Path,
    tracked: &[&str],
    matcher: &mut IgnoreMatcher,
    top_tracked_dirs: &mut Vec<(PathBuf, String, usize, usize)>,
    untracked_paths: &mut Vec<String>,
) -> FractalResult<()> {
    let mut entries: Vec<ScannedDirEntry> = Vec::with_capacity(64);
    if read_dir_entries_raw(work_root, &mut entries)?.is_none() {
        return Ok(());
    }
    let mut prefix_buf = String::with_capacity(64);
    let mut cursor = 0usize;
    let end = tracked.len();
    for item in entries {
        if item.is_dir {
            if matcher.is_ignored_direct(&item.file_name, true) {
                continue;
            }
            let path = item.dir_entry.path();
            prefix_buf.clear();
            prefix_buf.push_str(&item.file_name);
            prefix_buf.push('/');
            advance_tracked_to(tracked, (&mut cursor, end), &prefix_buf);
            let sub_end =
                cursor + tracked[cursor..end].partition_point(|p| p.starts_with(&prefix_buf));
            if cursor < sub_end {
                top_tracked_dirs.push((path, item.file_name, cursor, sub_end));
                cursor = sub_end;
            } else if contains_untracked_file_scoped(&path, &item.file_name, matcher)? {
                untracked_paths.push(prefix_buf.clone());
            }
        } else {
            advance_tracked_to(tracked, (&mut cursor, end), &item.file_name);
            let is_tracked = tracked
                .get(cursor)
                .is_some_and(|item_path| *item_path == item.file_name.as_str());
            if !is_tracked && !matcher.is_ignored_direct(&item.file_name, false) {
                untracked_paths.push(item.file_name);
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
    dir_entries: Vec<ScannedDirEntry>,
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
            WalkFrame::Leave(saved_len) => matcher.truncate_rules(saved_len),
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
            advance_tracked_to(tracked, (&mut cursor, end), &scratch.path_buf);
            let sub_end =
                cursor + tracked[cursor..end].partition_point(|p| p.starts_with(&scratch.path_buf));
            if cursor < sub_end {
                scratch
                    .stack
                    .push(WalkFrame::Enter(dir_path, dir_rel, cursor, sub_end));
                cursor = sub_end;
            } else if contains_untracked_file_scoped(&dir_path, &dir_rel, matcher)? {
                scratch.untracked.push(scratch.path_buf.clone());
            }
        } else {
            advance_tracked_to(tracked, (&mut cursor, end), &scratch.path_buf);
            let is_tracked = tracked
                .get(cursor)
                .is_some_and(|item| *item == scratch.path_buf.as_str());
            if !is_tracked && !matcher.is_ignored_direct(&scratch.path_buf, false) {
                scratch.untracked.push(scratch.path_buf.clone());
            }
        }
    }
    Ok(())
}

/// Reports whether an untracked directory subtree holds at least one non-ignored file.
pub(super) fn contains_untracked_file_scoped(
    directory: &Path,
    repo_relative: &str,
    matcher: &mut IgnoreMatcher,
) -> FractalResult<bool> {
    let initial_rules = matcher.rule_count();
    let mut stack: Vec<ScanFrame> = vec![ScanFrame::Enter(
        directory.to_path_buf(),
        repo_relative.to_string(),
    )];
    let mut entries_buf: Vec<ScannedDirEntry> = Vec::new();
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
                for item in &entries_buf {
                    path_buf.truncate(base_len);
                    path_buf.push_str(&item.file_name);
                    if item.is_dir {
                        if !matcher.is_ignored_direct(&path_buf, true) {
                            stack.push(ScanFrame::Enter(item.dir_entry.path(), path_buf.clone()));
                        }
                    } else if !matcher.is_ignored_direct(&path_buf, false) {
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
