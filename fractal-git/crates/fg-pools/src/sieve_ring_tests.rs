use std::sync::Arc;
use std::thread;

use super::{ShardedSieveCache, SieveRingCache};

#[test]
fn basic_insert_get_update_remove_and_oversize_work() {
    let cache = SieveRingCache::new(100);
    assert!(cache.is_empty());
    assert!(!cache.insert("too_big", vec![0u8; 101], 101));
    assert!(cache.insert("k1", vec![1u8; 40], 40));
    assert!(cache.insert("k2", vec![2u8; 40], 40));
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.current_bytes(), 80);

    assert_eq!(cache.get_cloned(&"k1"), Some(vec![1u8; 40]));
    assert!(cache.contains(&"k2"));
    assert!(cache.insert("k2", vec![9u8; 50], 50));
    assert_eq!(cache.current_bytes(), 90);
    assert_eq!(cache.get_cloned(&"k2"), Some(vec![9u8; 50]));

    assert_eq!(cache.remove(&"k1"), Some(vec![1u8; 40]));
    assert_eq!(cache.current_bytes(), 50);
    assert_eq!(cache.len(), 1);

    let zero_cache = SieveRingCache::<u32, u32>::new(0);
    assert!(!zero_cache.insert(1, 1, 0));
}

#[test]
fn sieve_resists_cold_scan_pollution_and_retains_hot_keys() {
    // 10 slots of 10 bytes = 100 bytes budget
    let cache = SieveRingCache::new(100);
    for id in 0..5u32 {
        assert!(cache.insert(id, id * 10, 10));
    }
    // Touch key 0 and key 2 so they become hot (visited = true)
    assert_eq!(cache.get_cloned(&0), Some(0));
    assert_eq!(cache.get_cloned(&2), Some(20));

    // Stream 3x budget (300 bytes) of cold one-hit entries while refreshing hot keys once mid-scan
    for cold in 100..115u32 {
        assert!(cache.insert(cold, cold, 10));
    }
    assert_eq!(cache.get_cloned(&0), Some(0));
    assert_eq!(cache.get_cloned(&2), Some(20));
    for cold in 115..130u32 {
        assert!(cache.insert(cold, cold, 10));
    }

    assert_eq!(cache.get_cloned(&0), Some(0));
    assert_eq!(cache.get_cloned(&2), Some(20));
    assert!(cache.current_bytes() <= 100);
    let stats = cache.stats();
    assert!(stats.evictions >= 20);
}

#[test]
fn concurrent_readers_and_writers_maintain_byte_budget() {
    let cache = Arc::new(SieveRingCache::new(256));
    let mut handles = Vec::new();
    for worker in 0..4usize {
        let c = Arc::clone(&cache);
        handles.push(thread::spawn(move || {
            for step in 0..200usize {
                let key = ((worker * 13 + step) % 64) as u32;
                if step % 3 == 0 {
                    c.insert(key, vec![worker as u8; 16], 16);
                } else {
                    let _ = c.get_cloned(&key);
                }
                assert!(c.current_bytes() <= c.max_bytes());
            }
        }));
    }
    for h in handles {
        h.join().expect("thread join");
    }
    assert!(cache.current_bytes() <= cache.max_bytes());
    let stats = cache.stats();
    assert!(stats.hits + stats.misses > 0);
}

#[test]
fn sharded_sieve_adaptive_sharding_and_exact_byte_accounting() {
    let small = ShardedSieveCache::<u32, Vec<u8>>::new(4096);
    assert_eq!(small.shard_count(), 1);
    let large = ShardedSieveCache::<u32, Vec<u8>>::new(16 * 1024);
    assert_eq!(large.shard_count(), 16);

    assert!(large.is_empty());
    assert!(!large.insert(999, vec![0u8; 16 * 1024 + 1], 16 * 1024 + 1));
    assert_eq!(large.current_bytes(), 0);

    // Insert, update-in-place (grow + shrink), remove, and clear without underflow or drift.
    for key in 0..32u32 {
        assert!(large.insert(key, vec![key as u8; 256], 256));
    }
    assert_eq!(large.len(), 32);
    assert_eq!(large.current_bytes(), 32 * 256);
    assert_eq!(large.stats().current_bytes, large.current_bytes());

    assert!(large.insert(5, vec![7u8; 512], 512));
    assert_eq!(large.current_bytes(), 32 * 256 + 256);
    assert!(large.insert(5, vec![8u8; 64], 64));
    assert_eq!(large.current_bytes(), 32 * 256 - 192);
    assert_eq!(large.get(&5), Some(vec![8u8; 64]));
    assert!(large.contains(&5));

    // Oversized replacement of existing key must evict the old entry and subtract its bytes.
    assert!(!large.insert(5, vec![0u8; 16 * 1024 + 10], 16 * 1024 + 10));
    assert!(!large.contains(&5));
    assert_eq!(large.current_bytes(), 31 * 256);

    assert_eq!(large.remove(&6), Some(vec![6u8; 256]));
    assert_eq!(large.remove(&6), None);
    assert_eq!(large.current_bytes(), 30 * 256);
    assert_eq!(large.stats().current_bytes, 30 * 256);

    large.clear();
    assert!(large.is_empty());
    assert_eq!(large.current_bytes(), 0);
    assert_eq!(large.stats().current_bytes, 0);

    // Zero-budget cache rejects all inserts and never wraps.
    let zero = ShardedSieveCache::<u32, u32>::new(0);
    assert_eq!(zero.shard_count(), 1);
    assert!(!zero.insert(1, 1, 0));
    assert_eq!(zero.current_bytes(), 0);
}

