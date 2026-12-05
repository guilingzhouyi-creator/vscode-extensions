//! Integration Test: Hardware-Independent Zero-Allocation Hot-Path Gate (`FGT-PRF-001`)
//! File Path: tests/rust/test_zero_alloc_hot_paths.rs
//! Architecture Role: Installs a process-local `CountingAllocator` wrapping `std::alloc::System`
//!   to enforce exact `0` heap allocations on Taxis's core SIMD, succinct, bit-parallel diff,
//!   Fossil delta, poset/Bloom, and clean-buffer secret scan hot paths — independent of CPU clock,
//!   turbo boost, or OS scheduling jitter.
//! Dependencies & Triggers: Runs automatically in `cargo test --workspace` and `audit-taxis`.
//! Responsibilities: Prove zero transient heap allocations per hot-path call after fixture setup.
//! Exit Semantics & Design Rationale: Uses `const` `thread_local!` `Cell` counters with a `Drop`
//!   reset guard so concurrent `libtest` harness and sibling test threads cannot cross-contaminate
//!   the measured thread's allocation counts.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use fg_algorithms::diff::{bit_parallel_wide_diff_with_state, BitParallelWideState};
use fg_algorithms::pack::fossil_matcher::{encode_fossil_git_delta_with_index, FossilBaseIndex};
use fg_algorithms::EliasFano;
use fg_core::models::{CorrectedCommitDate, PathBloomFilter};
use fg_core::simd::{scan_assignment_delimiters, FatTeddyPrefilter};
use fg_gate::audit_engine::scan_content_secrets;

struct CountingAllocator;

struct ThreadAllocState {
    active: Cell<bool>,
    count: Cell<usize>,
    bytes: Cell<usize>,
}

thread_local! {
    // Known rust-clippy false positive on `x86_64-pc-windows-gnu` where `std::thread_local!`
    // lowers `const { ... }` through `LazyKeyInner`; keeping `const { ... }` preserves native TLS.
    #[allow(clippy::missing_const_for_thread_local)]
    static THREAD_ALLOC: ThreadAllocState = const {
        ThreadAllocState {
            active: Cell::new(false),
            count: Cell::new(0),
            bytes: Cell::new(0),
        }
    };
}

// SAFETY: Preconditions: delegates all memory allocation/deallocation directly to `std::alloc::System`;
// Invariants: `const` thread-local `Cell` counters never allocate or re-enter `GlobalAlloc`;
// Postconditions: preserves exact `GlobalAlloc` layout, alignment, and null-pointer contracts.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = THREAD_ALLOC.try_with(|state| {
            if state.active.get() {
                state.count.set(state.count.get() + 1);
                state.bytes.set(state.bytes.get() + layout.size());
            }
        });
        // SAFETY: Preconditions: `layout` passed directly by Rust allocator API;
        // Invariants: `System.alloc` handles arbitrary valid non-zero layouts;
        // Postconditions: returns aligned memory pointer or null on OOM.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Preconditions: `ptr` and `layout` came from matching `System.alloc`;
        // Invariants: zero side effects beyond freeing memory;
        // Postconditions: block returned cleanly to system allocator.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = THREAD_ALLOC.try_with(|state| {
            if state.active.get() {
                state.count.set(state.count.get() + 1);
                state.bytes.set(state.bytes.get() + new_size);
            }
        });
        // SAFETY: Preconditions: `ptr`/`layout` came from `System`, `new_size > 0`;
        // Invariants: delegates directly to `System.realloc`;
        // Postconditions: returns resized aligned block or null on OOM.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL_ALLOC: CountingAllocator = CountingAllocator;

struct TrackingResetGuard;

impl Drop for TrackingResetGuard {
    fn drop(&mut self) {
        let _ = THREAD_ALLOC.try_with(|state| state.active.set(false));
    }
}

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    THREAD_ALLOC.with(|state| {
        state.count.set(0);
        state.bytes.set(0);
        state.active.set(true);
    });
    let guard = TrackingResetGuard;
    let result = f();
    drop(guard);
    let (count, bytes) = THREAD_ALLOC.with(|state| (state.count.get(), state.bytes.get()));
    (result, count, bytes)
}

#[test]
fn fat_teddy_and_delimiters_perform_zero_heap_allocations() {
    let prefixes: [&[u8]; 10] = [
        b"AK", b"gh", b"sk", b"rk", b"xo", b"ey", b"--", b"AS", b"AI", b"gi",
    ];
    let teddy = FatTeddyPrefilter::build(&prefixes).expect("valid 10-prefix FatTeddy");
    let clean_64k = "pub fn compute(a: u64, b: u64) -> u64 { a.wrapping_add(b) }\n".repeat(1100);
    let bytes = clean_64k.as_bytes();

    // Prime any OnceLock CPU capability probes before counting.
    let _ = teddy.find_candidate(bytes, 0);
    let _ = scan_assignment_delimiters(bytes);

    let (hits, count, alloc_bytes) = measure_allocs(|| {
        let mut h = 0usize;
        for _ in 0..32 {
            if black_box(teddy.find_candidate(black_box(bytes), 0)).is_some() {
                h += 1;
            }
            let (eq, col, q) = scan_assignment_delimiters(black_box(bytes));
            h += usize::from(eq.is_some()) + usize::from(col.is_some()) + usize::from(q);
        }
        h
    });

    assert!(hits > 0);
    assert_eq!(
        count, 0,
        "FatTeddy + delimiter SIMD hot path allocated {count} times ({alloc_bytes} B)"
    );
}

