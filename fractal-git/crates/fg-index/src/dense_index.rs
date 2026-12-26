//! Module: fg-index::dense_index — German-String SoA Columns & Sparse Conflict Set
//! File Path: crates/fg-index/src/dense_index.rs
//! Architecture Role: Cache-friendly Data-Oriented Design backing storage for [`super::InMemoryIndexTree`].
//!   Uses 16-byte `GermanPathView` descriptors, parallel dense SoA hot columns, a bounded sorted
//!   delta buffer to avoid quadratic shifts, and a Bevy-style sparse side-table for merge conflicts.
//! Domain Governance Rules: FGT-IDX-001, FGT-PRF-001, FGT-COR-001.

use std::cmp::Ordering;

use fg_core::error::FractalResult;
use fg_core::models::{FileMode, IndexStage, Oid};

#[path = "dense_conflict_set.rs"]
mod dense_conflict_set;
#[path = "dense_index_merge.rs"]
mod dense_index_merge;
#[path = "dense_path_view.rs"]
mod dense_path_view;

pub use dense_conflict_set::ConflictSparseSet;
pub use dense_index_merge::DenseIndexIter;
pub use dense_path_view::{GermanPathView, IndexEntryRef};

const FLAG_SPARSE_DIR: u8 = 1 << 0;
pub(super) const FLAG_TOMBSTONE: u8 = 1 << 1;
const DELTA_FLUSH_CAP: usize = 128;
pub(super) const ARENA_COMPACT_MIN_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy)]
pub(super) struct DenseRowSlot {
    pub(super) mode: FileMode,
    pub(super) oid: Oid,
    pub(super) flag: u8,
}

#[derive(Debug, Default, Clone)]
pub(super) struct ColumnTable {
    pub(super) keys: Vec<GermanPathView>,
    pub(super) modes: Vec<FileMode>,
    pub(super) oids: Vec<Oid>,
    pub(super) flags: Vec<u8>,
}

impl ColumnTable {
    pub(super) fn clear(&mut self) {
        self.keys.clear();
        self.modes.clear();
        self.oids.clear();
        self.flags.clear();
    }

    pub(super) fn binary_search_key(&self, arena: &[u8], key: &str) -> Result<usize, usize> {
        self.keys.binary_search_by(|view| view.cmp_str(arena, key))
    }

    pub(super) fn push_raw(&mut self, key: GermanPathView, row: DenseRowSlot) {
        self.keys.push(key);
        self.modes.push(row.mode);
        self.oids.push(row.oid);
        self.flags.push(row.flag);
    }

    pub(super) fn insert_at(&mut self, idx: usize, key: GermanPathView, row: DenseRowSlot) {
        self.keys.insert(idx, key);
        self.modes.insert(idx, row.mode);
        self.oids.insert(idx, row.oid);
        self.flags.insert(idx, row.flag);
    }

    pub(super) fn remove_at(&mut self, idx: usize) -> (GermanPathView, u8) {
        let key = self.keys.remove(idx);
        let _ = self.modes.remove(idx);
        let _ = self.oids.remove(idx);
        let flag = self.flags.remove(idx);
        (key, flag)
    }

    pub(super) fn entry_at<'a>(&'a self, arena: &'a [u8], idx: usize) -> IndexEntryRef<'a> {
        IndexEntryRef {
            path_key: self.keys[idx].as_str(arena),
            mode: self.modes[idx],
            oid: self.oids[idx],
            stage: IndexStage::Normal,
            is_sparse_dir: (self.flags[idx] & FLAG_SPARSE_DIR) != 0,
        }
    }
}

/// Dense Struct-of-Arrays staging table backed by a single UTF-8 arena and a bounded delta buffer.
#[derive(Debug, Default, Clone)]
pub struct DenseIndexColumns {
    pub(super) path_arena: Vec<u8>,
    pub(super) arena_dead_bytes: usize,
    pub(super) main: ColumnTable,
    pub(super) delta: ColumnTable,
    pub(super) live_count: usize,
}

impl DenseIndexColumns {
    /// Creates an empty dense staging table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a dense staging table pre-sized for `capacity` entries.
    #[must_use]
    pub fn with_capacity(capacity: usize, arena_bytes: usize) -> Self {
        Self {
            path_arena: Vec::with_capacity(arena_bytes),
            arena_dead_bytes: 0,
            main: ColumnTable {
                keys: Vec::with_capacity(capacity),
                modes: Vec::with_capacity(capacity),
                oids: Vec::with_capacity(capacity),
                flags: Vec::with_capacity(capacity),
            },
            delta: ColumnTable::default(),
            live_count: 0,
        }
    }

