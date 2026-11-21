//! Module: fg-pools — Zero-Allocation Object Recycle Pool
//! File Path: crates/fg-pools/src/object_pool.rs
//! Architecture Role: Implements high-throughput object recycling for tree entries and buffers,
//!   eliminating loop-internal heap allocations via pre-warmed capacity slots.
//! Dependencies & Triggers: Consumed by tree builders, diff engines, and index parsing pipelines.
//! Responsibilities: Pool pre-warmed capacity slots, reset state on reclaim, and guard life cycles via RAII.
//! Exit Semantics & Design Rationale: Returns cleanly reset instances without reallocating underlying buffers.
//!
//! Domain Governance Rules: FGT-PRF-001 (zero heap loop allocation), FGT-COR-001, FGT-POL-001.

use parking_lot::Mutex;
use std::ops::{Deref, DerefMut};

/// Trait for items that can be reset to clean state for reuse.
pub trait Resettable {
    fn reset_state(&mut self);
}

/// RAII guard providing automatic recycling of pooled objects on drop.
pub struct RecycledGuard<'a, T: Resettable> {
    pool: &'a RecyclePool<T>,
    item: Option<T>,
}

impl<'a, T: Resettable> RecycledGuard<'a, T> {
    /// Detaches the item from the pool, preventing automatic return on drop.
    pub fn take(mut self) -> T {
        match self.item.take() {
            Some(extracted_element) => extracted_element,
            None => (self.pool.factory)(),
        }
    }
}

impl<'a, T: Resettable> Deref for RecycledGuard<'a, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        match self.item.as_ref() {
            Some(inner) => inner,
            // `item` is always `Some` while the guard is alive outside `take`/`drop`.
            None => std::process::abort(),
        }
    }
}

impl<'a, T: Resettable> DerefMut for RecycledGuard<'a, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self.item.as_mut() {
            Some(inner) => inner,
            // `item` is always `Some` while the guard is alive outside `take`/`drop`.
            None => std::process::abort(),
        }
    }
}

impl<'a, T: Resettable> Drop for RecycledGuard<'a, T> {
    fn drop(&mut self) {
        if let Some(extracted) = self.item.take() {
            self.pool.release(extracted);
        }
    }
}

/// Thread-safe generic object recycling pool.
pub struct RecyclePool<T: Resettable> {
    storage: Mutex<Vec<T>>,
    factory: Box<dyn Fn() -> T + Send + Sync>,
    capacity: usize,
}

impl<T: Resettable> RecyclePool<T> {
    /// Constructs a pool with designated maximum cached item capacity and element factory.
    pub fn new(capacity: usize, factory: impl Fn() -> T + Send + Sync + 'static) -> Self {
        Self {
            storage: Mutex::new(Vec::with_capacity(capacity)),
            factory: Box::new(factory),
            capacity,
        }
    }

    /// Acquires an item from the pool or constructs a new one if pool is empty.
    pub fn acquire(&self) -> T {
        let mut guard = self.storage.lock();
        guard.pop().unwrap_or_else(|| (self.factory)())
    }

    /// Acquires an item from the pool wrapped in an RAII recycling guard.
    pub fn acquire_guard(&self) -> RecycledGuard<'_, T> {
        RecycledGuard {
            pool: self,
            item: Some(self.acquire()),
        }
    }

    /// Releases an item back to the pool, resetting its internal state.
    pub fn release(&self, mut recycled_element: T) {
        recycled_element.reset_state();
        let mut guard = self.storage.lock();
        if guard.len() < self.capacity {
            guard.push(recycled_element);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScratchVec(Vec<u8>);

    impl Resettable for ScratchVec {
        fn reset_state(&mut self) {
            self.0.clear();
        }
    }

    #[test]
    fn guard_recycles_on_drop_and_detaches_on_take() {
        let pool = RecyclePool::new(4, || ScratchVec(Vec::with_capacity(16)));
        {
            let mut guard = pool.acquire_guard();
            guard.0.extend_from_slice(b"hello");
            assert_eq!(&guard.0, b"hello");
        }
        let reused = pool.acquire();
        assert!(reused.0.is_empty());
        assert!(reused.0.capacity() >= 16);

        let guard = pool.acquire_guard();
        let taken = guard.take();
        assert!(taken.0.is_empty());
        assert_eq!(pool.storage.lock().len(), 0);
    }
}
