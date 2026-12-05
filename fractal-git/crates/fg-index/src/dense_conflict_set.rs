//! Module: fg-index::dense_conflict_set — Sparse Side-Table for Merge Conflicts
//! File Path: crates/fg-index/src/dense_conflict_set.rs
//! Architecture Role: Bevy-style sparse side-table holding rare unresolved conflict slots without
//!   touching dense SoA hot columns.
//! Domain Governance Rules: FGT-IDX-001, FGT-PRF-001, FGT-COR-001.

use fg_core::error::FractalResult;

use super::GermanPathView;
use crate::conflict_stage::ConflictStageSlot;
use crate::entry::StagingEntry;

/// Bevy-style sparse side-table holding rare unresolved conflict slots without touching hot columns.
#[derive(Debug, Default, Clone)]
pub struct ConflictSparseSet {
    arena: Vec<u8>,
    keys: Vec<GermanPathView>,
    slots: Vec<ConflictStageSlot>,
}

impl ConflictSparseSet {
    /// Creates an empty conflict side-table (zero heap allocation).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            arena: Vec::new(),
            keys: Vec::new(),
            slots: Vec::new(),
        }
    }

    /// Returns the number of active conflict paths.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Reports whether zero conflicts are present.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Clears all conflict slots without freeing backing capacity.
    pub fn clear(&mut self) {
        self.arena.clear();
        self.keys.clear();
        self.slots.clear();
    }

    /// Records a conflict stage entry for normalized `key`.
    ///
    /// # Errors
    ///
    /// Returns [`fg_core::error::FractalError::IndexConflict`] if `arena` overflows `u32::MAX`.
    pub fn record_stage(&mut self, key: &str, entry: &StagingEntry) -> FractalResult<()> {
        match self
            .keys
            .binary_search_by(|view| view.cmp_str(&self.arena, key))
        {
            Ok(idx) => {
                self.slots[idx].record_stage(entry);
            }
            Err(ins_idx) => {
                let view = GermanPathView::from_str(&mut self.arena, key)?;
                let mut slot = ConflictStageSlot::new(key);
                slot.record_stage(entry);
                self.keys.insert(ins_idx, view);
                self.slots.insert(ins_idx, slot);
            }
        }
        Ok(())
    }

    /// Removes the conflict slot for `key`, returning whether one existed.
    pub fn remove(&mut self, key: &str) -> bool {
        if let Ok(idx) = self
            .keys
            .binary_search_by(|view| view.cmp_str(&self.arena, key))
        {
            let _ = self.keys.remove(idx);
            let _ = self.slots.remove(idx);
            if self.slots.is_empty() {
                self.arena.clear();
            }
            return true;
        }
        false
    }

    /// Looks up an active conflict slot by normalized `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&ConflictStageSlot> {
        let idx = self
            .keys
            .binary_search_by(|view| view.cmp_str(&self.arena, key))
            .ok()?;
        self.slots.get(idx)
    }

    /// Iterates over all active conflict slots in ascending key order.
    pub fn iter(&self) -> std::slice::Iter<'_, ConflictStageSlot> {
        self.slots.iter()
    }
}
