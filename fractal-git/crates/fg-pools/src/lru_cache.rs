//! Module: fg-pools — Bounded Byte-Size LRU Cache
//! File Path: crates/fg-pools/src/lru_cache.rs
//! Architecture Role: Dynamic byte-budgeted LRU cache mirroring
//!   gitoxide's `pack-cache-lru-dynamic`.
//!   Guarantees that decompressed tree objects, commit descriptors, and CAS blocks
//!   never exceed physical memory ceilings.
//! Dependencies & Triggers: Consumed by storage backends, ODB loose decoders,
//!   and DAG walking caches.
//! Responsibilities: Tracks exact byte footprint and evicts least-recently-used items
//!   when exceeding memory budgets.
//! Exit Semantics & Design Rationale:
//!   - Unlike item-count LRUs, byte-size caps accurately prevent OOM when caching
//!     heterogeneous objects (2KB tree vs 50MB blob).
//!   - Thread-safe interior mutability powered by parking_lot Mutex.
//!
//! Domain Governance Rules: FGT-PRF-001 (bounded memory caching), FGT-COR-001, FGT-POL-001.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};

const DEFAULT_SHARD_COUNT: usize = 16;
const MIN_SHARDED_BUDGET_BYTES: usize = 16 * 1024;

#[derive(Default)]
struct FastHasher {
    state: u64,
}

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        const PRIME: u64 = 0x517c_c1b7_2722_0a95;
        let mut hash = self.state ^ PRIME;
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for chunk in chunks {
            let word = u64::from_le_bytes(*chunk);
            hash = (hash.rotate_left(5) ^ word).wrapping_mul(PRIME);
        }
        for &byte in remainder {
            hash = (hash.rotate_left(5) ^ u64::from(byte)).wrapping_mul(PRIME);
        }
        self.state = hash;
    }
}

#[inline]
fn hash_key<K: Hash>(key: &K) -> u64 {
    let mut hasher = FastHasher::default();
    key.hash(&mut hasher);
    hasher.finish()
}

struct LruNode<K, V> {
    key: K,
    value: V,
    size_bytes: usize,
    prev_index: Option<usize>,
    next_index: Option<usize>,
}

struct LruInner<K, V> {
    current_bytes: usize,
    entries: HashMap<K, usize, BuildHasherDefault<FastHasher>>,
    nodes: Vec<Option<LruNode<K, V>>>,
    free_slots: Vec<usize>,
    head_index: Option<usize>,
    tail_index: Option<usize>,
}

impl<K: Hash + Eq + Clone, V> LruInner<K, V> {
    fn new() -> Self {
        Self {
            current_bytes: 0,
            entries: HashMap::with_hasher(BuildHasherDefault::default()),
            nodes: Vec::new(),
            free_slots: Vec::new(),
            head_index: None,
            tail_index: None,
        }
    }

    fn detach_node(&mut self, slot_index: usize) {
        let (prev_opt, next_opt) = match self.nodes.get(slot_index).and_then(|slot| slot.as_ref()) {
            Some(node) => (node.prev_index, node.next_index),
            None => return,
        };

        if let Some(prev_idx) = prev_opt {
            if let Some(Some(ref mut prev_node)) = self.nodes.get_mut(prev_idx) {
                prev_node.next_index = next_opt;
            }
        } else {
            self.head_index = next_opt;
        }

        if let Some(next_idx) = next_opt {
            if let Some(Some(ref mut next_node)) = self.nodes.get_mut(next_idx) {
                next_node.prev_index = prev_opt;
            }
        } else {
            self.tail_index = prev_opt;
        }

        if let Some(Some(ref mut current_node)) = self.nodes.get_mut(slot_index) {
            current_node.prev_index = None;
            current_node.next_index = None;
        }
    }

    fn attach_to_tail(&mut self, slot_index: usize) {
        if let Some(old_tail) = self.tail_index {
            if let Some(Some(ref mut tail_node)) = self.nodes.get_mut(old_tail) {
                tail_node.next_index = Some(slot_index);
            }
            if let Some(Some(ref mut current_node)) = self.nodes.get_mut(slot_index) {
                current_node.prev_index = Some(old_tail);
                current_node.next_index = None;
            }
            self.tail_index = Some(slot_index);
        } else {
            self.head_index = Some(slot_index);
            self.tail_index = Some(slot_index);
            if let Some(Some(ref mut current_node)) = self.nodes.get_mut(slot_index) {
                current_node.prev_index = None;
                current_node.next_index = None;
            }
        }
    }

    fn promote_to_mru(&mut self, slot_index: usize) {
        if self.tail_index == Some(slot_index) {
            return;
        }
        self.detach_node(slot_index);
        self.attach_to_tail(slot_index);
    }

    fn pop_lru_node(&mut self) -> Option<(K, usize)> {
        let oldest_idx = self.head_index?;
        self.detach_node(oldest_idx);
        let node = self.nodes.get_mut(oldest_idx)?.take()?;
        self.free_slots.push(oldest_idx);
        Some((node.key, node.size_bytes))
    }

