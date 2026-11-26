//! Module: fg-index — Windows `FindFirstFileExW` Directory Enumerator
//! File Path: crates/fg-index/src/fs_enum_win.rs
//! Architecture Role: High-throughput Win32 `FindFirstFileExW` + `FindExInfoBasic` +
//!   `FIND_FIRST_EX_LARGE_FETCH` directory enumerator avoiding per-entry `stat` syscalls.
//! Dependencies & Triggers: Called exclusively from `fs_enum.rs` on Windows targets.
//! Responsibilities: Wide long-path pattern construction, RAII `FindClose`, safe reparse-point
//!   classification, and Windows `FILETIME` to Unix epoch conversion.
//! Exit Semantics & Design Rationale:
//!   - Symlinks and NTFS mount-point junctions (`FILE_ATTRIBUTE_REPARSE_POINT` with
//!     `IO_REPARSE_TAG_SYMLINK` or `IO_REPARSE_TAG_MOUNT_POINT`) always yield `is_symlink = true`
//!     and `is_dir = false` so directory traversals never follow symlinks/junctions.
//!   - Zero external FFI crates; every `unsafe` block carries an explicit 3-part `// SAFETY:` proof.

use std::io;
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use crate::fs_enum::FastDirEntry;

#[path = "fs_enum_win_ffi.rs"]
mod ffi;

use self::ffi::{
    FindFirstFileExW, FindHandle, FindNextFileW, Win32FindDataW, ERROR_FILE_NOT_FOUND,
    ERROR_NO_MORE_FILES, FIND_EX_INFO_BASIC, FIND_EX_SEARCH_NAME_MATCH, FIND_FIRST_EX_LARGE_FETCH,
    INVALID_HANDLE_VALUE, REPARSE_TAG_NAME_SURROGATE_BIT,
};
pub(crate) use self::ffi::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT};
#[cfg(test)]
pub(crate) use self::ffi::{IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK};

const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const TICKS_PER_SECOND: u64 = 10_000_000;
const LONG_PATH_THRESHOLD: usize = 240;

/// Converts a Win32 `FILETIME` (100ns ticks since 1601-01-01) to Unix `(secs, nanos)`.
pub(crate) fn filetime_to_unix(low: u32, high: u32) -> (i64, u32) {
    let ticks = (u64::from(high) << 32) | u64::from(low);
    if ticks == 0 {
        return (0, 0);
    }
    let total_secs = i64::try_from(ticks / TICKS_PER_SECOND).unwrap_or(i64::MAX);
    let rem_ticks = ticks % TICKS_PER_SECOND;
    (
        total_secs.saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS),
        (rem_ticks * 100) as u32,
    )
}

/// Classifies Win32 file attributes and reparse tag into `(is_dir, is_symlink)`.
///
/// Treats every Win32 name-surrogate reparse point (`IsReparseTagNameSurrogate`, bit 29) as a
/// symlink/junction so directory traversals never descend through symlinks, mount points, or LX links.
pub(crate) const fn classify_find_attributes(attrs: u32, reparse_tag: u32) -> (bool, bool) {
    let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
    let is_symlink = is_reparse && (reparse_tag & REPARSE_TAG_NAME_SURROGATE_BIT) != 0;
    let is_dir = !is_symlink && (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
    (is_dir, is_symlink)
}

/// Resolves `.` and `..` components on an absolute path before attaching a `\\?\` verbatim prefix.
fn normalize_abs_path(dir: &Path) -> PathBuf {
    let mut kept: Vec<Component<'_>> = Vec::new();
    for component in dir.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(kept.last(), Some(Component::Normal(_))) {
                    kept.pop();
                }
            }
            other => kept.push(other),
        }
    }
    kept.into_iter().collect()
}

/// Encodes `path` to UTF-16 with `/` normalized to `\`.
fn encode_wide_backslashes(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .map(|unit| {
            if unit == b'/' as u16 {
                b'\\' as u16
            } else {
                unit
            }
        })
        .collect()
}

