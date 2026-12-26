use super::{
    map_morsel_parallel, run_morsel_parallel, try_run_morsel_parallel, DEFAULT_MAX_WORKERS,
    DEFAULT_MORSEL_SIZE,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn empty_slice_returns_empty_without_running_op() {
    let calls = AtomicUsize::new(0);
    let empty: [u32; 0] = [];
    let direct: Vec<u32> =
        run_morsel_parallel(&empty, DEFAULT_MORSEL_SIZE, DEFAULT_MAX_WORKERS, |_, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            Vec::new()
        });
    assert!(direct.is_empty());

    let mapped: Vec<u32> = map_morsel_parallel(&empty, 1, 8, |value| {
        calls.fetch_add(1, Ordering::Relaxed);
        *value
    })
    .expect("empty map succeeds");
    assert!(mapped.is_empty());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn single_item_executes_on_caller_thread() {
    let caller_thread = std::thread::current().id();
    let input = [42u64];
    let output = run_morsel_parallel(
        &input,
        DEFAULT_MORSEL_SIZE,
        DEFAULT_MAX_WORKERS,
        |start, slice| {
            assert_eq!(start, 0);
            assert_eq!(std::thread::current().id(), caller_thread);
            slice.iter().map(|val| val * 2).collect()
        },
    );
    assert_eq!(output, vec![84]);
}

#[test]
fn morsel_size_one_preserves_exact_order_and_indices() {
    let input: Vec<usize> = (0..128).collect();
    let output = run_morsel_parallel(&input, 1, 4, |start, slice| {
        assert_eq!(slice.len(), 1);
        assert_eq!(slice[0], start);
        vec![(start, slice[0].wrapping_mul(3))]
    });
    let expected: Vec<(usize, usize)> = (0usize..128)
        .map(|idx| (idx, idx.wrapping_mul(3)))
        .collect();
    assert_eq!(output, expected);
}

#[test]
fn large_batch_morsel_64_preserves_deterministic_order() {
    let input: Vec<usize> = (0..2_000).collect();
    let output = map_morsel_parallel(&input, DEFAULT_MORSEL_SIZE, DEFAULT_MAX_WORKERS, |val| {
        val.wrapping_mul(17).wrapping_add(5)
    })
    .expect("parallel map succeeds");
    let expected: Vec<usize> = input
        .iter()
        .map(|val| val.wrapping_mul(17).wrapping_add(5))
        .collect();
    assert_eq!(output, expected);
}

#[test]
fn zero_morsel_and_zero_workers_clamp_safely() {
    let input: Vec<u32> = (10..50).collect();
    let output = run_morsel_parallel(&input, 0, 0, |start, slice| {
        slice
            .iter()
            .enumerate()
            .map(|(offset, val)| (start + offset, *val))
            .collect()
    });
    let expected: Vec<(usize, u32)> = input.iter().copied().enumerate().collect();
    assert_eq!(output, expected);
}

#[test]
fn panic_in_worker_returns_err_for_try_and_map() {
    let input: Vec<usize> = (0..512).collect();
    let try_err = try_run_morsel_parallel(&input, 16, 4, |start, _| {
        if start >= 128 {
            panic!("intentional worker failure");
        }
        vec![start]
    });
    assert!(try_err.is_err());

    let map_err = map_morsel_parallel(&input, 16, 4, |val| {
        assert!(*val != 255, "intentional map failure");
        *val
    });
    assert!(map_err.is_err());
}

#[test]
fn panic_in_single_worker_fallback_returns_err() {
    let input = [1u32, 2, 3];
    let try_err: Result<Vec<u32>, &'static str> = try_run_morsel_parallel(&input, 64, 1, |_, _| {
        panic!("single-thread fallback panic");
    });
    assert!(try_err.is_err());
}

#[test]
fn run_morsel_parallel_propagates_worker_panic() {
    let input: Vec<usize> = (0..256).collect();
    let result = std::panic::catch_unwind(|| {
        run_morsel_parallel(&input, 8, 4, |start, _| {
            assert!(start != 64, "propagated panic");
            vec![start]
        })
    });
    assert!(result.is_err());
}

#[test]
fn sparse_filter_and_zero_sized_slice_chunk_exactly_without_overalloc() {
    let input: Vec<usize> = (0..10_000).collect();
    let seq_sparse = run_morsel_parallel(&input, 64, 1, |start, slice| {
        slice
            .iter()
            .enumerate()
            .filter_map(|(offset, &val)| (val % 1_000 == 0).then_some((start + offset, val)))
            .collect()
    });
    let expected_sparse: Vec<(usize, usize)> = (0..10_000)
        .filter(|&val| val % 1_000 == 0)
        .map(|val| (val, val))
        .collect();
    assert_eq!(seq_sparse, expected_sparse);
    assert!(
        seq_sparse.capacity() < input.len() / 10,
        "sequential sparse filter over-allocated capacity={}",
        seq_sparse.capacity()
    );

    let par_sparse = run_morsel_parallel(&input[..130], 17, 4, |start, slice| {
        slice
            .iter()
            .enumerate()
            .filter_map(|(offset, &val)| (val % 25 == 0).then_some((start + offset, val)))
            .collect()
    });
    let expected_par: Vec<(usize, usize)> = (0..130)
        .filter(|&val| val % 25 == 0)
        .map(|val| (val, val))
        .collect();
    assert_eq!(par_sparse, expected_par);

    let zst_items = [(); 130];
    let zst_chunks =
        run_morsel_parallel(&zst_items, 32, 4, |start, slice| vec![(start, slice.len())]);
    assert_eq!(
        zst_chunks,
        vec![(0, 32), (32, 32), (64, 32), (96, 32), (128, 2)]
    );

    let empty_zst: [(); 0] = [];
    let empty_out: Vec<usize> = run_morsel_parallel(&empty_zst, 32, 4, |start, _| vec![start]);
    assert!(empty_out.is_empty());

    let huge_morsel = run_morsel_parallel(&input[..25], usize::MAX, 4, |start, slice| {
        vec![(start, slice.len())]
    });
    assert_eq!(huge_morsel, vec![(0, 25)]);
}
