//! Module: fg-storage::warm_slot_ring::reslice — Incremental Warm Slot Diff Materializer
//! File Path: crates/fg-storage/src/warm_slot_ring/reslice.rs
//! Architecture Role: Transforms an existing or claimed worktree directory from `prev_manifest`
//!   to `target_entries` in O(diff) I/O while enforcing NTFS hardlink Detach-on-Write and
//!   never overwriting a read-only CAS hardlink in-place.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fg_core::models::{FileMode, Oid};

use super::codec::SlotManifestEntry;
use super::reslice_io::{
    ensure_parent_cached, reassert_cas_readonly, remove_existing_slot_file, remove_stale_slot_file,
    safe_slot_path, write_from_cas_or_odb,
};
use crate::{MaterializeOutcome, MaterializedBlobPool, OdbRouter};

/// Target file specification consumed by [`reslice_slot_incremental`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResliceTargetEntry {
    pub rel_path: String,
    pub oid: Oid,
    pub mode: FileMode,
    pub size: u64,
    pub in_scope: bool,
}

/// Telemetry counts produced by [`reslice_slot_incremental`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResliceStats {
    pub noop_files: usize,
    pub scope_flipped_to_writable: usize,
    pub scope_flipped_to_readonly: usize,
    pub diff_written: usize,
    pub removed: usize,
    pub cas_hits: usize,
}

/// Applies incremental tree and scope differences onto `worktree_root` in sorted path order.
pub fn reslice_slot_incremental(
    worktree_root: &Path,
    prev_manifest: &[SlotManifestEntry],
    target_entries: &[ResliceTargetEntry],
    odb: &OdbRouter,
    pool: &MaterializedBlobPool,
) -> io::Result<ResliceStats> {
    let mut stats = ResliceStats::default();
    let same_vol = pool.is_same_volume_as(worktree_root);
    let mut created_dirs: HashSet<PathBuf> = HashSet::new();
    let mut populated_cas: Vec<(Oid, u64)> = Vec::new();
    let (mut p_idx, mut t_idx) = (0usize, 0usize);

    while p_idx < prev_manifest.len() || t_idx < target_entries.len() {
        let cmp = match (prev_manifest.get(p_idx), target_entries.get(t_idx)) {
            (Some(prev_entry), Some(target_entry)) => {
                prev_entry.rel_path.cmp(&target_entry.rel_path)
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => break,
        };
        match cmp {
            Ordering::Less => {
                let prev_entry = &prev_manifest[p_idx];
                p_idx += 1;
                remove_stale_slot_file(worktree_root, &prev_entry.rel_path, pool, prev_entry)?;
                stats.removed += 1;
            }
            Ordering::Greater => {
                let target_entry = &target_entries[t_idx];
                t_idx += 1;
                materialize_diff_file(
                    (worktree_root, odb, pool, same_vol),
                    None,
                    target_entry,
                    (&mut created_dirs, &mut populated_cas, &mut stats),
                )?;
            }
            Ordering::Equal => {
                let prev_entry = &prev_manifest[p_idx];
                let target_entry = &target_entries[t_idx];
                p_idx += 1;
                t_idx += 1;
                reconcile_matched_entry(
                    (worktree_root, odb, pool, same_vol),
                    prev_entry,
                    target_entry,
                    (&mut created_dirs, &mut populated_cas, &mut stats),
                )?;
            }
        }
    }

    let _ = pool.commit_ring_batch(&populated_cas);
    Ok(stats)
}

fn reconcile_matched_entry(
    ctx: (&Path, &OdbRouter, &MaterializedBlobPool, bool),
    prev_entry: &SlotManifestEntry,
    target_entry: &ResliceTargetEntry,
    acc: (
        &mut HashSet<PathBuf>,
        &mut Vec<(Oid, u64)>,
        &mut ResliceStats,
    ),
) -> io::Result<()> {
    let (worktree_root, _, pool, same_vol) = ctx;
    let dst = safe_slot_path(worktree_root, &target_entry.rel_path)?;
    if prev_entry.oid == target_entry.oid && prev_entry.mode == target_entry.mode {
        if let Ok(meta) = fs::symlink_metadata(&dst) {
            if meta.is_file() && !meta.file_type().is_symlink() {
                if prev_entry.in_scope == target_entry.in_scope {
                    let perm_ok = !target_entry.in_scope
                        || !meta.permissions().readonly()
                        || crate::reflink::set_readonly(&dst, false).is_ok();
                    if perm_ok && (target_entry.in_scope || meta.permissions().readonly()) {
                        acc.2.noop_files += 1;
                        return Ok(());
                    }
                } else if target_entry.in_scope {
                    let detached = crate::reflink::detach_for_write(&dst)
                        .map_err(|err| io::Error::other(format!("detach for write: {err}")))?;
                    reassert_cas_readonly(pool, &prev_entry.oid);
                    let _ = detached;
                    acc.2.scope_flipped_to_writable += 1;
                    return Ok(());
                } else {
                    remove_existing_slot_file(&dst, pool, Some(prev_entry))?;
                    ensure_parent_cached(&dst, acc.0)?;
                    let outcome =
                        write_from_cas_or_odb(ctx.1, pool, same_vol, target_entry, &dst, acc.1)?;
                    if !matches!(
                        outcome,
                        MaterializeOutcome::MissPopulated | MaterializeOutcome::BypassedOversize
                    ) {
                        acc.2.cas_hits += 1;
                    }
                    acc.2.scope_flipped_to_readonly += 1;
                    return Ok(());
                }
            }
        }
    }
    materialize_diff_file(ctx, Some(prev_entry), target_entry, acc)
}

fn materialize_diff_file(
    ctx: (&Path, &OdbRouter, &MaterializedBlobPool, bool),
    prev_entry: Option<&SlotManifestEntry>,
    target_entry: &ResliceTargetEntry,
    acc: (
        &mut HashSet<PathBuf>,
        &mut Vec<(Oid, u64)>,
        &mut ResliceStats,
    ),
) -> io::Result<()> {
    let (worktree_root, odb, pool, same_vol) = ctx;
    let dst = safe_slot_path(worktree_root, &target_entry.rel_path)?;
    ensure_parent_cached(&dst, acc.0)?;
    remove_existing_slot_file(&dst, pool, prev_entry)?;

    let outcome = write_from_cas_or_odb(odb, pool, same_vol, target_entry, &dst, acc.1)?;
    if !matches!(
        outcome,
        MaterializeOutcome::MissPopulated | MaterializeOutcome::BypassedOversize
    ) {
        acc.2.cas_hits += 1;
    }
    acc.2.diff_written += 1;
    Ok(())
}
