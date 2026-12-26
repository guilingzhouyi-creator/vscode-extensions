//! Module: fg-index — Cross-Platform Fast Directory Enumerator
//! File Path: crates/fg-index/src/fs_enum.rs
//! Architecture Role: High-throughput directory scanner delivering entry name, type flags, size,
//!   and timestamps without intermediate sorting or redundant per-file `stat` syscalls.
//! Dependencies & Triggers: Delegates to `fs_enum_win.rs` on Windows and `std::fs::read_dir`
//!   on non-Windows targets.
//! Responsibilities: Fast visitor-based directory enumeration with early-exit support and safe
//!   symlink/junction isolation (`is_dir == false` whenever `is_symlink == true`).

use std::io;
use std::ops::ControlFlow;
use std::path::Path;

/// Lightweight directory entry returned by [`for_each_dir_entry_fast`] and [`read_dir_fast`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastDirEntry {
    /// File or subdirectory name relative to the enumerated directory.
    pub name: String,
    /// `true` for regular traversable directories; always `false` for symlinks and junctions.
    pub is_dir: bool,
    /// `true` for symbolic links and Windows mount-point/symlink reparse points.
    pub is_symlink: bool,
    /// Logical byte size for regular files (`0` for directories).
    pub size: u64,
    /// Modification timestamp seconds relative to the Unix epoch.
    pub mtime_secs: i64,
    /// Modification timestamp sub-second nanoseconds (`0..1_000_000_000`).
    pub mtime_nanos: u32,
    /// Creation or metadata-change timestamp seconds relative to the Unix epoch.
    pub ctime_secs: i64,
    /// Creation or metadata-change timestamp sub-second nanoseconds (`0..1_000_000_000`).
    pub ctime_nanos: u32,
}

/// Enumerates immediate entries of `dir` without sorting, stopping early if `visitor` returns
/// [`ControlFlow::Break`].
///
/// # Errors
///
/// Returns an `io::Error` if `dir` does not exist, is not readable, or fails OS enumeration.
pub fn for_each_dir_entry_fast<F>(dir: &Path, visitor: F) -> io::Result<()>
where
    F: FnMut(FastDirEntry) -> ControlFlow<()>,
{
    #[cfg(windows)]
    {
        crate::fs_enum_win::for_each_dir_entry_win(dir, visitor)
    }
    #[cfg(not(windows))]
    {
        for_each_dir_entry_posix(dir, visitor)
    }
}

/// Reads all immediate entries of `dir` into an unsorted vector without extra per-entry `stat`
/// syscalls on Windows.
///
/// # Errors
///
/// Returns an `io::Error` if `dir` cannot be opened or enumerated.
pub fn read_dir_fast(dir: &Path) -> io::Result<Vec<FastDirEntry>> {
    let mut entries = Vec::new();
    for_each_dir_entry_fast(dir, |entry| {
        entries.push(entry);
        ControlFlow::Continue(())
    })?;
    Ok(entries)
}

#[cfg(not(windows))]
fn system_time_to_unix(ts: io::Result<std::time::SystemTime>) -> (i64, u32) {
    let Ok(time_val) = ts else {
        return (0, 0);
    };
    match time_val.duration_since(std::time::UNIX_EPOCH) {
        Ok(dur) => (
            i64::try_from(dur.as_secs()).unwrap_or(i64::MAX),
            dur.subsec_nanos(),
        ),
        Err(before) => {
            let dur = before.duration();
            let secs = i64::try_from(dur.as_secs()).unwrap_or(i64::MAX);
            let nanos = dur.subsec_nanos();
            if nanos == 0 {
                (secs.saturating_neg(), 0)
            } else {
                (
                    secs.saturating_neg().saturating_sub(1),
                    1_000_000_000 - nanos,
                )
            }
        }
    }
}

#[cfg(not(windows))]
fn build_posix_entry(dir_entry: std::fs::DirEntry) -> io::Result<FastDirEntry> {
    let file_type = dir_entry.file_type()?;
    let is_symlink = file_type.is_symlink();
    let is_dir = !is_symlink && file_type.is_dir();
    let meta = if is_symlink {
        std::fs::symlink_metadata(dir_entry.path())?
    } else {
        dir_entry.metadata()?
    };
    let size = if is_dir { 0 } else { meta.len() };
    let (mtime_secs, mtime_nanos) = system_time_to_unix(meta.modified());
    #[cfg(unix)]
    let (ctime_secs, ctime_nanos) = {
        use std::os::unix::fs::MetadataExt;
        (meta.ctime(), meta.ctime_nsec().clamp(0, 999_999_999) as u32)
    };
    #[cfg(not(unix))]
    let (ctime_secs, ctime_nanos) = system_time_to_unix(meta.created());

    Ok(FastDirEntry {
        name: dir_entry.file_name().to_string_lossy().into_owned(),
        is_dir,
        is_symlink,
        size,
        mtime_secs,
        mtime_nanos,
        ctime_secs,
        ctime_nanos,
    })
}

#[cfg(not(windows))]
fn for_each_dir_entry_posix<F>(dir: &Path, mut visitor: F) -> io::Result<()>
where
    F: FnMut(FastDirEntry) -> ControlFlow<()>,
{
    for entry_result in std::fs::read_dir(dir)? {
        let dir_entry = match entry_result {
            Ok(entry) => entry,
            Err(io_err) if io_err.kind() == io::ErrorKind::NotFound => continue,
            Err(io_err) => return Err(io_err),
        };
        let fast_entry = match build_posix_entry(dir_entry) {
            Ok(entry) => entry,
            Err(io_err) if io_err.kind() == io::ErrorKind::NotFound => continue,
            Err(io_err) => return Err(io_err),
        };
        if visitor(fast_entry).is_break() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "fs_enum_tests.rs"]
mod tests;
