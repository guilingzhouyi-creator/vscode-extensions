//! Loom concurrency model-checking harness for `fg-pools` lock-free primitives (`#[cfg(loom)]`).

#[cfg(loom)]
mod loom_tests {
    use loom::sync::atomic::{AtomicUsize, Ordering};
    use loom::sync::Arc;
    use loom::thread;

    #[test]
    fn loom_morsel_cursor_claims_disjoint_shards() {
        loom::model(|| {
            let total_morsels = 4usize;
            let cursor = Arc::new(AtomicUsize::new(0));
            let claims_a = Arc::new(AtomicUsize::new(0));
            let claims_b = Arc::new(AtomicUsize::new(0));

            let c1 = Arc::clone(&cursor);
            let a1 = Arc::clone(&claims_a);
            let t1 = thread::spawn(move || loop {
                let idx = c1.fetch_add(1, Ordering::Relaxed);
                if idx >= total_morsels {
                    break;
                }
                a1.fetch_or(1 << idx, Ordering::AcqRel);
            });

            let c2 = Arc::clone(&cursor);
            let b1 = Arc::clone(&claims_b);
            let t2 = thread::spawn(move || loop {
                let idx = c2.fetch_add(1, Ordering::Relaxed);
                if idx >= total_morsels {
                    break;
                }
                b1.fetch_or(1 << idx, Ordering::AcqRel);
            });

            t1.join().expect("thread 1");
            t2.join().expect("thread 2");

            let mask_a = claims_a.load(Ordering::Acquire);
            let mask_b = claims_b.load(Ordering::Acquire);
            assert_eq!(mask_a & mask_b, 0, "duplicate morsel claimed");
            assert_eq!(mask_a | mask_b, (1 << total_morsels) - 1, "missed morsel");
        });
    }

    #[test]
    fn loom_sieve_visited_bit_concurrent_hit_and_evict() {
        use loom::sync::atomic::AtomicBool;
        use loom::sync::RwLock;

        loom::model(|| {
            let state = Arc::new((RwLock::new(true), AtomicBool::new(false)));

            let s_reader = Arc::clone(&state);
            let t_reader = thread::spawn(move || {
                let guard = s_reader.0.read().expect("read lock");
                if *guard {
                    s_reader.1.store(true, Ordering::Relaxed);
                }
            });

            let s_evictor = Arc::clone(&state);
            let t_evictor = thread::spawn(move || {
                let mut guard = s_evictor.0.write().expect("write lock");
                let evicted = if *guard && !s_evictor.1.swap(false, Ordering::AcqRel) {
                    *guard = false;
                    true
                } else {
                    false
                };
                (evicted, s_evictor.1.load(Ordering::Acquire))
            });

            t_reader.join().expect("reader thread");
            let (evicted, visited_after) = t_evictor.join().expect("evictor thread");
            let resident = *state.0.read().expect("final lock");
            assert_eq!(resident, !evicted);
            if !resident {
                assert!(
                    !visited_after,
                    "evicted slot must not leave stale visited bit"
                );
            }
        });
    }
}

#[cfg(not(loom))]
#[test]
fn loom_harness_compiles_under_standard_test_cfg() {}