#[test]
fn sharded_sieve_resists_sequential_scan_pollution_and_retains_hot_keys() {
    // 16 shards * 2 KiB = 32 KiB total budget.
    let cache = ShardedSieveCache::<u32, u32>::new(32 * 1024);
    assert_eq!(cache.shard_count(), 16);

    let hot_keys: Vec<u32> = (0..16u32).collect();
    for &k in &hot_keys {
        assert!(cache.insert(k, k * 100, 256));
    }
    for &k in &hot_keys {
        assert_eq!(cache.get(&k), Some(k * 100));
    }

    // Stream 3x total capacity (96 KiB) of cold one-hit entries while touching hot keys mid-scan.
    for cold in 1_000..1_192u32 {
        assert!(cache.insert(cold, cold, 256));
    }
    for &k in &hot_keys {
        let _ = cache.get(&k);
    }
    for cold in 1_192..1_384u32 {
        assert!(cache.insert(cold, cold, 256));
    }

    let survived = hot_keys
        .iter()
        .filter(|&&k| cache.get_cloned(&k) == Some(k * 100))
        .count();
    assert!(
        survived >= 12,
        "expected majority of hot keys to survive 3x sequential scan, survived={survived}"
    );
    assert!(cache.current_bytes() <= cache.max_bytes());
    let stats = cache.stats();
    assert_eq!(stats.current_bytes, cache.current_bytes());
    assert!(stats.evictions > 100);
}

#[test]
fn sharded_sieve_enforces_budget_under_multithreaded_reads_inserts_and_clears() {
    let cache = Arc::new(ShardedSieveCache::<u32, Arc<[u8]>>::new(16 * 1024));
    assert_eq!(cache.shard_count(), 16);

    let mut handles = Vec::new();
    for worker in 0..8usize {
        let c = Arc::clone(&cache);
        handles.push(thread::spawn(move || {
            let payload: Arc<[u8]> = Arc::from(vec![worker as u8; 512]);
            for step in 0..300usize {
                let key = ((worker * 37 + step) % 128) as u32;
                match step % 15 {
                    0 | 3 | 6 => {
                        let _ = c.insert(key, Arc::clone(&payload), payload.len());
                    }
                    9 => {
                        let _ = c.remove(&key);
                    }
                    14 if worker == 0 && step % 90 == 14 => {
                        c.clear();
                    }
                    _ => {
                        let _ = c.get(&key);
                    }
                }
                assert!(c.current_bytes() <= c.max_bytes() + 8 * 512);
            }
        }));
    }
    for h in handles {
        h.join().expect("worker thread join");
    }

    assert!(cache.current_bytes() <= cache.max_bytes());
    let stats = cache.stats();
    assert_eq!(stats.current_bytes, cache.current_bytes());
    assert_eq!(stats.entries, cache.len());
    assert!(stats.hits + stats.misses > 0);

    cache.clear();
    assert_eq!(cache.current_bytes(), 0);
    assert_eq!(cache.len(), 0);
}

#[test]
fn sharded_sieve_large_entry_exceeding_shard_budget_survives_and_enforces_global_cap() {
    // 16 KiB global budget across 16 shards -> per-shard budget is 1 KiB.
    let cache = ShardedSieveCache::<u32, Vec<u8>>::new(16 * 1024);
    assert_eq!(cache.shard_count(), 16);

    // Pre-fill across shards with 32 x 512 B = 16 KiB of small entries.
    for k in 0..32u32 {
        assert!(cache.insert(k, vec![k as u8; 512], 512));
    }
    assert!(cache.current_bytes() <= cache.max_bytes());

    // Insert a 10 KiB item (larger than 1 KiB per-shard budget, within 16 KiB global budget).
    let big_key = 99_999u32;
    let big_val = vec![0xABu8; 10 * 1024];
    assert!(cache.insert(big_key, big_val.clone(), big_val.len()));
    assert!(cache.contains(&big_key));
    assert_eq!(cache.get(&big_key), Some(big_val));
    assert!(
        cache.current_bytes() <= cache.max_bytes(),
        "global budget exceeded: {} > {}",
        cache.current_bytes(),
        cache.max_bytes()
    );
    assert_eq!(cache.stats().current_bytes, cache.current_bytes());
}

#[test]
fn sieve_ring_oversized_replacement_evicts_stale_key_and_remove_at_hand_keeps_ring_valid() {
    let cache = SieveRingCache::new(100);
    assert!(cache.insert("stale", vec![1u8; 40], 40));
    assert_eq!(cache.current_bytes(), 40);
    // Replacing an existing key with an oversized payload must remove the stale entry.
    assert!(!cache.insert("stale", vec![2u8; 120], 120));
    assert!(!cache.contains(&"stale"));
    assert_eq!(cache.get_cloned(&"stale"), None);
    assert_eq!(cache.current_bytes(), 0);

    // Trigger eviction so internal `hand` is positioned at a live middle slot, then remove it.
    let ring = SieveRingCache::<u32, u32>::new(40);
    for k in 1..=4u32 {
        assert!(ring.insert(k, k * 10, 10));
    }
    // Visit k=1 (tail) and k=2, leaving k=3 unvisited so evicting 1 item moves hand to k=4.
    assert_eq!(ring.get_cloned(&1), Some(10));
    assert_eq!(ring.get_cloned(&2), Some(20));
    assert!(ring.insert(5, 50, 10));
    assert!(!ring.contains(&3));
    assert!(ring.contains(&4));

    // Removing the slot currently pointed to by `hand` (key 4) must keep subsequent evictions sound.
    assert_eq!(ring.remove(&4), Some(40));
    assert_eq!(ring.current_bytes(), 30);
    assert!(ring.insert(6, 60, 10));
    assert!(ring.insert(7, 70, 10));
    assert!(ring.current_bytes() <= ring.max_bytes());
    assert_eq!(ring.stats().current_bytes, ring.current_bytes());
}
