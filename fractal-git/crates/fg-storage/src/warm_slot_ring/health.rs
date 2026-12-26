//! Module: fg-storage::warm_slot_ring::health — Warm Slot Ring Inspection & Pruning
//! File Path: crates/fg-storage/src/warm_slot_ring/health.rs
//! Architecture Role: Verifies `slots.txm` CRC32C health for `taxis doctor` and reclaims
//!   recycled warm worktree directories on `taxis gc --prune-cache` or `taxis reclaim`.

use std::fs;
use std::io;

use super::codec::WarmSlotIndex;
use super::sanitize::remove_slot_tree_safe;
use super::{WarmSlotRing, LOCK_TIMEOUT_MS, SLOTS_INDEX_FILE, SLOTS_LOCK_FILE};

/// Health summary reported by [`WarmSlotRing::inspect_health`] for `taxis doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarmSlotHealthSummary {
    pub present: bool,
    pub slot_count: usize,
    pub max_slots: usize,
    pub healthy: bool,
    pub detail: String,
}

/// Reclamation count returned by [`WarmSlotRing::prune_all`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarmSlotPruneReport {
    pub slots_removed: usize,
}

impl WarmSlotRing {
    /// Inspects `slots.txm` CRC32C integrity for `taxis doctor`.
    #[must_use]
    pub fn inspect_health(&self) -> WarmSlotHealthSummary {
        let idx_path = self.root.join(SLOTS_INDEX_FILE);
        if !self.root.exists() || !idx_path.is_file() {
            return WarmSlotHealthSummary {
                present: self.root.exists(),
                slot_count: 0,
                max_slots: self.max_slots,
                healthy: true,
                detail: "no warm worktree slots allocated yet".to_owned(),
            };
        }
        match WarmSlotIndex::load_verified(&idx_path) {
            Ok(ring_idx) => WarmSlotHealthSummary {
                present: true,
                slot_count: ring_idx.slots.len(),
                max_slots: self.max_slots,
                healthy: true,
                detail: format!(
                    "{} warm slot(s) ready (cap={})",
                    ring_idx.slots.len(),
                    self.max_slots
                ),
            },
            Err(reason) => WarmSlotHealthSummary {
                present: true,
                slot_count: 0,
                max_slots: self.max_slots,
                healthy: false,
                detail: format!("corrupt slots.txm: {reason}"),
            },
        }
    }

    /// Removes all recycled slot directories and resets `slots.txm`.
    pub fn prune_all(&self) -> io::Result<WarmSlotPruneReport> {
        if !self.root.exists() {
            return Ok(WarmSlotPruneReport { slots_removed: 0 });
        }
        let lock_path = self.root.join(SLOTS_LOCK_FILE);
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire warm slot prune lock: {err}")))?;

        let idx_path = self.root.join(SLOTS_INDEX_FILE);
        let _ = fs::remove_file(&idx_path);
        let mut removed = 0usize;
        for dir_entry in fs::read_dir(&self.root)? {
            let child_entry = dir_entry?;
            let child_path = child_entry.path();
            if child_path.is_dir()
                && child_entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("slot-"))
                && remove_slot_tree_safe(&child_path).is_ok()
            {
                removed += 1;
            }
        }
        Ok(WarmSlotPruneReport {
            slots_removed: removed,
        })
    }
}