    fn allocate_slot(&mut self) -> usize {
        if let Some(recycled) = self.free_slots.pop() {
            recycled
        } else {
            let new_slot = self.nodes.len();
            self.nodes.push(None);
            new_slot
        }
    }

    fn contains(&mut self, key: &K) -> bool {
        if let Some(&slot_index) = self.entries.get(key) {
            self.promote_to_mru(slot_index);
            true
        } else {
            false
        }
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        if let Some(&slot_index) = self.entries.get(key) {
            self.promote_to_mru(slot_index);
            self.nodes.get(slot_index)?.as_ref().map(|node| &node.value)
        } else {
            None
        }
    }

    fn remove_key(&mut self, key: &K) -> usize {
        let Some(slot_index) = self.entries.remove(key) else {
            return 0;
        };
        let removed_bytes = self
            .nodes
            .get(slot_index)
            .and_then(|slot| slot.as_ref())
            .map_or(0, |node| node.size_bytes);
        self.current_bytes = self.current_bytes.saturating_sub(removed_bytes);
        self.detach_node(slot_index);
        self.nodes[slot_index] = None;
        self.free_slots.push(slot_index);
        removed_bytes
    }

    fn evict_one(&mut self) -> usize {
        if let Some((lru_key, evicted_size)) = self.pop_lru_node() {
            self.entries.remove(&lru_key);
            self.current_bytes = self.current_bytes.saturating_sub(evicted_size);
            evicted_size
        } else {
            0
        }
    }

    fn insert(
        &mut self,
        key: K,
        value: V,
        size_bytes: usize,
        shard_budget: usize,
    ) -> (usize, usize) {
        let mut evicted_total = 0usize;
        if let Some(&slot_index) = self.entries.get(&key) {
            let old_size = if let Some(Some(ref mut node)) = self.nodes.get_mut(slot_index) {
                let previous = node.size_bytes;
                node.value = value;
                node.size_bytes = size_bytes;
                previous
            } else {
                0
            };
            self.current_bytes = self.current_bytes.saturating_sub(old_size);
            evicted_total = evicted_total.saturating_add(old_size);
            self.promote_to_mru(slot_index);
        } else {
            while self
                .current_bytes
                .checked_add(size_bytes)
                .is_none_or(|next| next > shard_budget)
                && self.head_index.is_some()
            {
                evicted_total = evicted_total.saturating_add(self.evict_one());
            }

            let slot = self.allocate_slot();
            self.nodes[slot] = Some(LruNode {
                key: key.clone(),
                value,
                size_bytes,
                prev_index: None,
                next_index: None,
            });
            self.attach_to_tail(slot);
            self.entries.insert(key, slot);
        }

        self.current_bytes = self.current_bytes.saturating_add(size_bytes);

        while self.current_bytes > shard_budget && self.head_index.is_some() {
            evicted_total = evicted_total.saturating_add(self.evict_one());
        }
        (size_bytes, evicted_total)
    }

    fn clear(&mut self) -> usize {
        let cleared = self.current_bytes;
        self.entries.clear();
        self.nodes.clear();
        self.free_slots.clear();
        self.head_index = None;
        self.tail_index = None;
        self.current_bytes = 0;
        cleared
    }
}

/// Thread-safe byte-bounded LRU cache for high-throughput object databases.
pub struct ByteLruCache<K, V> {
    shards: Vec<Mutex<LruInner<K, V>>>,
    shard_mask: usize,
    max_bytes: usize,
    total_bytes: AtomicUsize,
}

impl<K: Hash + Eq + Clone, V> ByteLruCache<K, V> {
    /// Constructs a cache with maximum byte budget (e.g. 128 MB = 128 * 1024 * 1024).
    pub fn new(max_bytes: usize) -> Self {
        let shard_count = if max_bytes >= MIN_SHARDED_BUDGET_BYTES {
            DEFAULT_SHARD_COUNT
        } else {
            1
        };
        let shards = (0..shard_count)
            .map(|_| Mutex::new(LruInner::new()))
            .collect();
        Self {
            shards,
            shard_mask: shard_count - 1,
            max_bytes,
            total_bytes: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn shard_index(&self, key: &K) -> usize {
        if self.shard_mask == 0 {
            0
        } else {
            (hash_key(key) as usize) & self.shard_mask
        }
    }

    fn adjust_total_bytes(&self, prev_bytes: usize, new_bytes: usize) {
        if new_bytes > prev_bytes {
            self.add_total_bytes(new_bytes - prev_bytes);
        } else if prev_bytes > new_bytes {
            self.sub_total_bytes(prev_bytes - new_bytes);
        }
    }

    fn add_total_bytes(&self, delta: usize) {
        if delta > 0 {
            let _ = self
                .total_bytes
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    Some(current.saturating_add(delta))
                });
        }
    }

