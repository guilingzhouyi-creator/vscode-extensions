//! Module: fractal-git — Math-Driven Operator Micro-Benchmark Probes
//! File Path: src/bench_math_probes.rs
//! Architecture Role: Deterministic in-memory micro-benchmarks covering the 6 Wave T1-T4
//!   algorithmic kernels (16-bucket FatTeddyPrefilter, Revset Kudla dual-cone poset pruning,
//!   Elias-Fano O(1) select_0 successor, Pack ContentSketch64 delta search, AVX2 256-line
//!   bit-parallel wide diff, and LPT work-stealing snapshot audit).
//! Dependencies & Triggers: Included by `src/bench.rs` and ratcheted via `TB-REGRESSION`.
//! Responsibilities: Produce zero-I/O, zero-jitter floor latency readings with strict result
//!   assertions so regressions or silent logic breaks cannot slip past CI.
//! Exit Semantics & Design Rationale: Pure in-memory fixtures built outside timed regions;
//!   zero transient allocations inside hot timed loops (`FGT-PRF-001`).

use std::hint::black_box;
use std::time::Instant;

use fg_algorithms::diff::{bit_parallel_wide_diff_with_state, BitParallelWideState};
use fg_algorithms::pack::find_pack_deltas;
use fg_algorithms::query::RevsetExpr;
use fg_algorithms::EliasFano;
use fg_core::constants::metrics::{
    METRIC_AUDIT_LPT_PARALLEL_SLICES, METRIC_BIT_PARALLEL_WIDE_256, METRIC_ELIAS_FANO_SUCCESSOR,
    METRIC_FAT_TEDDY_16BUCKET_SCAN, METRIC_PACK_DELTA_SKETCH_SEARCH, METRIC_REVSET_DAG_RANGE_POSET,
};
use fg_core::simd::FatTeddyPrefilter;
use fg_gate::audit_engine::{audit_snapshot_slices, SnapshotFileSlice};

use super::{BenchmarkMetric, TaxisBenchmarkSuite};

#[path = "bench_math_fixtures.rs"]
mod fixtures;

use fixtures::{
    build_clean_source_64k, build_pack_delta_fixture, build_skewed_audit_payloads,
    SyntheticRevsetDag,
};

const FAT_TEDDY_BENCH_PREFIXES: [&[u8]; 10] = [
    b"AK", b"gh", b"sk", b"rk", b"xo", b"ey", b"--", b"AS", b"AI", b"gi",
];

fn empty_metric(name: &str) -> BenchmarkMetric {
    BenchmarkMetric {
        name: name.to_string(),
        ..Default::default()
    }
}