/// Builds a NUL-terminated UTF-16 `<dir>\*` search pattern with automatic `\\?\` long-path prefix.
pub(crate) fn build_search_pattern_wide(dir: &Path) -> io::Result<Vec<u16>> {
    if dir.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "empty directory path",
        ));
    }

    let mut normalized = encode_wide_backslashes(dir);
    if normalized.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory path contains interior NUL",
        ));
    }

    let has_verbat_prefix =
        normalized.starts_with(&[92, 92, 63, 92]) || normalized.starts_with(&[92, 92, 46, 92]);

    if dir.is_absolute() && normalized.len() >= LONG_PATH_THRESHOLD && !has_verbat_prefix {
        let clean_wide = encode_wide_backslashes(&normalize_abs_path(dir));
        let mut prefixed = Vec::with_capacity(clean_wide.len() + 12);
        if clean_wide.starts_with(&[92, 92]) {
            prefixed.extend_from_slice(&[
                92,
                92,
                63,
                92,
                b'U' as u16,
                b'N' as u16,
                b'C' as u16,
                92,
            ]);
            prefixed.extend_from_slice(&clean_wide[2..]);
        } else {
            prefixed.extend_from_slice(&[92, 92, 63, 92]);
            prefixed.extend_from_slice(&clean_wide);
        }
        normalized = prefixed;
    }

    if !normalized.ends_with(&[b'\\' as u16]) {
        normalized.push(b'\\' as u16);
    }
    normalized.push(b'*' as u16);
    normalized.push(0);
    Ok(normalized)
}

fn decode_find_entry(record: &Win32FindDataW) -> Option<FastDirEntry> {
    let name_len = record
        .c_file_name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(record.c_file_name.len());
    let name_units = &record.c_file_name[..name_len];
    if name_units.is_empty()
        || name_units == [b'.' as u16]
        || name_units == [b'.' as u16, b'.' as u16]
    {
        return None;
    }

    let (is_dir, is_symlink) =
        classify_find_attributes(record.dw_file_attributes, record.dw_reserved0);
    let size = if is_dir {
        0
    } else {
        (u64::from(record.n_file_size_high) << 32) | u64::from(record.n_file_size_low)
    };
    let (mtime_secs, mtime_nanos) = filetime_to_unix(
        record.ft_last_write_time.dw_low_date_time,
        record.ft_last_write_time.dw_high_date_time,
    );
    let (ctime_secs, ctime_nanos) = filetime_to_unix(
        record.ft_creation_time.dw_low_date_time,
        record.ft_creation_time.dw_high_date_time,
    );

    Some(FastDirEntry {
        name: String::from_utf16_lossy(name_units),
        is_dir,
        is_symlink,
        size,
        mtime_secs,
        mtime_nanos,
        ctime_secs,
        ctime_nanos,
    })
}

/// Enumerates all entries in `dir` via `FindFirstFileExW` without sorting or extra `stat` calls.
pub(crate) fn for_each_dir_entry_win<F>(dir: &Path, mut visitor: F) -> io::Result<()>
where
    F: FnMut(FastDirEntry) -> ControlFlow<()>,
{
    let pattern = build_search_pattern_wide(dir)?;
    let mut find_record = Win32FindDataW::zeroed();

    // SAFETY:
    // - Preconditions: `pattern` is NUL-terminated UTF-16; `find_record` is valid writable memory.
    // - Invariants: `FindExInfoBasic` and `FindExSearchNameMatch` match `Win32FindDataW` ABI.
    // - Postconditions: Returns either `INVALID_HANDLE_VALUE` or a live search handle.
    let raw_handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FIND_EX_INFO_BASIC,
            &mut find_record,
            FIND_EX_SEARCH_NAME_MATCH,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if raw_handle.is_null() || raw_handle == INVALID_HANDLE_VALUE {
        let os_err = io::Error::last_os_error();
        if matches!(
            os_err.raw_os_error(),
            Some(ERROR_FILE_NOT_FOUND | ERROR_NO_MORE_FILES)
        ) && dir.is_dir()
        {
            return Ok(());
        }
        return Err(os_err);
    }

    let find_handle = FindHandle(raw_handle);

    loop {
        if let Some(entry) = decode_find_entry(&find_record) {
            if visitor(entry).is_break() {
                break;
            }
        }

        // SAFETY:
        // - Preconditions: `find_handle.0` is an open search handle; `find_record` is valid.
        // - Invariants: Handle stays valid for the lifetime of `find_handle`.
        // - Postconditions: Returns non-zero with populated `find_record` or 0 on end/error.
        let has_next = unsafe { FindNextFileW(find_handle.0, &mut find_record) };
        if has_next == 0 {
            let os_err = io::Error::last_os_error();
            if matches!(
                os_err.raw_os_error(),
                Some(ERROR_NO_MORE_FILES | ERROR_FILE_NOT_FOUND)
            ) {
                break;
            }
            return Err(os_err);
        }
    }

    Ok(())
}
