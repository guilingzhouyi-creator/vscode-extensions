//! Module: fg-pools::sieve_ring_inner — Internal Slot Arena & SIEVE Hand Mechanics
//! File Path: crates/fg-pools/src/sieve_ring_inner.rs
//! Architecture Role: Holds the intrusive doubly-linked arena and fast FNV/Fx hasher for
//!   [`super::SieveRingCache`], isolated so eviction loops perform zero heap allocations.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::atomic::AtomicBool;

/// Fast non-cryptographic hasher matching `ByteLruCache` without SipHash overhead.
#[derive(Default)]
pub struct SieveHasher {
    state: u64,
}

impl Hasher for SieveHasher {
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
            hash = (hash.rotate_left(5) ^ u64::from_le_bytes(*chunk)).wrapping_mul(PRIME);
        }
        for &byte in remainder {
            hash = (hash.rotate_left(5) ^ u64::from(byte)).wrapping_mul(PRIME);
        }
        self.state = hash;
    }
}

pub(super) struct SieveSlot<K, V> {
    pub(super) key: K,
    pub(super) value: V,
    pub(super) size_bytes: usize,
    pub(super) visited: AtomicBool,
    pub(super) prev: Option<usize>,
    pub(super) next: Option<usize>,
}

pub(super) struct SieveInner<K, V> {
    pub(super) current_bytes: usize,
    pub(super) entries: HashMap<K, usize, BuildHasherDefault<SieveHasher>>,
    pub(super) slots: Vec<Option<SieveSlot<K, V>>>,
    pub(super) free_slots: Vec<usize>,
    pub(super) head: Option<usize>,
    pub(super) tail: Option<usize>,
    pub(super) hand: Option<usize>,
}

impl<K: Hash + Eq + Clone, V> SieveInner<K, V> {
    pub(super) fn new() -> Self {
        Self {
            current_bytes: 0,
            entries: HashMap::with_hasher(BuildHasherDefault::default()),
            slots: Vec::new(),
            free_slots: Vec::new(),
            head: None,
            tail: None,
            hand: None,
        }
    }

    pub(super) fn alloc_slot(&mut self, slot: SieveSlot<K, V>) -> usize {
        if let Some(idx) = self.free_slots.pop() {
            self.slots[idx] = Some(slot);
            idx
        } else {
            let idx = self.slots.len();
            self.slots.push(Some(slot));
            idx
        }
    }

    pub(super) fn push_front(&mut self, idx: usize) {
        let old_head = self.head;
        if let Some(Some(slot)) = self.slots.get_mut(idx) {
            slot.prev = None;
            slot.next = old_head;
        }
        if let Some(prev_head) = old_head {
            if let Some(Some(head_slot)) = self.slots.get_mut(prev_head) {
                head_slot.prev = Some(idx);
            }
        } else {
            self.tail = Some(idx);
        }
        self.head = Some(idx);
    }

    pub(super) fn detach_and_free(&mut self, idx: usize) -> Option<(K, V, usize)> {
        if self.hand == Some(idx) {
            self.hand = self
                .slots
                .get(idx)
                .and_then(|s| s.as_ref())
                .and_then(|s| s.prev);
        }
        let slot = self.slots.get_mut(idx)?.take()?;
        if let Some(prev_idx) = slot.prev {
            if let Some(Some(prev_slot)) = self.slots.get_mut(prev_idx) {
                prev_slot.next = slot.next;
            }
        } else {
            self.head = slot.next;
        }
        if let Some(next_idx) = slot.next {
            if let Some(Some(next_slot)) = self.slots.get_mut(next_idx) {
                next_slot.prev = slot.prev;
            }
        } else {
            self.tail = slot.prev;
        }
        self.free_slots.push(idx);
        Some((slot.key, slot.value, slot.size_bytes))
    }

    pub(super) fn try_update_existing(
        &mut self,
        idx: usize,
        value: V,
        size_bytes: usize,
        max_bytes: usize,
    ) -> Result<bool, V> {
        let base_bytes = self.current_bytes;
        let Some(Some(slot)) = self.slots.get_mut(idx) else {
            return Ok(false);
        };
        let needed = base_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(size_bytes);
        if needed > max_bytes {
            return Err(value);
        }
        slot.value = value;
        slot.size_bytes = size_bytes;
        *slot.visited.get_mut() = true;
        self.current_bytes = needed;
        Ok(true)
    }

    pub(super) fn evict_one_sieve(&mut self) -> bool {
        let Some(mut cursor) = self.hand.or(self.tail) else {
            return false;
        };
        let steps_limit = self.entries.len().saturating_mul(2).max(1);
        for _ in 0..steps_limit {
            let Some(Some(slot)) = self.slots.get_mut(cursor) else {
                cursor = self.tail.unwrap_or(0);
                continue;
            };
            if *slot.visited.get_mut() {
                *slot.visited.get_mut() = false;
                cursor = slot.prev.or(self.tail).unwrap_or(cursor);
            } else {
                let next_hand = slot.prev;
                if let Some((evicted_key, _, freed)) = self.detach_and_free(cursor) {
                    self.entries.remove(&evicted_key);
                    self.current_bytes = self.current_bytes.saturating_sub(freed);
                    self.hand = next_hand;
                    return true;
                }
                return false;
            }
        }
        false
    }
}
