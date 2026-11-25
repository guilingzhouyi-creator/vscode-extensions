//! Module: fg-storage::warm_slot_ring::overlap — Sorted Manifest Overlap Scorer
//! File Path: crates/fg-storage/src/warm_slot_ring/overlap.rs
//! Architecture Role: Ranks cached warm worktree slots against a target tree/scope using
//!   linear two-pointer sorted intersection so incremental reslice picks minimum disk diff.

use std::cmp::Ordering;

use fg_core::models::Oid;

use super::codec::{SlotManifestEntry, WarmSlotIndex};

impl WarmSlotIndex {
    /// Selects the slot sharing maximum verified path/OID overlap with `target_sorted`.
    #[must_use]
    pub fn select_best_slot_index(
        &self,
        target_tree_oid: Oid,
        target_scope_hash: u64,
        target_sorted: &[(String, Oid, bool)],
    ) -> Option<usize> {
        let mut best: Option<(usize, u64, u64)> = None;
        for (slot_idx, slot) in self.slots.iter().enumerate() {
            let score =
                if slot.base_tree_oid == target_tree_oid && slot.scope_hash == target_scope_hash {
                    u64::MAX
                } else {
                    score_sorted_overlap(&slot.manifest, target_sorted)
                };
            let epoch = slot.last_used_epoch;
            let replace = match best {
                None => true,
                Some((_, best_score, best_epoch)) => {
                    score > best_score || (score == best_score && epoch > best_epoch)
                }
            };
            if replace {
                best = Some((slot_idx, score, epoch));
            }
        }
        best.map(|(slot_idx, _, _)| slot_idx)
    }
}

fn score_sorted_overlap(prev: &[SlotManifestEntry], target: &[(String, Oid, bool)]) -> u64 {
    let (mut p_idx, mut t_idx) = (0usize, 0usize);
    let mut score = 0u64;
    while p_idx < prev.len() && t_idx < target.len() {
        let prev_entry = &prev[p_idx];
        let (target_path, target_oid, target_scope) = &target[t_idx];
        match prev_entry.rel_path.cmp(target_path) {
            Ordering::Less => p_idx += 1,
            Ordering::Greater => t_idx += 1,
            Ordering::Equal => {
                if prev_entry.oid == *target_oid && prev_entry.in_scope == *target_scope {
                    score = score.saturating_add(4);
                } else if prev_entry.oid == *target_oid {
                    score = score.saturating_add(2);
                } else {
                    score = score.saturating_add(1);
                }
                p_idx += 1;
                t_idx += 1;
            }
        }
    }
    score
}
