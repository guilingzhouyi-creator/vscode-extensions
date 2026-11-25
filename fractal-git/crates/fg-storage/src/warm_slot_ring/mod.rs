//! Module: fg-storage::warm_slot_ring — Bounded Warm Worktree Slot Pool & Diff Reslicer
//! File Path: crates/fg-storage/src/warm_slot_ring/mod.rs
//! Architecture Role: Recycles clean worktree directories on the same volume into a bounded
//!   ring (`cache/warm-slots/slots.txm`) and matches new projections or slice changes to the
//!   highest-overlap warm slot so disk updates scale with O(diff files) instead of O(repo).

pub mod codec;
mod health;
mod overlap;
pub mod reslice;
mod reslice_io;
#[cfg(test)]
mod reslice_tests;
pub mod sanitize;
#[cfg(test)]
mod unit_tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fg_core::models::Oid;

pub use codec::{SlotManifestEntry, WarmSlotIndex, WarmSlotRecord};
pub use health::{WarmSlotHealthSummary, WarmSlotPruneReport};
pub use reslice::{reslice_slot_incremental, ResliceStats, ResliceTargetEntry};
pub use sanitize::{remove_slot_tree_safe, sanitize_slot_directory};

/// Default maximum warm worktree slots retained on disk.
pub const DEFAULT_MAX_WARM_SLOTS: usize = 6;
/// Subdirectory under `<common_dir>` storing warm worktree slots.
pub const WARM_SLOTS_SUBDIR: &str = "cache/warm-slots";
pub(super) const SLOTS_INDEX_FILE: &str = "slots.txm";
pub(super) const SLOTS_LOCK_FILE: &str = "slots.txm.lock";
pub(super) const LOCK_TIMEOUT_MS: u64 = 5_000;

/// Identity parameters describing a worktree being recycled into the warm ring.
#[derive(Debug, Clone, Copy)]
pub struct RecycleSlotMeta {
    pub base_tree_oid: Oid,
    pub scope_hash: u64,
    pub mode_discriminant: u8,
}

/// Claimed warm slot moved atomically into a target worktree destination directory.
#[derive(Debug, Clone)]
pub struct ClaimedWarmSlot {
    pub record: WarmSlotRecord,
}

/// Bounded same-volume ring managing reusable warm worktree directories.
pub struct WarmSlotRing {
    root: PathBuf,
    max_slots: usize,
}

impl WarmSlotRing {
    /// Opens a warm slot ring at `root` bounded by `max_slots` (`0` disables recycling).
    #[must_use]
    pub fn open(root: PathBuf, max_slots: usize) -> Self {
        Self { root, max_slots }
    }

    /// Opens the repository's default warm slot ring under `<common_dir>/cache/warm-slots`.
    #[must_use]
    pub fn open_default(common_dir: &Path) -> Self {
        Self::open(common_dir.join(WARM_SLOTS_SUBDIR), DEFAULT_MAX_WARM_SLOTS)
    }

