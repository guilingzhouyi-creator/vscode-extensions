//! Module: fg-storage::ephemeral_overlay::ops_write — Overlay Mutation & Physical Flush
//! File Path: crates/fg-storage/src/ephemeral_overlay/ops_write.rs
//! Architecture Role: Mutates in-memory overlays (`vfs_write`, `vfs_edit_replace`, `vfs_edit_splice`,
//!   `vfs_remove`) and flushes overlay deltas to physical worktrees with Detach-on-Write safety.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fg_core::models::FileMode;

use super::codec::{EphemeralOverlay, OverlayEntry};
use super::ops_read::{vfs_read, BaseTreeEntry};
use super::paths::normalize_overlay_rel_path;
use crate::OdbRouter;

/// Counts emitted by [`vfs_edit_replace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VfsEditOutcome {
    pub replacements: usize,
    pub new_bytes: usize,
}

/// Physical flush counters returned by [`flush_overlay_to_worktree`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VfsFlushStats {
    pub written: usize,
    pub detached: usize,
    pub deleted: usize,
}

/// Writes or replaces `rel_path` in memory inside `overlay`.
pub fn vfs_write(
    overlay: &mut EphemeralOverlay,
    rel_path: &str,
    bytes: Vec<u8>,
    mode: FileMode,
) -> io::Result<()> {
    let norm = normalize_overlay_rel_path(rel_path)?;
    overlay
        .entries
        .insert(norm, OverlayEntry::Upsert { bytes, mode });
    Ok(())
}

/// Replaces literal occurrences of `find` with `replace` inside an effective VFS file.
pub fn vfs_edit_replace(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &mut EphemeralOverlay,
    odb: &OdbRouter,
    spec: (&str, &str, &str),
) -> io::Result<VfsEditOutcome> {
    let (rel_path, find, replace) = spec;
    if find.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "edit search text cannot be empty",
        ));
    }
    let norm = normalize_overlay_rel_path(rel_path)?;
    let mode = existing_mode(base, overlay, &norm);
    let current = vfs_read(base, overlay, odb, &norm)?.ok_or_else(|| not_found_err(&norm))?;
    let text = std::str::from_utf8(&current)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "target file is not UTF-8"))?;
    let replacements = text.matches(find).count();
    if replacements == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("pattern not found in '{norm}'"),
        ));
    }
    let updated = text.replace(find, replace).into_bytes();
    let new_bytes = updated.len();
    overlay.entries.insert(
        norm,
        OverlayEntry::Upsert {
            bytes: updated,
            mode,
        },
    );
    Ok(VfsEditOutcome {
        replacements,
        new_bytes,
    })
}

/// Splices `[offset..offset+delete_len)` with `insert` inside an effective VFS file.
pub fn vfs_edit_splice(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &mut EphemeralOverlay,
    odb: &OdbRouter,
    rel_path: &str,
    span: (usize, usize, &[u8]),
) -> io::Result<usize> {
    let (offset, delete_len, insert) = span;
    let norm = normalize_overlay_rel_path(rel_path)?;
    let mode = existing_mode(base, overlay, &norm);
    let current = vfs_read(base, overlay, odb, &norm)?.ok_or_else(|| not_found_err(&norm))?;
    let end = offset
        .checked_add(delete_len)
        .filter(|e| *e <= current.len())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "edit span out of bounds"))?;
    let mut updated = Vec::with_capacity(current.len() - delete_len + insert.len());
    updated.extend_from_slice(&current[..offset]);
    updated.extend_from_slice(insert);
    updated.extend_from_slice(&current[end..]);
    let new_len = updated.len();
    overlay.entries.insert(
        norm,
        OverlayEntry::Upsert {
            bytes: updated,
            mode,
        },
    );
    Ok(new_len)
}

/// Marks `rel_path` deleted inside `overlay`.
pub fn vfs_remove(overlay: &mut EphemeralOverlay, rel_path: &str) -> io::Result<()> {
    let norm = normalize_overlay_rel_path(rel_path)?;
    overlay.entries.insert(norm, OverlayEntry::Delete);
    Ok(())
}

/// Flushes only mutated overlay entries to `worktree_root`, detaching read-only hardlinks first.
pub fn flush_overlay_to_worktree(
    worktree_root: &Path,
    overlay: &EphemeralOverlay,
) -> io::Result<VfsFlushStats> {
    let mut stats = VfsFlushStats::default();
    let mut created_dirs: HashSet<PathBuf> = HashSet::new();
    for (rel_path, entry) in &overlay.entries {
        let dst = fg_core::safe_join(worktree_root, rel_path)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
        match entry {
            OverlayEntry::Delete => {
                if remove_worktree_target(&dst)? {
                    stats.deleted += 1;
                    prune_empty_ancestors(worktree_root, dst.parent());
                }
            }
            OverlayEntry::Upsert { bytes, mode } => {
                if let Some(parent) = dst.parent() {
                    if !parent.as_os_str().is_empty() && created_dirs.insert(parent.to_path_buf()) {
                        fs::create_dir_all(parent)?;
                    }
                }
                let detached = crate::reflink::detach_for_write(&dst)
                    .map_err(|err| io_other("detach target before flush", &err))?;
                if detached {
                    stats.detached += 1;
                }
                fg_core::write_file_atomic(&dst, bytes, *mode == FileMode::ExecutableFile)?;
                stats.written += 1;
            }
        }
    }
    Ok(stats)
}

fn existing_mode(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
    norm: &str,
) -> FileMode {
    match overlay.entries.get(norm) {
        Some(OverlayEntry::Upsert { mode, .. }) => *mode,
        _ => base
            .get(norm)
            .map_or(FileMode::RegularFile, |base_entry| base_entry.mode),
    }
}

fn remove_worktree_target(dst: &Path) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(dst) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if meta.permissions().readonly() {
        let mut perms = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = fs::set_permissions(dst, perms);
    }
    fs::remove_file(dst)?;
    Ok(true)
}

fn prune_empty_ancestors(root: &Path, start: Option<&Path>) {
    let mut current = start;
    while let Some(dir) = current {
        if dir == root || fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

#[cold]
fn not_found_err(rel_path: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("path '{rel_path}' not found in VFS overlay"),
    )
}

#[cold]
fn io_other(action: &str, detail: &dyn std::fmt::Display) -> io::Error {
    io::Error::other(format!("{action}: {detail}"))
}
