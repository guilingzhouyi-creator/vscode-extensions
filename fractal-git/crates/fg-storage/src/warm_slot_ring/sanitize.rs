//! Module: fg-storage::warm_slot_ring::sanitize — Zero-Leakage Warm Slot Directory Sanitizer
//! File Path: crates/fg-storage/src/warm_slot_ring/sanitize.rs
//! Architecture Role: Cleans recycled worktree directories without following symlinks/junctions,
//!   purges untracked secrets/artifacts and unverified writable edits, and emits a verified
//!   sorted [`super::codec::SlotManifestEntry`] list safe for subsequent reuse.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fg_core::models::{compute_object_oid, ObjectKind};

use super::codec::SlotManifestEntry;
use crate::materialized_cache::MAX_CACHED_BLOB_BYTES;

/// Safely clears read-only attributes and unlinks symlinks, junctions, or files recursively.
pub fn remove_slot_tree_safe(root: &Path) -> io::Result<()> {
    let root_meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_reparse_or_symlink(root, &root_meta) {
        return remove_reparse_link(root, &root_meta);
    }
    if !root_meta.is_dir() {
        clear_readonly_attr(root, &root_meta);
        return fs::remove_file(root);
    }

    let mut pending_dirs = vec![root.to_path_buf()];
    while let Some(dir_path) = pending_dirs.pop() {
        if let Ok(dir_meta) = fs::symlink_metadata(&dir_path) {
            clear_readonly_attr(&dir_path, &dir_meta);
        }
        let iter = match fs::read_dir(&dir_path) {
            Ok(iter) => iter,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        for child_res in iter {
            let child_entry = child_res?;
            let child_path = child_entry.path();
            let Ok(child_meta) = fs::symlink_metadata(&child_path) else {
                continue;
            };
            if is_reparse_or_symlink(&child_path, &child_meta) {
                remove_reparse_link(&child_path, &child_meta)?;
                continue;
            }
            clear_readonly_attr(&child_path, &child_meta);
            if child_meta.is_dir() {
                pending_dirs.push(child_path);
            }
        }
    }

    match fs::remove_dir_all(root) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Sanitizes `slot_dir` against `expected` and returns only verified intact files.
pub fn sanitize_slot_directory(
    slot_dir: &Path,
    expected: &[SlotManifestEntry],
    verify_writable_hash: bool,
) -> io::Result<Vec<SlotManifestEntry>> {
    let pointer_file = slot_dir.join(".taxis");
    if let Ok(meta) = fs::symlink_metadata(&pointer_file) {
        if is_reparse_or_symlink(&pointer_file, &meta) {
            remove_reparse_link(&pointer_file, &meta)?;
        } else if meta.is_dir() {
            let _ = remove_slot_tree_safe(&pointer_file);
        } else {
            clear_readonly_attr(&pointer_file, &meta);
            let _ = fs::remove_file(&pointer_file);
        }
    }

    let mut expected_sorted: Vec<&SlotManifestEntry> = expected.iter().collect();
    expected_sorted.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));

    let mut retained = Vec::new();
    let mut all_dirs: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(slot_dir.to_path_buf(), String::new())];

    while let Some((abs_dir, rel_prefix)) = stack.pop() {
        let dir_iter = match fs::read_dir(&abs_dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        for child_res in dir_iter {
            let child_entry = child_res?;
            let child_path = child_entry.path();
            let Ok(child_meta) = fs::symlink_metadata(&child_path) else {
                continue;
            };
            if is_reparse_or_symlink(&child_path, &child_meta) {
                remove_reparse_link(&child_path, &child_meta)?;
                continue;
            }
            let file_name = child_entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                purge_unknown_entry(&child_path, &child_meta)?;
                continue;
            };
            if name_str == ".taxis" || name_str == ".git" {
                purge_unknown_entry(&child_path, &child_meta)?;
                continue;
            }
            let child_rel = join_rel_path(&rel_prefix, name_str);
            if child_meta.is_dir() {
                all_dirs.push(child_path.clone());
                stack.push((child_path, child_rel));
                continue;
            }
            if let Ok(idx) =
                expected_sorted.binary_search_by(|entry| entry.rel_path.as_str().cmp(&child_rel))
            {
                let spec = expected_sorted[idx];
                if verify_file_matches_spec(&child_path, &child_meta, spec, verify_writable_hash) {
                    retained.push(SlotManifestEntry {
                        rel_path: spec.rel_path.clone(),
                        oid: spec.oid,
                        mode: spec.mode,
                        size: child_meta.len(),
                        in_scope: spec.in_scope,
                    });
                    continue;
                }
            }
            clear_readonly_attr(&child_path, &child_meta);
            let _ = fs::remove_file(&child_path);
        }
    }

    for dir_path in all_dirs.into_iter().rev() {
        let _ = fs::remove_dir(dir_path);
    }
    retained.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));
    Ok(retained)
}

fn verify_file_matches_spec(
    file_path: &Path,
    meta: &fs::Metadata,
    spec: &SlotManifestEntry,
    verify_writable_hash: bool,
) -> bool {
    if !meta.is_file() {
        return false;
    }
    let disk_len = meta.len();
    if spec.size > 0 && disk_len != spec.size {
        return false;
    }
    if !spec.in_scope {
        return meta.permissions().readonly();
    }
    if !verify_writable_hash || disk_len > MAX_CACHED_BLOB_BYTES as u64 {
        return spec.size > 0 || disk_len == 0;
    }
    let Ok(bytes) = fs::read(file_path) else {
        return false;
    };
    compute_object_oid(ObjectKind::Blob, &bytes) == spec.oid
}

fn join_rel_path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        let mut combined = String::with_capacity(prefix.len() + 1 + name.len());
        combined.push_str(prefix);
        combined.push('/');
        combined.push_str(name);
        combined
    }
}

fn purge_unknown_entry(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    if meta.is_dir() {
        remove_slot_tree_safe(path)
    } else {
        clear_readonly_attr(path, meta);
        fs::remove_file(path)
    }
}

pub(crate) fn is_reparse_or_symlink(path: &Path, meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    fs::read_link(path).is_ok()
}

fn remove_reparse_link(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    clear_readonly_attr(path, meta);
    if meta.is_dir() {
        fs::remove_dir(path).or_else(|_| fs::remove_file(path))
    } else {
        fs::remove_file(path).or_else(|_| fs::remove_dir(path))
    }
}

pub(crate) fn clear_readonly_attr(path: &Path, meta: &fs::Metadata) {
    let mut perms = meta.permissions();
    if perms.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = fs::set_permissions(path, perms);
    }
}

pub(crate) fn clear_readonly_path(path: &Path) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    let mut perms = meta.permissions();
    if perms.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(path, perms)?;
    }
    Ok(())
}