    /// Returns the root directory containing `slots.txm` and `slot-<id>/` directories.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Sanitizes `src_dir` and recycles it into the warm ring, evicting oldest slots if full.
    pub fn recycle_worktree(
        &self,
        src_dir: &Path,
        meta: RecycleSlotMeta,
        expected_manifest: &[SlotManifestEntry],
        verify_writable_hash: bool,
    ) -> io::Result<Option<u64>> {
        if self.max_slots == 0
            || !src_dir.is_dir()
            || !crate::materialized_cache::same_volume(&self.root, src_dir)
        {
            return Ok(None);
        }
        fs::create_dir_all(&self.root)?;
        let lock_path = self.root.join(SLOTS_LOCK_FILE);
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire warm slot lock: {err}")))?;

        let idx_path = self.root.join(SLOTS_INDEX_FILE);
        let mut ring_idx = load_or_empty_index(&idx_path, self.max_slots);
        ring_idx.max_slots = self.max_slots;
        let slot_id = ring_idx.next_slot_id;
        ring_idx.next_slot_id = slot_id.saturating_add(1);

        let slot_dir = self.slot_dir(slot_id);
        if slot_dir.exists() {
            remove_slot_tree_safe(&slot_dir)?;
        }
        if fs::rename(src_dir, &slot_dir).is_err() {
            return Ok(None);
        }

        let clean_manifest =
            match sanitize_slot_directory(&slot_dir, expected_manifest, verify_writable_hash) {
                Ok(cleaned) => cleaned,
                Err(err) => {
                    let _ = remove_slot_tree_safe(&slot_dir);
                    return Err(err);
                }
            };

        ring_idx.slots.push(WarmSlotRecord {
            slot_id,
            base_tree_oid: meta.base_tree_oid,
            scope_hash: meta.scope_hash,
            mode_discriminant: meta.mode_discriminant,
            last_used_epoch: now_epoch_secs(),
            manifest: clean_manifest,
        });

        let mut evicted_dirs = Vec::new();
        while ring_idx.slots.len() > self.max_slots {
            if let Some((oldest_pos, _)) = ring_idx
                .slots
                .iter()
                .enumerate()
                .min_by_key(|(_, rec)| (rec.last_used_epoch, rec.slot_id))
            {
                let evicted = ring_idx.slots.remove(oldest_pos);
                evicted_dirs.push(self.slot_dir(evicted.slot_id));
            } else {
                break;
            }
        }
        ring_idx.save_atomic(&idx_path)?;
        drop(_lock);

        for old_dir in evicted_dirs {
            let _ = remove_slot_tree_safe(&old_dir);
        }
        Ok(Some(slot_id))
    }

    /// Claims the best matching warm slot and moves it atomically to `dst_dir`.
    pub fn claim_best_slot(
        &self,
        dst_dir: &Path,
        target_tree_oid: Oid,
        target_scope_hash: u64,
        target_sorted: &[(String, Oid, bool)],
    ) -> io::Result<Option<ClaimedWarmSlot>> {
        if self.max_slots == 0
            || !self.root.join(SLOTS_INDEX_FILE).is_file()
            || !crate::materialized_cache::same_volume(&self.root, dst_dir)
        {
            return Ok(None);
        }
        let lock_path = self.root.join(SLOTS_LOCK_FILE);
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire warm slot lock: {err}")))?;

        let idx_path = self.root.join(SLOTS_INDEX_FILE);
        let mut ring_idx = load_or_empty_index(&idx_path, self.max_slots);
        let Some(chosen_pos) =
            ring_idx.select_best_slot_index(target_tree_oid, target_scope_hash, target_sorted)
        else {
            return Ok(None);
        };
        let claimed = ring_idx.slots.remove(chosen_pos);
        ring_idx.save_atomic(&idx_path)?;
        drop(_lock);

        let slot_dir = self.slot_dir(claimed.slot_id);
        if !slot_dir.is_dir() {
            return Ok(None);
        }
        if dst_dir.exists() {
            let _ = fs::remove_dir(dst_dir);
        }
        if let Some(parent) = dst_dir.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        if fs::rename(&slot_dir, dst_dir).is_err() {
            let _ = remove_slot_tree_safe(&slot_dir);
            return Ok(None);
        }
        Ok(Some(ClaimedWarmSlot { record: claimed }))
    }

    fn slot_dir(&self, slot_id: u64) -> PathBuf {
        self.root.join(format!("slot-{slot_id}"))
    }
}

fn load_or_empty_index(idx_path: &Path, max_slots: usize) -> WarmSlotIndex {
    if idx_path.is_file() {
        WarmSlotIndex::load_verified(idx_path).unwrap_or_else(|_| WarmSlotIndex::empty(max_slots))
    } else {
        WarmSlotIndex::empty(max_slots)
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
