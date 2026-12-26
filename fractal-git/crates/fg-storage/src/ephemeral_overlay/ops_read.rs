//! Module: fg-storage::ephemeral_overlay::ops_read — Zero-Disk Overlay Query Operations
//! File Path: crates/fg-storage/src/ephemeral_overlay/ops_read.rs
//! Architecture Role: Serves `vfs_read`, `vfs_list`, `vfs_stat`, `vfs_grep`, and `vfs_diff_summary`
//!   over an immutable ODB base tree composed with an in-memory [`EphemeralOverlay`].

use std::collections::BTreeMap;
use std::io;

use fg_core::models::{compute_object_oid, FileMode, ObjectKind, Oid};

use super::codec::{EphemeralOverlay, OverlayEntry};
use super::paths::normalize_overlay_rel_path;
use crate::OdbRouter;

/// Base tree descriptor used when querying an [`EphemeralOverlay`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaseTreeEntry {
    pub oid: Oid,
    pub mode: FileMode,
}

/// Origin layer reported by [`vfs_stat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlaySource {
    Base,
    Overlay,
}

/// Metadata summary returned by [`vfs_stat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VfsStat {
    pub oid: Oid,
    pub size: usize,
    pub mode: FileMode,
    pub source: OverlaySource,
}

/// Line match emitted by [`vfs_grep`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsGrepHit {
    pub rel_path: String,
    pub line_number: usize,
    pub line: String,
}

/// Classified diff paths between an immutable base tree and an overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VfsDiffSummary {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
}

/// Reads effective file contents from overlay first, falling back to `odb` base blob.
pub fn vfs_read(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
    odb: &OdbRouter,
    rel_path: &str,
) -> io::Result<Option<Vec<u8>>> {
    let norm = normalize_overlay_rel_path(rel_path)?;
    match overlay.entries.get(&norm) {
        Some(OverlayEntry::Delete) => Ok(None),
        Some(OverlayEntry::Upsert { bytes, .. }) => Ok(Some(bytes.clone())),
        None => match base.get(&norm) {
            Some(base_entry) => Ok(Some(read_base_blob(odb, &base_entry.oid)?)),
            None => Ok(None),
        },
    }
}

/// Lists sorted repository-relative paths visible under `prefix` after applying `overlay`.
#[must_use]
pub fn vfs_list(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
    prefix: &str,
) -> Vec<String> {
    let normalized_prefix = prefix.trim_start_matches("./");
    let mut visible: Vec<String> = base
        .keys()
        .filter(|path| matches_prefix(path, normalized_prefix))
        .filter(|path| !overlay.entries.contains_key(*path))
        .cloned()
        .collect();
    for (rel_path, entry) in &overlay.entries {
        if matches_prefix(rel_path, normalized_prefix) && !matches!(entry, OverlayEntry::Delete) {
            visible.push(rel_path.to_owned());
        }
    }
    visible.sort();
    visible.dedup();
    visible
}

/// Returns OID, byte length, mode, and origin layer for `rel_path`.
pub fn vfs_stat(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
    odb: &OdbRouter,
    rel_path: &str,
) -> io::Result<Option<VfsStat>> {
    let norm = normalize_overlay_rel_path(rel_path)?;
    match overlay.entries.get(&norm) {
        Some(OverlayEntry::Delete) => Ok(None),
        Some(OverlayEntry::Upsert { bytes, mode }) => Ok(Some(VfsStat {
            oid: compute_object_oid(ObjectKind::Blob, bytes),
            size: bytes.len(),
            mode: *mode,
            source: OverlaySource::Overlay,
        })),
        None => match base.get(&norm) {
            Some(base_entry) => {
                let bytes = read_base_blob(odb, &base_entry.oid)?;
                Ok(Some(VfsStat {
                    oid: base_entry.oid,
                    size: bytes.len(),
                    mode: base_entry.mode,
                    source: OverlaySource::Base,
                }))
            }
            None => Ok(None),
        },
    }
}

/// Scans UTF-8 files in the effective tree matching `prefix` for substring `pattern`.
pub fn vfs_grep(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
    odb: &OdbRouter,
    pattern: &str,
    prefix: &str,
) -> io::Result<Vec<VfsGrepHit>> {
    if pattern.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "grep pattern cannot be empty",
        ));
    }
    let paths = vfs_list(base, overlay, prefix);
    let mut hits = Vec::new();
    for rel_path in paths {
        let Some(bytes) = vfs_read(base, overlay, odb, &rel_path)? else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        for (idx, line) in text.lines().enumerate() {
            if line.contains(pattern) {
                hits.push(VfsGrepHit {
                    rel_path: rel_path.to_owned(),
                    line_number: idx + 1,
                    line: line.to_owned(),
                });
            }
        }
    }
    Ok(hits)
}

/// Classifies all overlay mutations into added, modified, and deleted path lists.
#[must_use]
pub fn vfs_diff_summary(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
) -> VfsDiffSummary {
    let mut summary = VfsDiffSummary::default();
    for (rel_path, entry) in &overlay.entries {
        match entry {
            OverlayEntry::Delete => {
                if base.contains_key(rel_path) {
                    summary.deleted.push(rel_path.to_owned());
                }
            }
            OverlayEntry::Upsert { .. } => {
                if base.contains_key(rel_path) {
                    summary.modified.push(rel_path.to_owned());
                } else {
                    summary.added.push(rel_path.to_owned());
                }
            }
        }
    }
    summary
}

fn read_base_blob(odb: &OdbRouter, oid: &Oid) -> io::Result<Vec<u8>> {
    let (kind, shared) = odb
        .read_shared_required(oid)
        .map_err(|err| io_other("read base ODB blob", &err))?;
    if kind != ObjectKind::Blob {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "base entry OID is not a blob",
        ));
    }
    Ok(shared.as_ref().to_vec())
}

fn matches_prefix(rel_path: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    let clean_prefix = prefix.trim_end_matches('/');
    rel_path == clean_prefix
        || (rel_path.starts_with(clean_prefix)
            && rel_path.as_bytes().get(clean_prefix.len()) == Some(&b'/'))
}

#[cold]
fn io_other(action: &str, detail: &dyn std::fmt::Display) -> io::Error {
    io::Error::other(format!("{action}: {detail}"))
}
