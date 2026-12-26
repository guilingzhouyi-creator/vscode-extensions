//! Module: fractal_git::bench::cache_bench — L1/L2/L3 Cache & VFS Overlay Benchmarks
//! File Path: src/bench/cache_bench.rs
//! Architecture Role: Measures SIEVE scan resistance and L1 CAS hardlink hits vs cold ODB inflation,
//!   and aggregates L2 reslice + VFS overlay benchmarks under `taxis bench --cache`.

use std::collections::VecDeque;
use std::fmt::Display;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use fg_core::models::Oid;
use fg_core::traits::OdbStore;
use fg_storage::materialized_cache::RingIndex;
use fg_storage::warm_slot_ring::remove_slot_tree_safe;
use fg_storage::{
    LooseOdb, MaterializeOutcome, MaterializeTargetKind, MaterializedBlobPool, OdbRouter,
};
use serde::{Deserialize, Serialize};

use super::cache_bench_ops::{
    bench_daemon_vfs_overlay_100steps, bench_worktree_reslice_warm_slot_20diff,
};
use crate::bench::e2e::create_bench_temp_dir;

/// Single cache or overlay benchmark measurement.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CacheBenchMetric {
    pub name: String,
    pub iterations: usize,
    pub total_duration_us: u64,
    pub avg_latency_ns: u64,
    pub ops_per_sec: u64,
    pub detail: String,
}

/// JSON/text report emitted by `taxis bench --cache`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CacheBenchReport {
    pub engine: String,
    pub operation: String,
    pub metrics: Vec<CacheBenchMetric>,
}

pub(super) struct BenchDirGuard(pub(super) PathBuf);

impl Drop for BenchDirGuard {
    fn drop(&mut self) {
        let _ = remove_slot_tree_safe(&self.0);
    }
}

/// Runs all four deterministic LayerFS-inspired cache and overlay benchmarks.
#[must_use]
pub fn run_cache_benchmark_suite() -> CacheBenchReport {
    CacheBenchReport {
        engine: "taxis".to_owned(),
        operation: "cache_bench".to_owned(),
        metrics: vec![
            unwrap_or_err_metric(
                "sieve_vs_fifo_scan_resistance",
                bench_sieve_vs_fifo_scan_resistance(),
            ),
            unwrap_or_err_metric(
                "worktree_add_cold_vs_l1_cas_hit",
                bench_worktree_add_cold_vs_l1_cas_hit(),
            ),
            unwrap_or_err_metric(
                "worktree_reslice_warm_slot_20diff",
                bench_worktree_reslice_warm_slot_20diff(),
            ),
            unwrap_or_err_metric(
                "daemon_vfs_overlay_100steps",
                bench_daemon_vfs_overlay_100steps(),
            ),
        ],
    }
}

#[cold]
fn unwrap_or_err_metric(name: &str, outcome: Result<CacheBenchMetric, String>) -> CacheBenchMetric {
    match outcome {
        Ok(metric) => metric,
        Err(reason) => CacheBenchMetric {
            name: name.to_owned(),
            iterations: 0,
            total_duration_us: 0,
            avg_latency_ns: 0,
            ops_per_sec: 0,
            detail: reason,
        },
    }
}

#[cold]
pub(super) fn bench_err(stage: &str, err: impl Display) -> String {
    format!("{stage}: {err}")
}

fn bench_sieve_vs_fifo_scan_resistance() -> Result<CacheBenchMetric, String> {
    const BLOB_BYTES: u64 = 1024;
    const HOT_COUNT: usize = 8;
    const SCAN_COUNT: usize = 24;
    let hot_oids: Vec<Oid> = (0..HOT_COUNT)
        .map(|idx| Oid::from_bytes([(idx + 1) as u8; 20]))
        .collect();
    let scan_oids: Vec<Oid> = (0..SCAN_COUNT)
        .map(|idx| Oid::from_bytes([(idx + 64) as u8; 20]))
        .collect();

    let started = Instant::now();
    let mut ring = RingIndex::empty(16 * BLOB_BYTES);
    for round in 1..=2u64 {
        for &oid in &hot_oids {
            let _ = ring.record_batch(&[(oid, BLOB_BYTES)], round);
        }
    }
    for (idx, &oid) in scan_oids.iter().enumerate() {
        let _ = ring.record_batch(&[(oid, BLOB_BYTES)], (idx + 3) as u64);
    }
    let sieve_hits = hot_oids
        .iter()
        .filter(|oid| ring.entries.iter().any(|entry| &entry.oid == *oid))
        .count();
    let duration = started.elapsed();

    let mut fifo: VecDeque<Oid> = VecDeque::with_capacity(16);
    for &oid in hot_oids
        .iter()
        .chain(hot_oids.iter())
        .chain(scan_oids.iter())
    {
        if !fifo.contains(&oid) {
            if fifo.len() >= 16 {
                let _ = fifo.pop_front();
            }
            fifo.push_back(oid);
        }
    }
    let fifo_hits = hot_oids.iter().filter(|oid| fifo.contains(oid)).count();
    if sieve_hits < fifo_hits {
        return Err(format!(
            "sieve hits {sieve_hits} regressed below fifo hits {fifo_hits}"
        ));
    }

    Ok(build_metric(
        "sieve_vs_fifo_scan_resistance",
        HOT_COUNT * 2 + SCAN_COUNT,
        duration,
        format!("sieve_hot_hits={sieve_hits}/{HOT_COUNT}, fifo_hot_hits={fifo_hits}/{HOT_COUNT}"),
    ))
}

