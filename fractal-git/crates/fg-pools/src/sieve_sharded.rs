//! Module: fg-pools::sieve_sharded — Adaptive 16-Shard Scan-Resistant SIEVE Cache
//! File Path: crates/fg-pools/src/sieve_sharded.rs
//! Architecture Role: Multi-shard byte-budgeted SIEVE cache built on `SieveInner` with shared
//!   read-lock `AtomicBool` hit marking so concurrent readers never contend on write locks.

use std::hash::Hash;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use parking_lot::RwLock;

use super::sieve_ring_inner::{
    hash_sieve_key, SieveInner, DEFAULT_SHARD_COUNT, MIN_SHARDED_BUDGET_BYTES,
};
use super::SieveCacheStats;

/// 16-shard adaptive scan-resistant byte-budgeted SIEVE cache with shared read-lock hits.
pub struct ShardedSieveCache<K, V> {
    shards: Vec<RwLock<SieveInner<K, V>>>,
    shard_mask: usize,
    max_bytes: usize,
    total_bytes: AtomicUsize,
    hits: AtomicU64,
    misses: AtomicU64,
    evictions: AtomicU64,
}

impl<K: Hash + Eq + Clone, V> ShardedSieveCache<K, V> {
    /// Creates an empty sharded SIEVE cache bounded by `max_bytes`.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        let shard_count = if max_bytes >= MIN_SHARDED_BUDGET_BYTES {
            DEFAULT_SHARD_COUNT
        } else {
            1
        };
        let shards: Vec<RwLock<SieveInner<K, V>>> = (0..shard_count)
            .map(|_| RwLock::new(SieveInner::new()))
            .collect();
        Self {
            shards,
            shard_mask: shard_count - 1,
            max_bytes,
            total_bytes: AtomicUsize::new(0),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
        }
    }

    #[inline]
    fn shard_index(&self, key: &K) -> usize {
        if self.shard_mask == 0 {
            0
        } else {
            ((hash_sieve_key(key) >> 32) as usize) & self.shard_mask
        }
    }

    #[inline]
    fn adjust_total_bytes(&self, prev_bytes: usize, new_bytes: usize) {
        if new_bytes > prev_bytes {
            self.add_total_bytes(new_bytes - prev_bytes);
        } else if prev_bytes > new_bytes {
            self.sub_total_bytes(prev_bytes - new_bytes);
        }
    }

    #[inline]
    fn add_total_bytes(&self, delta: usize) {
        if delta > 0 {
            let _ = self
                .total_bytes
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    Some(current.saturating_add(delta))
                });
        }
    }

    #[inline]
    fn sub_total_bytes(&self, delta: usize) {
        if delta > 0 {
            let _ = self
                .total_bytes
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    Some(current.saturating_sub(delta))
                });
        }
    }

    /// Returns whether `key` is currently cached without altering its visited state.
    pub fn contains(&self, key: &K) -> bool {
        let idx = self.shard_index(key);
        self.shards[idx].read().entries.contains_key(key)
    }

    /// Returns a cloned value for `key` under a shared read lock, marking the slot visited.
    pub fn get(&self, key: &K) -> Option<V>
    where
        V: Clone,
    {
        self.get_cloned(key)
    }

    /// Returns a cloned value for `key` under a shared read lock, marking the slot visited.
    pub fn get_cloned(&self, key: &K) -> Option<V>
    where
        V: Clone,
    {
        let idx = self.shard_index(key);
        let guard = self.shards[idx].read();
        if let Some(&slot_idx) = guard.entries.get(key) {
            if let Some(Some(slot)) = guard.slots.get(slot_idx) {
                slot.visited.store(true, Ordering::Relaxed);
                self.hits.fetch_add(1, Ordering::Relaxed);
                return Some(slot.value.clone());
            }
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Inserts or replaces `(key, value)` accounting for `size_bytes`, evicting via SIEVE.
    pub fn insert(&self, key: K, value: V, size_bytes: usize) -> bool {
        let idx = self.shard_index(&key);
        let accounted_bytes = size_bytes.max(1);
        if self.max_bytes == 0 || accounted_bytes > self.max_bytes {
            let mut guard = self.shards[idx].write();
            if let Some((_, freed)) = guard.remove_entry(&key) {
                self.sub_total_bytes(freed);
            }
            return false;
        }
        let shard_budget = (self.max_bytes / self.shards.len()).max(accounted_bytes);
        let (inserted, evicted_here) = {
            let mut guard = self.shards[idx].write();
            let prev_bytes = guard.current_bytes;
            let outcome = guard.insert_with_budget(key, value, (accounted_bytes, shard_budget));
            let new_bytes = guard.current_bytes;
            self.adjust_total_bytes(prev_bytes, new_bytes);
            outcome
        };
        if evicted_here > 0 {
            self.evictions.fetch_add(evicted_here, Ordering::Relaxed);
        }
        if inserted {
            self.enforce_global_budget(idx);
        }
        inserted
    }

    fn enforce_global_budget(&self, origin_shard: usize) {
        let shard_count = self.shards.len();
        if shard_count <= 1 || self.total_bytes.load(Ordering::Acquire) <= self.max_bytes {
            return;
        }
        let max_passes = shard_count * 4;
        for _ in 0..max_passes {
            if self.total_bytes.load(Ordering::Acquire) <= self.max_bytes {
                return;
            }
            let mut pass_freed = 0usize;
            for offset in 1..shard_count {
                let current = self.total_bytes.load(Ordering::Acquire);
                if current <= self.max_bytes {
                    return;
                }
                let excess = current - self.max_bytes;
                let remaining_shards = shard_count - offset;
                let target = (excess / remaining_shards).max(1);
                let idx = (origin_shard + offset) & self.shard_mask;
                let (freed, evicted) = self.shards[idx].write().evict_up_to_bytes(target);
                if freed > 0 {
                    self.sub_total_bytes(freed);
                    self.evictions.fetch_add(evicted, Ordering::Relaxed);
                    pass_freed = pass_freed.saturating_add(freed);
                }
            }
            if pass_freed == 0 {
                break;
            }
        }
    }

    /// Removes `key` from the cache, returning its stored value if present.
    pub fn remove(&self, key: &K) -> Option<V> {
        let idx = self.shard_index(key);
        let mut guard = self.shards[idx].write();
        let (val, freed) = guard.remove_entry(key)?;
        self.sub_total_bytes(freed);
        Some(val)
    }

    /// Clears all shards and resets the global byte footprint.
    pub fn clear(&self) {
        for shard in &self.shards {
            let mut guard = shard.write();
            let cleared = guard.clear_all();
            if cleared > 0 {
                self.sub_total_bytes(cleared);
            }
        }
    }

    /// Number of active entries across all shards.
    pub fn len(&self) -> usize {
        self.shards
            .iter()
            .map(|shard| shard.read().entries.len())
            .sum()
    }

    /// Reports whether the cache holds zero entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Active cached byte footprint across all shards.
    pub fn current_bytes(&self) -> usize {
        self.total_bytes.load(Ordering::Acquire)
    }

    /// Configured global byte ceiling.
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Number of active lock shards (16 for budgets >= 16 KiB, else 1).
    pub fn shard_count(&self) -> usize {
        self.shards.len()
    }

    /// Snapshot of entry count, byte usage, hit/miss, and eviction counters.
    pub fn stats(&self) -> SieveCacheStats {
        let mut entries = 0usize;
        let mut current_bytes = 0usize;
        for shard in &self.shards {
            let guard = shard.read();
            entries = entries.saturating_add(guard.entries.len());
            current_bytes = current_bytes.saturating_add(guard.current_bytes);
        }
        SieveCacheStats {
            entries,
            current_bytes,
            max_bytes: self.max_bytes,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            evictions: self.evictions.load(Ordering::Relaxed),
        }
    }
}
