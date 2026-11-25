//! Module: fg-storage::env_seed::health — Seed Store Health & Prune Operations
//! File Path: crates/fg-storage/src/env_seed/health.rs
//! Architecture Role: Implements `prune_seed`, `prune_all`, and `inspect_health` for
//!   `EnvSeedStore` so `doctor`, `gc --prune-cache`, and `reclaim` share one verified backend.

use std::io;

use crate::warm_slot_ring::remove_slot_tree_safe;

use super::codec::{validate_seed_token, EnvSeedHealthSummary, EnvSeedIndex, EnvSeedPruneReport};
use super::fs_copy::dir_tree_bytes;
use super::{EnvSeedStore, INDEX_FILENAME, PAYLOADS_DIR, STAGING_DIR};

impl EnvSeedStore {
    /// Removes a single environment seed and its payload tree under lock.
    pub fn prune_seed(&self, seed_id: &str) -> io::Result<EnvSeedPruneReport> {
        validate_seed_token(seed_id, "seed_id")?;
        if !self.root.exists() {
            return Ok(EnvSeedPruneReport::default());
        }
        let _lock = self.acquire_lock()?;
        let index_path = self.root.join(INDEX_FILENAME);
        let (mut index, _) = EnvSeedIndex::load_or_empty(&index_path)?;
        let payload_dir = self.payload_dir(seed_id);
        let freed_bytes = dir_tree_bytes(&payload_dir);
        let before = index.records.len();
        index.records.retain(|entry| entry.seed_id != seed_id);
        remove_slot_tree_safe(&payload_dir)?;
        let removed_seeds = usize::from(index.records.len() < before || freed_bytes > 0);
        if index.records.len() != before {
            index.save_atomic(&index_path)?;
        }
        Ok(EnvSeedPruneReport {
            removed_seeds,
            freed_bytes,
        })
    }

    /// Removes all environment seeds and clears staging directories under lock.
    pub fn prune_all(&self) -> io::Result<EnvSeedPruneReport> {
        if !self.root.exists() {
            return Ok(EnvSeedPruneReport::default());
        }
        let _lock = self.acquire_lock()?;
        let index_path = self.root.join(INDEX_FILENAME);
        let (index, _) = EnvSeedIndex::load_or_empty(&index_path)?;
        let payloads_root = self.root.join(PAYLOADS_DIR);
        let freed_bytes = dir_tree_bytes(&payloads_root);
        let removed_seeds = index.records.len();
        remove_slot_tree_safe(&payloads_root)?;
        remove_slot_tree_safe(&self.root.join(STAGING_DIR))?;
        EnvSeedIndex::default().save_atomic(&index_path)?;
        Ok(EnvSeedPruneReport {
            removed_seeds,
            freed_bytes,
        })
    }

    /// Inspects `cache/env-seeds` health for `taxis doctor`.
    #[must_use]
    pub fn inspect_health(&self) -> EnvSeedHealthSummary {
        let index_path = self.root.join(INDEX_FILENAME);
        let Ok((index, corrupt)) = EnvSeedIndex::load_or_empty(&index_path) else {
            return EnvSeedHealthSummary {
                index_corrupt: true,
                ..EnvSeedHealthSummary::default()
            };
        };
        let mut total_bytes = 0u64;
        let mut missing_payloads = 0usize;
        for record in &index.records {
            total_bytes = total_bytes.saturating_add(record.total_bytes);
            if !self.payload_dir(&record.seed_id).is_dir() {
                missing_payloads += 1;
            }
        }
        EnvSeedHealthSummary {
            seed_count: index.records.len(),
            total_bytes,
            missing_payloads,
            index_corrupt: corrupt,
        }
    }
}