fn bench_worktree_add_cold_vs_l1_cas_hit() -> Result<CacheBenchMetric, String> {
    const FILE_COUNT: usize = 64;
    let scratch_path =
        create_bench_temp_dir("cache_bench_l1").map_err(|err| bench_err("create l1 dir", err))?;
    let _guard = BenchDirGuard(scratch_path.clone());
    let repo_dir = scratch_path.join("repo");
    let wt_cold = scratch_path.join("wt_cold");
    let wt_warm = scratch_path.join("wt_warm");
    let _ = fs::create_dir_all(repo_dir.join("objects"));
    let _ = fs::create_dir_all(&wt_cold);
    let _ = fs::create_dir_all(&wt_warm);

    let odb_write = LooseOdb::new(&repo_dir);
    let mut cold_targets = Vec::with_capacity(FILE_COUNT);
    let mut warm_targets = Vec::with_capacity(FILE_COUNT);
    for idx in 0..FILE_COUNT {
        let oid = odb_write
            .write_object("blob", &build_bench_blob(idx, 4096))
            .map_err(|err| bench_err("write bench blob", err))?;
        cold_targets.push((oid, wt_cold.join(indexed_file_name("cold", idx))));
        warm_targets.push((oid, wt_warm.join(indexed_file_name("warm", idx))));
    }

    let router = OdbRouter::open(repo_dir.join("objects"))
        .map_err(|err| bench_err("open odb router", err))?;
    let pool = MaterializedBlobPool::open(repo_dir.join("cache/blobs"), 16 * 1024 * 1024);
    let mut populated = Vec::with_capacity(FILE_COUNT);
    let cold_started = Instant::now();
    for (oid, dst_path) in &cold_targets {
        let (_, payload) = router
            .read_shared_required(oid)
            .map_err(|err| bench_err("read odb blob", err))?;
        let _ = pool
            .populate_and_materialize(
                oid,
                payload.as_ref(),
                dst_path,
                MaterializeTargetKind::WritableInScope,
            )
            .map_err(|err| bench_err("cold populate", err))?;
        populated.push((*oid, payload.len() as u64));
    }
    let _ = pool
        .commit_ring_batch(&populated)
        .map_err(|err| bench_err("commit ring batch", err))?;
    let cold_us = cold_started.elapsed().as_micros() as u64;

    let same_vol = pool.is_same_volume_as(&wt_warm);
    let warm_started = Instant::now();
    let hit_count = warm_targets
        .iter()
        .filter(|(oid, dst_path)| {
            matches!(
                pool.materialize_if_present_on_volume(
                    oid,
                    dst_path,
                    MaterializeTargetKind::ReadOnlyGhost,
                    same_vol
                ),
                Some(
                    MaterializeOutcome::HitHardlink
                        | MaterializeOutcome::HitReflink
                        | MaterializeOutcome::HitCopy
                )
            )
        })
        .count();
    let warm_elapsed = warm_started.elapsed();
    if hit_count != FILE_COUNT {
        return Err(format!("expected {FILE_COUNT} CAS hits, got {hit_count}"));
    }

    Ok(build_metric(
        "worktree_add_cold_vs_l1_cas_hit",
        FILE_COUNT,
        warm_elapsed,
        format!(
            "cold_us={cold_us}, l1_hit_us={}, cas_hits={hit_count}/{FILE_COUNT}",
            warm_elapsed.as_micros()
        ),
    ))
}

#[cold]
pub(super) fn build_bench_blob(seed: usize, len: usize) -> Vec<u8> {
    let mut buf = format!("// bench blob seed={seed}\n").into_bytes();
    buf.resize(len, b'x');
    buf
}

#[cold]
pub(super) fn indexed_file_name(prefix: &str, idx: usize) -> String {
    format!("{prefix}_{idx:03}.rs")
}

#[cold]
pub(super) fn build_metric(
    name: &str,
    iterations: usize,
    duration: Duration,
    detail: String,
) -> CacheBenchMetric {
    let total_ns = duration.as_nanos().max(1);
    CacheBenchMetric {
        name: name.to_owned(),
        iterations,
        total_duration_us: duration.as_micros() as u64,
        avg_latency_ns: (total_ns / (iterations.max(1) as u128)) as u64,
        ops_per_sec: ((iterations.max(1) as u128) * 1_000_000_000 / total_ns) as u64,
        detail,
    }
}

/// Formats [`CacheBenchReport`] succinctly for terminal output.
pub fn print_cache_bench_table(report: &CacheBenchReport) {
    println!("=== Taxis Cache & Ephemeral Overlay Benchmarks ===");
    for metric in &report.metrics {
        println!(
            "  {:<36} {} us ({} op/s) -- {}",
            metric.name, metric.total_duration_us, metric.ops_per_sec, metric.detail
        );
    }
}
