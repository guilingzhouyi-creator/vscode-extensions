use std::sync::Arc;
use std::thread;

use super::SieveRingCache;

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