    fn sub_total_bytes(&self, delta: usize) {
        if delta > 0 {
            let _ = self
                .total_bytes
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    Some(current.saturating_sub(delta))
                });
        }
    }

    fn enforce_global_budget(&self, origin_shard: usize) {
        let shard_count = self.shards.len();
        if shard_count <= 1 || self.total_bytes.load(Ordering::Acquire) <= self.max_bytes {
            return;
        }
        let max_evictions = shard_count * 4;
        let mut steps = 0usize;
        while self.total_bytes.load(Ordering::Acquire) > self.max_bytes && steps < max_evictions {
            let mut evicted_any = false;
            for offset in 1..=shard_count {
                if self.total_bytes.load(Ordering::Acquire) <= self.max_bytes {
                    return;
                }
                let idx = (origin_shard + offset) & self.shard_mask;
                let mut shard = self.shards[idx].lock();
                let evicted = shard.evict_one();
                if evicted > 0 {
                    self.sub_total_bytes(evicted);
                    evicted_any = true;
                }
            }
            if !evicted_any {
                break;
            }
            steps += 1;
        }
    }

    /// Checks whether `key` is resident in the cache and promotes it to most-recently-used
    /// without cloning the cached value (`FGT-PRF-001`).
    pub fn contains(&self, key: &K) -> bool {
        let idx = self.shard_index(key);
        self.shards[idx].lock().contains(key)
    }

    /// Inserts an entry along with its physical byte footprint. Returns true if accepted, false if oversized.
    pub fn insert(&self, key: K, value: V, size_bytes: usize) -> bool {
        let idx = self.shard_index(&key);
        if size_bytes > self.max_bytes {
            let mut shard = self.shards[idx].lock();
            let removed = shard.remove_key(&key);
            if removed > 0 {
                self.sub_total_bytes(removed);
            }
            return false;
        }

        let shard_budget = (self.max_bytes / self.shards.len()).max(size_bytes);
        {
            let mut shard = self.shards[idx].lock();
            let prev_bytes = shard.current_bytes;
            let _ = shard.insert(key, value, size_bytes, shard_budget);
            let new_bytes = shard.current_bytes;
            self.adjust_total_bytes(prev_bytes, new_bytes);
        }
        self.enforce_global_budget(idx);
        true
    }

    /// Current allocated memory footprint in bytes.
    pub fn current_bytes(&self) -> usize {
        self.total_bytes.load(Ordering::Acquire)
    }

    /// Maximum memory capacity in bytes.
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Number of cached items currently residing in memory.
    pub fn len(&self) -> usize {
        self.shards
            .iter()
            .map(|shard| shard.lock().entries.len())
            .sum()
    }

    /// Returns true if the cache contains zero elements.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Clears all cached items and resets byte footprint to zero.
    pub fn clear(&self) {
        for shard in &self.shards {
            let mut guard = shard.lock();
            let cleared = guard.clear();
            if cleared > 0 {
                self.sub_total_bytes(cleared);
            }
        }
    }
}

impl<K: Hash + Eq + Clone, V: Clone> ByteLruCache<K, V> {
    /// Retrieves a cloned entry (cheap `O(1)` refcount bump when `V = Arc<[u8]>`) if present,
    /// marking it as most-recently-used.
    pub fn get(&self, key: &K) -> Option<V> {
        let idx = self.shard_index(key);
        self.shards[idx].lock().get(key).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_byte_lru_oversized_key_interception() {
        let cache = ByteLruCache::<String, Vec<u8>>::new(100);
        assert!(cache.insert("small".to_string(), vec![1; 40], 40));
        assert_eq!(cache.current_bytes(), 40);
        assert_eq!(cache.len(), 1);

        // Oversized entry (> 100 bytes) must be rejected without evicting "small"
        assert!(!cache.insert("huge".to_string(), vec![2; 120], 120));
        assert_eq!(cache.current_bytes(), 40);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains(&"small".to_string()));
    }

    #[test]
    fn test_byte_lru_concurrent_insert_clear_and_budget_no_wrap() {
        use std::sync::Arc;

        let max_bytes = 32 * 1024;
        let cache = Arc::new(ByteLruCache::<u64, Vec<u8>>::new(max_bytes));
        std::thread::scope(|scope| {
            for tid in 0u64..6 {
                let cache = Arc::clone(&cache);
                scope.spawn(move || {
                    for step in 0u64..800 {
                        let key = (tid * 37 + step) % 96;
                        let size = (((step % 8) + 1) * 512) as usize;
                        if step % 23 == 0 {
                            let _ = cache.insert(key, Vec::new(), max_bytes + 1);
                        } else {
                            assert!(cache.insert(key, vec![tid as u8; 8], size));
                        }
                        if step % 19 == 0 {
                            let _ = cache.get(&key);
                        }
                        let observed = cache.current_bytes();
                        assert!(
                            observed < usize::MAX / 2,
                            "total_bytes wrapped or drifted: {observed}"
                        );
                    }
                });
            }
            for _ in 0..2 {
                let cache = Arc::clone(&cache);
                scope.spawn(move || {
                    for _ in 0..300 {
                        cache.clear();
                        let observed = cache.current_bytes();
                        assert!(
                            observed < usize::MAX / 2,
                            "total_bytes wrapped during clear: {observed}"
                        );
                        std::thread::yield_now();
                    }
                });
            }
        });

        let exact_shard_sum: usize = cache.shards.iter().map(|s| s.lock().current_bytes).sum();
        assert_eq!(cache.current_bytes(), exact_shard_sum);
    }
}