#[test]
fn elias_fano_get_successor_predecessor_perform_zero_heap_allocations() {
    let values: Vec<u64> = (0..32_000u64).map(|i| i * 40 + (i % 7)).collect();
    let ef = EliasFano::from_slice(&values).expect("valid EliasFano");
    let max_val = values[values.len() - 1];

    let (sink, count, alloc_bytes) = measure_allocs(|| {
        let mut acc = 0u64;
        for round in 0..1000usize {
            let idx = (round * 7919) % values.len();
            let target = ((round as u64).wrapping_mul(7919) * 40) % max_val;
            acc = acc.wrapping_add(ef.get(idx).unwrap_or(0));
            if let Some((s_idx, s_val)) = ef.successor(target) {
                acc = acc.wrapping_add(s_idx as u64 ^ s_val);
            }
            if let Some((p_idx, p_val)) = ef.predecessor(target) {
                acc = acc.wrapping_add(p_idx as u64 ^ p_val);
            }
        }
        acc
    });

    assert_ne!(sink, 0);
    assert_eq!(
        count, 0,
        "EliasFano get/successor/predecessor allocated {count} times ({alloc_bytes} B)"
    );
}

#[test]
fn bit_parallel_wide_and_fossil_delta_reuse_perform_zero_heap_allocations() {
    let old_h: Vec<u32> = (0..256u32).map(|i| i.wrapping_mul(0x9E37_79B9)).collect();
    let mut new_h = old_h.clone();
    new_h[64] ^= 0xDEAD_BEEF;
    new_h[192] ^= 0xCAFE_BABE;
    let mut diff_state = BitParallelWideState::new();
    // Prime reusable state once.
    bit_parallel_wide_diff_with_state(&old_h, &new_h, &mut diff_state);

    let base: Vec<u8> = (0..4096).map(|i| b'a' + ((i * 7) % 26) as u8).collect();
    let mut target = base.clone();
    target[500] ^= 0x1F;
    target[2500] ^= 0x2A;
    let base_index = FossilBaseIndex::build(&base);
    let mut scratch_out = Vec::with_capacity(8192);
    let _ = encode_fossil_git_delta_with_index(&base, &target, &base_index, &mut scratch_out);

    let (ok_count, count, alloc_bytes) = measure_allocs(|| {
        let mut ok = 0usize;
        for _ in 0..32 {
            bit_parallel_wide_diff_with_state(
                black_box(&old_h),
                black_box(&new_h),
                &mut diff_state,
            );
            if encode_fossil_git_delta_with_index(
                black_box(&base),
                black_box(&target),
                &base_index,
                &mut scratch_out,
            ) {
                ok += 1;
            }
        }
        ok
    });

    assert_eq!(ok_count, 32);
    assert_eq!(
        count, 0,
        "bit_parallel_wide + Fossil delta reuse allocated {count} times ({alloc_bytes} B)"
    );
}

#[test]
fn bloom_ccd_and_clean_secrets_scan_perform_zero_heap_allocations() {
    let mut bloom = PathBloomFilter::empty();
    bloom.insert("crates/fg-algorithms/src/query/revset_graph.rs");
    let clean_64k = "pub fn compute(a: u64, b: u64) -> u64 { a.wrapping_add(b) }\n".repeat(1100);
    // Prime OnceLock AC matcher & FatTeddy once before counting.
    let _ = scan_content_secrets(&clean_64k);

    let (acc, count, alloc_bytes) = measure_allocs(|| {
        let mut total = 0usize;
        for i in 0..1000u64 {
            total += usize::from(bloom.may_contain("crates/fg-core/src/simd/fat_teddy.rs"));
            total += usize::from(
                CorrectedCommitDate(1000 + i).can_be_ancestor_of(&CorrectedCommitDate(500 + i)),
            );
        }
        total += scan_content_secrets(black_box(&clean_64k)).len();
        total
    });

    assert_eq!(acc, 0);
    assert_eq!(
        count, 0,
        "Bloom/CCD/clean secret scan hot path allocated {count} times ({alloc_bytes} B)"
    );
}

#[test]
fn counting_allocator_detects_real_heap_allocation() {
    let (buf, count, alloc_bytes) = measure_allocs(|| black_box(Vec::<u8>::with_capacity(256)));
    assert_eq!(buf.capacity(), 256);
    assert!(
        count >= 1 && alloc_bytes >= 256,
        "CountingAllocator must observe heap allocations (count={count}, bytes={alloc_bytes})"
    );
}
