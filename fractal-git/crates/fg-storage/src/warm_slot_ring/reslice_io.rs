//! Module: fg-storage::warm_slot_ring::reslice_io — Slot File Materialization & Cleanup I/O
//! File Path: crates/fg-storage/src/warm_slot_ring/reslice_io.rs
//! Architecture Role: Executes CAS-first blob materialization, safe parent directory caching,
//!   stale file unlinking, and read-only reassertion on shared CAS objects during diff reslicing.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use fg_core::models::FileMode;
use fg_core::models::{ObjectKind, Oid};

use super::codec::SlotManifestEntry;
use super::reslice::ResliceTargetEntry;
use crate::{MaterializeOutcome, MaterializeTargetKind, MaterializedBlobPool, OdbRouter};

pub(super) fn write_from_cas_or_odb(
    odb: &OdbRouter,
    pool: &MaterializedBlobPool,
    same_vol: bool,
    target_entry: &ResliceTargetEntry,
    dst: &Path,
    populated_cas: &mut Vec<(Oid, u64)>,
) -> io::Result<MaterializeOutcome> {
    let kind = if target_entry.in_scope {
        MaterializeTargetKind::WritableInScope
    } else {
        MaterializeTargetKind::ReadOnlyGhost
    };
    let outcome = if let Some(hit) =
        pool.materialize_if_present_on_volume(&target_entry.oid, dst, kind, same_vol)
    {
        hit
    } else {
        let (obj_kind, payload) = odb
            .read_shared_required(&target_entry.oid)
            .map_err(|err| io::Error::other(format!("read ODB blob: {err}")))?;
        if obj_kind != ObjectKind::Blob {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "reslice target OID is not a blob",
            ));
        }
        let (pop_outcome, should_commit) =
            pool.populate_and_materialize(&target_entry.oid, payload.as_ref(), dst, kind)?;
        if should_commit {
            populated_cas.push((target_entry.oid, payload.len() as u64));
        }
        pop_outcome
    };
    #[cfg(unix)]
    if target_entry.in_scope && target_entry.mode == FileMode::ExecutableFile {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(0o755));
    }
    Ok(outcome)
}

pub(super) fn safe_slot_path(root: &Path, rel_path: &str) -> io::Result<PathBuf> {
    fg_core::safe_join(root, rel_path)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))
}

pub(super) fn ensure_parent_cached(
    dst: &Path,
    created_dirs: &mut HashSet<PathBuf>,
) -> io::Result<()> {
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() && created_dirs.insert(parent.to_path_buf()) {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

pub(super) fn remove_stale_slot_file(
    worktree_root: &Path,
    rel_path: &str,
    pool: &MaterializedBlobPool,
    prev_entry: &SlotManifestEntry,
) -> io::Result<()> {
    let target = safe_slot_path(worktree_root, rel_path)?;
    remove_existing_slot_file(&target, pool, Some(prev_entry))?;
    let mut cur = target.parent();
    while let Some(dir) = cur {
        if dir == worktree_root {
            break;
        }
        if fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
    Ok(())
}

pub(super) fn remove_existing_slot_file(
    dst: &Path,
    pool: &MaterializedBlobPool,
    prev_entry: Option<&SlotManifestEntry>,
) -> io::Result<()> {
    let meta = match fs::symlink_metadata(dst) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if meta.file_type().is_symlink() || fs::read_link(dst).is_ok() {
        return fs::remove_file(dst).or_else(|_| fs::remove_dir(dst));
    }
    if meta.is_dir() {
        return super::sanitize::remove_slot_tree_safe(dst);
    }
    if meta.permissions().readonly() {
        let mut perms = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = fs::set_permissions(dst, perms);
    }
    fs::remove_file(dst)?;
    if let Some(prev) = prev_entry {
        if !prev.in_scope {
            reassert_cas_readonly(pool, &prev.oid);
        }
    }
    Ok(())
}

pub(super) fn reassert_cas_readonly(pool: &MaterializedBlobPool, oid: &Oid) {
    let cas_file = pool.blob_path(oid);
    if cas_file.is_file() {
        let _ = crate::reflink::set_readonly(&cas_file, true);
    }
}
