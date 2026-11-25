//! Module: fg-pools::sieve_ring — Scan-Resistant Bounded Byte-Size SIEVE Cache
//! File Path: crates/fg-pools/src/sieve_ring.rs
//! Architecture Role: High-concurrency bounded byte-budgeted cache implementing the SIEVE
//!   eviction algorithm (NSDI '24) with read-lock-only hit marking (`AtomicBool`) so
//!   steady-state lookups mutate zero linked-list pointers.

#[path = "sieve_ring_inner.rs"]
mod sieve_ring_inner;
#[cfg(test)]
#[path = "sieve_ring_tests.rs"]
mod sieve_ring_tests;
#[path = "sieve_sharded.rs"]
mod sieve_sharded;

use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::RwLock;

pub use sieve_ring_inner::SieveHasher;
use sieve_ring_inner::SieveInner;
pub use sieve_sharded::ShardedSieveCache;

/// Runtime telemetry counters for [`SieveRingCache`] and [`ShardedSieveCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SieveCacheStats {
    pub entries: usize,
    pub current_bytes: usize,
    pub max_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

/// Thread-safe byte-budgeted SIEVE cache with shared read-lock hit marking.
pub struct SieveRingCache<K, V> {
    max_bytes: usize,
    inner: RwLock<SieveInner<K, V>>,
    hits: AtomicU64,
    misses: AtomicU64,
    evictions: AtomicU64,
}

impl<K: Hash + Eq + Clone, V> SieveRingCache<K, V> {
    /// Creates an empty SIEVE cache bounded by `max_bytes`.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            inner: RwLock::new(SieveInner::new()),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
        }
    }

    /// Returns whether `key` is currently cached without altering its visited state.
    pub fn contains(&self, key: &K) -> bool {
        self.inner.read().entries.contains_key(key)
    }

    /// Returns a cloned value for `key` under a shared read lock, marking the slot visited.
    pub fn get_cloned(&self, key: &K) -> Option<V>
    where
        V: Clone,
    {
        let guard = self.inner.read();
        if let Some(&idx) = guard.entries.get(key) {
            if let Some(Some(slot)) = guard.slots.get(idx) {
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
        let accounted_bytes = size_bytes.max(1);
        if self.max_bytes == 0 || accounted_bytes > self.max_bytes {
            let _ = self.inner.write().remove_entry(&key);
            return false;
        }
        let mut guard = self.inner.write();
        let (inserted, evicted_here) =
            guard.insert_with_budget(key, value, (accounted_bytes, self.max_bytes));
        if evicted_here > 0 {
            self.evictions.fetch_add(evicted_here, Ordering::Relaxed);
        }
        inserted
    }

    /// Removes `key` from the cache, returning its stored value if present.
    pub fn remove(&self, key: &K) -> Option<V> {
        self.inner.write().remove_entry(key).map(|(val, _)| val)
    }

    /// Clears all entries and resets internal ring pointers.
    pub fn clear(&self) {
        let _ = self.inner.write().clear_all();
    }

    /// Number of active entries.
    pub fn len(&self) -> usize {
        self.inner.read().entries.len()
    }

    /// Reports whether the cache holds zero entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Active cached byte footprint.
    pub fn current_bytes(&self) -> usize {
        self.inner.read().current_bytes
    }

    /// Configured byte ceiling.
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Snapshot of entry count, byte usage, hit/miss, and eviction counters.
    pub fn stats(&self) -> SieveCacheStats {
        let guard = self.inner.read();
        SieveCacheStats {
            entries: guard.entries.len(),
            current_bytes: guard.current_bytes,
            max_bytes: self.max_bytes,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            evictions: self.evictions.load(Ordering::Relaxed),
        }
    }
}