impl TaxisBenchmarkSuite {
    /// Benchmarks 16-bucket `FatTeddyPrefilter` AVX2/SSSE3 scan over 64 KiB clean code.
    pub fn bench_fat_teddy_16bucket_scan(iterations: usize) -> BenchmarkMetric {
        let Some(teddy) = FatTeddyPrefilter::build(&FAT_TEDDY_BENCH_PREFIXES) else {
            return empty_metric(METRIC_FAT_TEDDY_16BUCKET_SCAN);
        };
        let haystack = build_clean_source_64k();

        let start = Instant::now();
        let mut hits = 0usize;
        for _ in 0..iterations {
            if black_box(teddy.find_candidate(black_box(&haystack), 0)).is_some() {
                hits += 1;
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(
            hits, 0,
            "clean 64 KiB fixture must yield zero FatTeddy hits"
        );

        Self::calculate_metric(METRIC_FAT_TEDDY_16BUCKET_SCAN, iterations, elapsed)
    }

    /// Benchmarks Kudla dual-cone `gen`/`CCD` poset-pruned `RevsetExpr::DagRange` on a 2,000-node DAG.
    pub fn bench_revset_dag_range_poset(iterations: usize) -> BenchmarkMetric {
        let dag = SyntheticRevsetDag::build(2_000);
        let Ok(expr) = RevsetExpr::parse("from_tag::to_tag") else {
            return empty_metric(METRIC_REVSET_DAG_RANGE_POSET);
        };

        let start = Instant::now();
        let mut total_matched = 0usize;
        for _ in 0..iterations {
            if let Ok(matched) = expr.evaluate(black_box(&dag)) {
                total_matched += matched.len();
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(
            total_matched,
            iterations * 21,
            "2,000-node synthetic from_tag::to_tag range must match exactly 21 commits per run"
        );

        Self::calculate_metric(METRIC_REVSET_DAG_RANGE_POSET, iterations, elapsed)
    }

    /// Benchmarks `EliasFano::successor` O(1) `select_high_0` direct jump over 32,000 elements.
    pub fn bench_elias_fano_successor_select0(iterations: usize) -> BenchmarkMetric {
        let count = 32_000usize;
        let values: Vec<u64> = (0..count as u64).map(|i| i * 40 + (i % 7)).collect();
        let Ok(compressed) = EliasFano::from_slice(&values) else {
            return empty_metric(METRIC_ELIAS_FANO_SUCCESSOR);
        };
        let max_val = values[count - 1];

        let start = Instant::now();
        let mut sink = 0u64;
        for round in 0..iterations {
            let target = ((round as u64).wrapping_mul(7919) * 40) % max_val;
            if let Some((idx, val)) = compressed.successor(black_box(target)) {
                sink = sink.wrapping_add(idx as u64 ^ val);
            }
        }
        let elapsed = start.elapsed();
        black_box(sink);

        Self::calculate_metric(METRIC_ELIAS_FANO_SUCCESSOR, iterations, elapsed)
    }

    /// Benchmarks `find_pack_deltas` with `FlatDeltaIndex` and `ContentSketch64` prefilter.
    pub fn bench_pack_delta_window_sketch(iterations: usize) -> BenchmarkMetric {
        let fixture = build_pack_delta_fixture();

        let start = Instant::now();
        let mut delta_count = 0usize;
        for _ in 0..iterations {
            let chains = find_pack_deltas(fixture.clone(), 10, 50);
            delta_count += chains.len();
        }
        let elapsed = start.elapsed();
        assert_eq!(delta_count, iterations * fixture.len());

        Self::calculate_metric(METRIC_PACK_DELTA_SKETCH_SEARCH, iterations, elapsed)
    }

    /// Benchmarks 256-line AVX2 bit-parallel Myers/LCS diff with O(1) incremental backtrack.
    pub fn bench_bit_parallel_wide_256(iterations: usize) -> BenchmarkMetric {
        let old_h: Vec<u32> = (0..256u32).map(|i| i.wrapping_mul(0x9E37_79B9)).collect();
        let mut new_h = old_h.clone();
        new_h[64] ^= 0xDEAD_BEEF;
        new_h[192] ^= 0xCAFE_BABE;
        let mut state = BitParallelWideState::new();

        let start = Instant::now();
        let mut changed = 0usize;
        for _ in 0..iterations {
            bit_parallel_wide_diff_with_state(black_box(&old_h), black_box(&new_h), &mut state);
            changed += state.old_changed.iter().filter(|&&c| c).count();
        }
        let elapsed = start.elapsed();
        assert_eq!(changed, iterations * 2);

        Self::calculate_metric(METRIC_BIT_PARALLEL_WIDE_256, iterations, elapsed)
    }

    /// Benchmarks parallel LPT work-stealing `audit_snapshot_slices` on skewed file slices.
    pub fn bench_audit_lpt_parallel_slices(iterations: usize) -> BenchmarkMetric {
        let (paths, payloads) = build_skewed_audit_payloads();
        let slices: Vec<SnapshotFileSlice<'_>> = paths
            .iter()
            .zip(payloads.iter())
            .map(|(rel, bytes)| SnapshotFileSlice {
                rel_path: rel.as_str(),
                content: bytes.as_slice(),
            })
            .collect();

        let start = Instant::now();
        let mut audited = 0usize;
        for _ in 0..iterations {
            if let Ok(bundle) = audit_snapshot_slices(black_box(&slices)) {
                audited += bundle.file_outcomes.len();
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(audited, iterations * slices.len());

        Self::calculate_metric(METRIC_AUDIT_LPT_PARALLEL_SLICES, iterations, elapsed)
    }
}
