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

use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::RwLock;

pub use sieve_ring_inner::SieveHasher;
use sieve_ring_inner::{SieveInner, SieveSlot};

/// Runtime telemetry counters for [`SieveRingCache`].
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
        if self.max_bytes == 0 || size_bytes > self.max_bytes {
            return false;
        }
        let mut guard = self.inner.write();
        let mut incoming = value;
        if let Some(&idx) = guard.entries.get(&key) {
            match guard.try_update_existing(idx, incoming, size_bytes, self.max_bytes) {
                Ok(true) => return true,
                Ok(false) => {
                    guard.entries.remove(&key);
                    return false;
                }
                Err(returned_val) => {
                    incoming = returned_val;
                    if let Some((_, _, freed)) = guard.detach_and_free(idx) {
                        guard.entries.remove(&key);
                        guard.current_bytes = guard.current_bytes.saturating_sub(freed);
                    }
                }
            }
        }

        let mut evicted_here = 0u64;
        while guard.current_bytes.saturating_add(size_bytes) > self.max_bytes {
            if !guard.evict_one_sieve() {
                break;
            }
            evicted_here = evicted_here.saturating_add(1);
        }
        if evicted_here > 0 {
            self.evictions.fetch_add(evicted_here, Ordering::Relaxed);
        }
        let idx = guard.alloc_slot(SieveSlot {
            key: key.clone(),
            value: incoming,
            size_bytes,
            visited: AtomicBool::new(false),
            prev: None,
            next: None,
        });
        guard.push_front(idx);
        guard.entries.insert(key, idx);
        guard.current_bytes = guard.current_bytes.saturating_add(size_bytes);
        true
    }

    /// Removes `key` from the cache, returning its stored value if present.
    pub fn remove(&self, key: &K) -> Option<V> {
        let mut guard = self.inner.write();
        let idx = guard.entries.remove(key)?;
        let (_, val, freed) = guard.detach_and_free(idx)?;
        guard.current_bytes = guard.current_bytes.saturating_sub(freed);
        Some(val)
    }

    /// Clears all entries and resets internal ring pointers.
    pub fn clear(&self) {
        let mut guard = self.inner.write();
        guard.current_bytes = 0;
        guard.entries.clear();
        guard.slots.clear();
        guard.free_slots.clear();
        guard.head = None;
        guard.tail = None;
        guard.hand = None;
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