    /// Returns the count of live staged entries in `O(1)` time.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.live_count
    }

    /// Reports whether the staging table contains no live entries.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.live_count == 0
    }

    /// Clears all staged entries while retaining allocated backing capacity.
    pub fn clear(&mut self) {
        self.path_arena.clear();
        self.arena_dead_bytes = 0;
        self.main.clear();
        self.delta.clear();
        self.live_count = 0;
    }

    /// Upserts a normalized key (`path_key`, without trailing `/`) into the dense table.
    ///
    /// # Errors
    ///
    /// Returns [`fg_core::error::FractalError::IndexConflict`] if arena offsets exceed `u32::MAX`.
    pub fn upsert_key(
        &mut self,
        key: &str,
        mode: FileMode,
        oid: Oid,
        is_sparse_dir: bool,
    ) -> FractalResult<()> {
        let flag = if is_sparse_dir { FLAG_SPARSE_DIR } else { 0 };
        if !self.delta.keys.is_empty() {
            if let Ok(d_idx) = self.delta.binary_search_key(&self.path_arena, key) {
                let was_tomb = (self.delta.flags[d_idx] & FLAG_TOMBSTONE) != 0;
                self.delta.modes[d_idx] = mode;
                self.delta.oids[d_idx] = oid;
                self.delta.flags[d_idx] = flag;
                if was_tomb {
                    self.live_count += 1;
                }
                return Ok(());
            }
        }

        if self.delta.keys.is_empty()
            && self
                .main
                .keys
                .last()
                .is_none_or(|last| last.cmp_str(&self.path_arena, key) == Ordering::Less)
        {
            let view = GermanPathView::from_str(&mut self.path_arena, key)?;
            self.main.push_raw(view, DenseRowSlot { mode, oid, flag });
            self.live_count += 1;
            return Ok(());
        }

        if let Ok(m_idx) = self.main.binary_search_key(&self.path_arena, key) {
            self.main.modes[m_idx] = mode;
            self.main.oids[m_idx] = oid;
            self.main.flags[m_idx] = flag;
            return Ok(());
        }

        let view = GermanPathView::from_str(&mut self.path_arena, key)?;
        let ins_idx = self
            .delta
            .binary_search_key(&self.path_arena, key)
            .unwrap_or_else(|pos| pos);
        self.delta
            .insert_at(ins_idx, view, DenseRowSlot { mode, oid, flag });
        self.live_count += 1;
        let flush_cap = (self.main.keys.len() / 8).clamp(DELTA_FLUSH_CAP, 1024);
        if self.delta.keys.len() >= flush_cap {
            self.merge_delta_into_main();
        }
        Ok(())
    }

    /// Removes `key` if currently live, returning `true` when an entry was deleted.
    pub fn remove_key(&mut self, key: &str) -> bool {
        if !self.delta.keys.is_empty() {
            if let Ok(d_idx) = self.delta.binary_search_key(&self.path_arena, key) {
                if (self.delta.flags[d_idx] & FLAG_TOMBSTONE) != 0 {
                    return false;
                }
                self.live_count -= 1;
                if self.main.binary_search_key(&self.path_arena, key).is_ok() {
                    self.delta.flags[d_idx] = FLAG_TOMBSTONE;
                } else {
                    let (removed, _) = self.delta.remove_at(d_idx);
                    self.account_dead_view(removed);
                }
                return true;
            }
        }

        let Ok(m_idx) = self.main.binary_search_key(&self.path_arena, key) else {
            return false;
        };
        self.live_count -= 1;
        if self.delta.keys.is_empty() && m_idx + 1 == self.main.keys.len() {
            let (removed, _) = self.main.remove_at(m_idx);
            self.account_dead_view(removed);
            return true;
        }
        let view = self.main.keys[m_idx];
        let ins_idx = self
            .delta
            .binary_search_key(&self.path_arena, key)
            .unwrap_or_else(|pos| pos);
        self.delta.insert_at(
            ins_idx,
            view,
            DenseRowSlot {
                mode: FileMode::RegularFile,
                oid: Oid::ZERO,
                flag: FLAG_TOMBSTONE,
            },
        );
        if self.delta.keys.len() >= DELTA_FLUSH_CAP {
            self.merge_delta_into_main();
        }
        true
    }

    /// Resolves a borrowed entry for normalized `key` in `O(log N)` with zero heap allocations.
    #[inline]
    #[must_use]
    pub fn get_key(&self, key: &str) -> Option<IndexEntryRef<'_>> {
        if !self.delta.keys.is_empty() {
            if let Ok(d_idx) = self.delta.binary_search_key(&self.path_arena, key) {
                if (self.delta.flags[d_idx] & FLAG_TOMBSTONE) != 0 {
                    return None;
                }
                return Some(self.delta.entry_at(&self.path_arena, d_idx));
            }
        }
        let m_idx = self.main.binary_search_key(&self.path_arena, key).ok()?;
        Some(self.main.entry_at(&self.path_arena, m_idx))
    }

    /// Returns a zero-allocation sorted iterator yielding [`IndexEntryRef`] in canonical key order.
    #[must_use]
    pub fn iter(&self) -> DenseIndexIter<'_> {
        DenseIndexIter {
            cols: self,
            main_idx: 0,
            delta_idx: 0,
            remaining: self.live_count,
        }
    }

    /// Merges the delta table into the main sorted table and compacts dead arena bytes if needed.
    pub fn compact(&mut self) {
        if !self.delta.keys.is_empty() {
            self.merge_delta_into_main();
        }
        self.maybe_compact_arena();
    }
}

#[cfg(test)]
#[path = "dense_index_tests.rs"]
mod tests;
