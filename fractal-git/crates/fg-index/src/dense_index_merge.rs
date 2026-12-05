//! Module: fg-index::dense_index_merge — Delta Merge, Arena Compaction & Sorted Iterator
//! File Path: crates/fg-index/src/dense_index_merge.rs
//! Architecture Role: Two-way sorted merge, dead-byte arena compaction, and zero-allocation ordered
//!   iterator over [`super::DenseIndexColumns`].
//! Domain Governance Rules: FGT-IDX-001, FGT-PRF-001, FGT-COR-001.

use std::cmp::Ordering;

use super::dense_path_view::INLINE_CAP;
use super::{
    ColumnTable, DenseIndexColumns, DenseRowSlot, GermanPathView, IndexEntryRef,
    ARENA_COMPACT_MIN_BYTES, FLAG_TOMBSTONE,
};

impl DenseIndexColumns {
    pub(super) fn account_dead_view(&mut self, view: GermanPathView) {
        if view.byte_len() > INLINE_CAP {
            self.arena_dead_bytes = self.arena_dead_bytes.saturating_add(view.byte_len());
        }
    }

    pub(super) fn merge_delta_into_main(&mut self) {
        let est = self.live_count;
        let mut merged = ColumnTable {
            keys: Vec::with_capacity(est),
            modes: Vec::with_capacity(est),
            oids: Vec::with_capacity(est),
            flags: Vec::with_capacity(est),
        };
        let (mut m_i, mut d_i) = (0usize, 0usize);
        let (m_len, d_len) = (self.main.keys.len(), self.delta.keys.len());
        while m_i < m_len || d_i < d_len {
            let take_delta = if m_i >= m_len {
                Ordering::Greater
            } else if d_i >= d_len {
                Ordering::Less
            } else {
                self.main.keys[m_i].cmp_views(&self.delta.keys[d_i], &self.path_arena)
            };
            match take_delta {
                Ordering::Less => {
                    merged.push_raw(
                        self.main.keys[m_i],
                        DenseRowSlot {
                            mode: self.main.modes[m_i],
                            oid: self.main.oids[m_i],
                            flag: self.main.flags[m_i],
                        },
                    );
                    m_i += 1;
                }
                Ordering::Equal => {
                    let df = self.delta.flags[d_i];
                    if (df & FLAG_TOMBSTONE) == 0 {
                        merged.push_raw(
                            self.delta.keys[d_i],
                            DenseRowSlot {
                                mode: self.delta.modes[d_i],
                                oid: self.delta.oids[d_i],
                                flag: df,
                            },
                        );
                    } else {
                        self.account_dead_view(self.main.keys[m_i]);
                    }
                    m_i += 1;
                    d_i += 1;
                }
                Ordering::Greater => {
                    let df = self.delta.flags[d_i];
                    if (df & FLAG_TOMBSTONE) == 0 {
                        merged.push_raw(
                            self.delta.keys[d_i],
                            DenseRowSlot {
                                mode: self.delta.modes[d_i],
                                oid: self.delta.oids[d_i],
                                flag: df,
                            },
                        );
                    }
                    d_i += 1;
                }
            }
        }
        self.live_count = merged.keys.len();
        self.main = merged;
        self.delta.clear();
        self.maybe_compact_arena();
    }

    pub(super) fn maybe_compact_arena(&mut self) {
        if self.arena_dead_bytes < ARENA_COMPACT_MIN_BYTES
            || self.arena_dead_bytes.saturating_mul(4) <= self.path_arena.len()
        {
            return;
        }
        let mut new_arena =
            Vec::with_capacity(self.path_arena.len().saturating_sub(self.arena_dead_bytes));
        for view in &mut self.main.keys {
            if view.byte_len() > INLINE_CAP {
                let slice = view.as_str(&self.path_arena);
                if let Ok(repacked) = GermanPathView::from_str(&mut new_arena, slice) {
                    *view = repacked;
                }
            }
        }
        self.path_arena = new_arena;
        self.arena_dead_bytes = 0;
    }
}

/// Zero-allocation two-way sorted iterator over [`DenseIndexColumns`].
#[derive(Debug, Clone)]
pub struct DenseIndexIter<'a> {
    pub(super) cols: &'a DenseIndexColumns,
    pub(super) main_idx: usize,
    pub(super) delta_idx: usize,
    pub(super) remaining: usize,
}

impl<'a> Iterator for DenseIndexIter<'a> {
    type Item = IndexEntryRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let m_len = self.cols.main.keys.len();
        let d_len = self.cols.delta.keys.len();
        loop {
            if self.main_idx >= m_len && self.delta_idx >= d_len {
                self.remaining = 0;
                return None;
            }
            let ord = if self.main_idx >= m_len {
                Ordering::Greater
            } else if self.delta_idx >= d_len {
                Ordering::Less
            } else {
                self.cols.main.keys[self.main_idx]
                    .cmp_views(&self.cols.delta.keys[self.delta_idx], &self.cols.path_arena)
            };
            match ord {
                Ordering::Less => {
                    let entry = self
                        .cols
                        .main
                        .entry_at(&self.cols.path_arena, self.main_idx);
                    self.main_idx += 1;
                    self.remaining = self.remaining.saturating_sub(1);
                    return Some(entry);
                }
                Ordering::Equal => {
                    let df = self.cols.delta.flags[self.delta_idx];
                    self.main_idx += 1;
                    let d_idx = self.delta_idx;
                    self.delta_idx += 1;
                    if (df & FLAG_TOMBSTONE) == 0 {
                        self.remaining = self.remaining.saturating_sub(1);
                        return Some(self.cols.delta.entry_at(&self.cols.path_arena, d_idx));
                    }
                }
                Ordering::Greater => {
                    let df = self.cols.delta.flags[self.delta_idx];
                    let d_idx = self.delta_idx;
                    self.delta_idx += 1;
                    if (df & FLAG_TOMBSTONE) == 0 {
                        self.remaining = self.remaining.saturating_sub(1);
                        return Some(self.cols.delta.entry_at(&self.cols.path_arena, d_idx));
                    }
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for DenseIndexIter<'_> {}
