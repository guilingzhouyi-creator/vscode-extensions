//! Module: taxis_cmd::status_collect_stat — Stat Cache Comparison & Fast Metadata Classifiers
//! File Path: src/bin/taxis_cmd/status_collect_stat.rs
//! Architecture Role: Implements racy-Git nanosecond stat matching, `core.trustctime` filtering,
//!   zero-syscall Windows `FastDirEntry` classification, and symlink-ancestor safety checks.
//! Dependencies & Triggers: Submodule of `status_collect`, re-exported to `status_walk`,
//!   `status_walk_subtree`, `diff_worktree`, and `stage`.
//! Responsibilities: Stat metadata classification, mode/mtime/ctime/inode matching, and missing/symlink guards.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::models::FileMode;
use fg_index::entry::{stat_from_metadata, EntryStat};
#[cfg(windows)]
use fg_index::FastDirEntry;
use fg_index::IndexEntry;

use super::super::tree_view::worktree_mode;

#[derive(Clone, Copy)]
pub(in super::super) struct StatProbeConfig {
    pub(in super::super) trust_exec: bool,
    pub(in super::super) trust_ctime: bool,
    pub(in super::super) allow_size_shortcut: bool,
    pub(in super::super) index_timestamp: Option<(u64, u32)>,
}

pub(in super::super) enum StatProbeOutcome {
    Clean,
    Missing,
    Modified(FileMode),
    NeedsHash(FileMode, EntryStat),
    IoError(std::io::Error),
}

pub(in super::super) fn entry_is_racy_nanos(
    staged: &IndexEntry,
    index_timestamp: Option<(u64, u32)>,
) -> bool {
    let Some((idx_sec, _idx_nsec)) = index_timestamp else {
        return false;
    };
    let Ok(staged_sec) = u64::try_from(staged.mtime_seconds) else {
        return false;
    };
    // Whole-second Racy Git rule: same-second overwrites (especially on Windows where ctime is
    // creation time) must always verify file content via streaming SHA-1.
    staged_sec >= idx_sec
}

/// Compares full 64-bit stat snapshot against staged index metadata, honoring `core.trustctime`.
#[inline]
pub(in super::super) fn stat_matches(
    staged: &IndexEntry,
    live: &EntryStat,
    cfg: StatProbeConfig,
) -> bool {
    if live.size != staged.size {
        return false;
    }
    if staged.mtime_seconds == 0 && staged.mtime_nanos == 0 {
        return false;
    }
    if staged.mtime_seconds != live.mtime_seconds || staged.mtime_nanos != live.mtime_nanos {
        return false;
    }
    if cfg.trust_ctime
        && (staged.ctime_seconds != 0 || staged.ctime_nanos != 0)
        && (live.ctime_seconds != 0 || live.ctime_nanos != 0)
        && (staged.ctime_seconds != live.ctime_seconds || staged.ctime_nanos != live.ctime_nanos)
    {
        return false;
    }
    if staged.ino != 0 && live.ino != 0 && staged.ino != live.ino {
        return false;
    }
    if staged.dev != 0 && live.dev != 0 && staged.dev != live.dev {
        return false;
    }
    !entry_is_racy_nanos(staged, cfg.index_timestamp)
}

pub(in super::super) fn stat_cache_matches_nanos(
    staged: &IndexEntry,
    file_len: u64,
    fs_mtime: Option<(u64, u32)>,
    index_timestamp: Option<(u64, u32)>,
) -> bool {
    let Some((fs_sec, fs_nsec)) = fs_mtime else {
        return false;
    };
    let Ok(mtime_seconds) = i64::try_from(fs_sec) else {
        return false;
    };
    let live = EntryStat {
        size: file_len,
        mtime_seconds,
        mtime_nanos: fs_nsec,
        ctime_seconds: 0,
        ctime_nanos: 0,
        dev: 0,
        ino: 0,
    };
    let cfg = StatProbeConfig {
        trust_exec: false,
        trust_ctime: true,
        allow_size_shortcut: false,
        index_timestamp,
    };
    stat_matches(staged, &live, cfg)
}

#[inline]
pub(super) fn classify_mode_and_stat(
    staged: &IndexEntry,
    actual_mode: FileMode,
    live_stat: EntryStat,
    cfg: StatProbeConfig,
) -> StatProbeOutcome {
    if actual_mode != staged.mode {
        return StatProbeOutcome::Modified(actual_mode);
    }
    if stat_matches(staged, &live_stat, cfg) {
        return StatProbeOutcome::Clean;
    }
    if cfg.allow_size_shortcut
        && actual_mode != FileMode::Symlink
        && live_stat.size != staged.size
        && staged.size != 0
    {
        return StatProbeOutcome::Modified(actual_mode);
    }
    StatProbeOutcome::NeedsHash(actual_mode, live_stat)
}

#[inline]
pub(in super::super) fn classify_stat_metadata(
    staged: &IndexEntry,
    metadata: &fs::Metadata,
    cfg: StatProbeConfig,
) -> StatProbeOutcome {
    let actual_mode = worktree_mode(metadata, staged.mode, cfg.trust_exec);
    let live_stat = stat_from_metadata(metadata);
    classify_mode_and_stat(staged, actual_mode, live_stat, cfg)
}

/// Zero-syscall Windows fast classification from a `FindFirstFileExW` directory entry.
#[cfg(windows)]
#[inline]
pub(in super::super) fn classify_fast_dir_entry(
    staged: &IndexEntry,
    entry: &FastDirEntry,
    cfg: StatProbeConfig,
) -> StatProbeOutcome {
    let actual_mode = if entry.is_symlink {
        FileMode::Symlink
    } else if !cfg.trust_exec && staged.mode == FileMode::ExecutableFile {
        FileMode::ExecutableFile
    } else {
        FileMode::RegularFile
    };
    let live_stat = EntryStat {
        size: entry.size,
        mtime_seconds: entry.mtime_secs,
        mtime_nanos: entry.mtime_nanos,
        ctime_seconds: entry.ctime_secs,
        ctime_nanos: entry.ctime_nanos,
        dev: 0,
        ino: 0,
    };
    classify_mode_and_stat(staged, actual_mode, live_stat, cfg)
}

/// Returns `true` when an I/O error means the tracked path is absent or blocked by a non-directory parent.
pub(in super::super) fn is_missing_or_not_dir(err: &std::io::Error) -> bool {
    if matches!(
        err.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    ) {
        return true;
    }
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(20)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Returns `true` if any parent directory component of `rel_path` inside `work_root` is a symlink.
pub(in super::super) fn has_symlink_ancestor(work_root: &Path, rel_path: &str) -> bool {
    let Some(last_slash) = rel_path.rfind('/') else {
        return false;
    };
    let mut cursor = PathBuf::with_capacity(work_root.as_os_str().len() + last_slash + 2);
    cursor.push(work_root);
    for segment in rel_path[..last_slash].split('/') {
        if segment.is_empty() {
            continue;
        }
        cursor.push(segment);
        match fs::symlink_metadata(&cursor) {
            Ok(meta) if meta.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

/// Memoized variant of [`has_symlink_ancestor`] caching verified non-symlink directory prefixes per pass.
pub(in super::super) fn has_symlink_ancestor_memoized<'a>(
    work_root: &Path,
    rel_path: &'a str,
    verified_non_symlink_dirs: &mut HashSet<&'a str>,
    cursor: &mut PathBuf,
) -> bool {
    let Some(last_slash) = rel_path.rfind('/') else {
        return false;
    };
    let parent_prefix = &rel_path[..last_slash];
    if verified_non_symlink_dirs.contains(parent_prefix) {
        return false;
    }
    cursor.clear();
    cursor.push(work_root);
    let mut byte_pos = 0usize;
    for segment in parent_prefix.split('/') {
        let seg_end = byte_pos + segment.len();
        byte_pos = seg_end + 1;
        if segment.is_empty() {
            continue;
        }
        cursor.push(segment);
        let prefix = &rel_path[..seg_end];
        if verified_non_symlink_dirs.contains(prefix) {
            continue;
        }
        match fs::symlink_metadata(&*cursor) {
            Ok(meta) if meta.file_type().is_symlink() => return true,
            Ok(_) => {
                verified_non_symlink_dirs.insert(prefix);
            }
            Err(_) => return false,
        }
    }
    false
}
