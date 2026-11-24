//! Module: fractal-git — Synthetic Storage, Index & Adversarial Probe Benchmarks
//! File Path: src/bench_probes.rs
//! Architecture Role: Submodule of `bench` containing `EliasFano`, `.gitignore` glob adversarial,
//!   `PackWindowReader`, cold `OdbRouter`, deep `DagWalker`, reverse ignore, and path validation probes.
//! Dependencies & Triggers: Invoked by `TaxisBenchmarkSuite::run_suite` and `bench` tests.
//! Responsibilities: Execute isolated storage/traversal/validation micro-benchmarks cleanly.
//! Exit Semantics & Design Rationale: Preserves identical metric names and iteration semantics.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use fg_algorithms::pack::{DeltaResolution, PackDeltaChain};
use fg_algorithms::traverse::DagWalker;
use fg_core::constants::metrics::{METRIC_ELIAS_FANO_ACCESS, METRIC_IGNORE_GLOB_ADVERSARIAL};
use fg_core::models::{compute_object_oid, CorrectedCommitDate, ObjectKind, Oid};
use fg_core::{validate_repo_relative_path, FractalResult};
use fg_index::{parse_line, IgnoreMatcher};
use fg_storage::backends::pack_window::PackWindowReader;
use fg_storage::{IdxWriter, OdbRouter, PackWriter};

use super::{e2e, BenchmarkMetric, TaxisBenchmarkSuite};

const METRIC_PACK_WINDOW_LRU: &str = "pack_window_reader_64k_lru";
const METRIC_ODB_ROUTER_PACKED_COLD: &str = "odb_router_packed_cold_read";
const METRIC_DAG_MERGE_BASE_DEEP: &str = "dag_walker_merge_base_deep_history";
const METRIC_IGNORE_MATCHER_REVERSE: &str = "ignore_matcher_reverse_eval";
const METRIC_REPO_PATH_VALIDATE: &str = "repo_path_validate_batch";

fn empty_metric(name: &str) -> BenchmarkMetric {
    BenchmarkMetric {
        name: name.to_string(),
        ..Default::default()
    }
}

fn setup_packed_odb(dir: &Path) -> FractalResult<(OdbRouter, Vec<Oid>)> {
    let pack_dir = dir.join("objects").join("pack");
    std::fs::create_dir_all(&pack_dir)?;
    let chains: Vec<PackDeltaChain> = (0..8u8)
        .map(|idx| {
            let blob = vec![idx.wrapping_add(1); 256];
            PackDeltaChain {
                oid: compute_object_oid(ObjectKind::Blob, &blob),
                kind: ObjectKind::Blob,
                resolution: DeltaResolution::Full { payload: blob },
                original_size: 256,
                depth: 0,
            }
        })
        .collect();
    let oids: Vec<Oid> = chains.iter().map(|chain| chain.oid).collect();
    let pack_file = std::fs::File::create(pack_dir.join("pack-bench.pack"))?;
    let (pack_oid, entries) = PackWriter::write_pack(&chains, pack_file)?;
    IdxWriter::write_idx(
        entries,
        &pack_oid,
        std::fs::File::create(pack_dir.join("pack-bench.idx"))?,
    )?;
    Ok((OdbRouter::with_cache_budget(dir.join("objects"), 0)?, oids))
}

impl TaxisBenchmarkSuite {
    /// Benchmarks `EliasFano` random access at a size that exposes a non-constant `select`.
    ///
    /// The point is the shape, not the absolute number: a constant-time `get` costs the same at
    /// 1 000 elements as at 32 000, so a quadratic prefix rescan shows up as a latency that grows
    /// with the input. This benchmark exists because the operator documented `O(1)` while actually
    /// re-counting its prefix on every call, and nothing measured it.
    pub fn bench_elias_fano_random_access(iterations: usize) -> BenchmarkMetric {
        // Monotone timestamps with realistic gaps, the shapes `fg-storage` actually compresses.
        let count = 32_000usize;
        let values: Vec<u64> = (0..count as u64).map(|i| i * 40 + (i % 7)).collect();
        let Ok(compressed) = fg_algorithms::EliasFano::from_slice(&values) else {
            return empty_metric(METRIC_ELIAS_FANO_ACCESS);
        };

        let start = Instant::now();
        let mut sink = 0u64;
        for round in 0..iterations {
            // Stride by a co-prime so the access pattern covers the whole array without being
            // sequential, which is what a commit-graph lookup actually looks like.
            let index = (round.wrapping_mul(7919)) % count;
            sink = sink.wrapping_add(compressed.get(index).unwrap_or(0));
        }
        let elapsed = start.elapsed();
        std::hint::black_box(sink);

        Self::calculate_metric(METRIC_ELIAS_FANO_ACCESS, iterations, elapsed)
    }

    /// Benchmarks `.gitignore` glob rejection on a star-dense pattern.
    ///
    /// `a*a*a*...b` against an all-`a` subject is the adversarial shape that made the recursive
    /// matcher explore `2^k` partial matches. The workload is sized so a linear walk is
    /// microseconds; an exponential one does not finish.
    pub fn bench_ignore_glob_adversarial(iterations: usize) -> BenchmarkMetric {
        // `a*a*a*...b` against an all-`a` subject: every star can expand, and none of the
        // expansions reaches the trailing literal. A recursive matcher explores 2^k of them.
        let mut pattern = String::new();
        for _ in 0..24 {
            pattern.push_str("a*");
        }
        pattern.push('b');

        // Build the rule through the same parser production uses, so the benchmark cannot drift
        // from the real matcher's rule shape.
        let Some(rule) = parse_line(&pattern, (Path::new(".gitignore"), 1), "") else {
            return empty_metric(METRIC_IGNORE_GLOB_ADVERSARIAL);
        };
        let matcher = IgnoreMatcher::from_rules(vec![rule]);
        let subject: String = "a".repeat(64);

        let start = Instant::now();
        let mut rejected = 0usize;
        for _ in 0..iterations {
            if !std::hint::black_box(
                std::hint::black_box(&matcher).is_ignored(std::hint::black_box(&subject), false),
            ) {
                rejected += 1;
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(
            rejected, iterations,
            "the adversarial pattern must not match"
        );

        Self::calculate_metric(METRIC_IGNORE_GLOB_ADVERSARIAL, iterations, elapsed)
    }

    /// Benchmarks zero-alloc windowed reads across a 640 KiB pack file using `PackWindowReader`.
    pub fn bench_pack_window_reader_64k_lru(iterations: usize) -> BenchmarkMetric {
        let Ok(dir) = e2e::create_bench_temp_dir("pack_win") else {
            return empty_metric(METRIC_PACK_WINDOW_LRU);
        };
        let pack_path = dir.join("window_probe.pack");
        let payload: Vec<u8> = (0..640 * 1024).map(|idx| (idx % 251) as u8).collect();
        let Some(reader) = std::fs::write(&pack_path, &payload)
            .ok()
            .and_then(|()| PackWindowReader::open(&pack_path, 64 * 1024).ok())
        else {
            let _ = std::fs::remove_dir_all(&dir);
            return empty_metric(METRIC_PACK_WINDOW_LRU);
        };
        assert!(reader.total_len() >= 512 * 1024);
        let (mut buf, mut sink, start) = ([0u8; 64], 0u64, Instant::now());
        for idx in 0..iterations {
            let offset = (((idx * 7) % 10) * 65_536 + 128) as u64;
            if let Ok(read_bytes) = reader.read_into_at(offset, &mut buf) {
                sink = sink.wrapping_add(read_bytes as u64 + u64::from(buf[0]));
            }
        }
        let elapsed = start.elapsed();
        std::hint::black_box(sink);
        drop(reader);
        let _ = std::fs::remove_dir_all(&dir);
        Self::calculate_metric(METRIC_PACK_WINDOW_LRU, iterations, elapsed)
    }

    /// Benchmarks cold packed object reads via `OdbRouter` with zero loose-shard stat overhead.
    pub fn bench_odb_router_packed_cold_read(iterations: usize) -> BenchmarkMetric {
        let Ok(dir) = e2e::create_bench_temp_dir("odb_cold") else {
            return empty_metric(METRIC_ODB_ROUTER_PACKED_COLD);
        };
        let Ok((odb, oids)) = setup_packed_odb(&dir) else {
            let _ = std::fs::remove_dir_all(&dir);
            return empty_metric(METRIC_ODB_ROUTER_PACKED_COLD);
        };
        let (start, mut hits) = (Instant::now(), 0usize);
        for idx in 0..iterations {
            if let Ok(Some(obj_read)) = odb.read(&oids[idx % oids.len()]) {
                hits += obj_read.payload.len();
            }
        }
        let elapsed = start.elapsed();
        std::hint::black_box(hits);
        assert!(hits > 0);
        drop(odb);
        let _ = std::fs::remove_dir_all(&dir);
        Self::calculate_metric(METRIC_ODB_ROUTER_PACKED_COLD, iterations, elapsed)
    }

    /// Benchmarks `DagWalker::find_merge_bases_with_ccd` early termination on a 500-commit trunk.
    pub fn bench_dag_walker_merge_base_deep_history(iterations: usize) -> BenchmarkMetric {
        let oid_at = |hi: u8, idx: u16| -> Oid {
            let mut raw = [hi; 20];
            raw[..2].copy_from_slice(&idx.to_be_bytes());
            Oid::from_bytes(raw)
        };
        let ccd = |step: u64| CorrectedCommitDate(step * 10);
        let mut nodes: HashMap<Oid, (CorrectedCommitDate, Vec<Oid>)> = HashMap::with_capacity(512);
        nodes.insert(oid_at(0, 0), (ccd(1), vec![]));
        for idx in 1..500u16 {
            nodes.insert(
                oid_at(0, idx),
                (ccd(idx as u64 + 1), From::from([oid_at(0, idx - 1)])),
            );
        }
        let (fork_oid, mut prev) = (oid_at(0, 490), oid_at(0, 490));
        for idx in 0..5u16 {
            let oid = oid_at(0xff, idx);
            nodes.insert(oid, (ccd(492 + idx as u64), From::from([prev])));
            prev = oid;
        }
        let (tip_trunk, tip_side) = (oid_at(0, 499), oid_at(0xff, 4));
        let mut lookup = |oid: &Oid| nodes.get(oid).cloned();
        let start = Instant::now();
        for _ in 0..iterations {
            let bases = DagWalker::find_merge_bases_with_ccd(&tip_trunk, &tip_side, &mut lookup);
            assert_eq!(bases.as_slice(), &[fork_oid]);
        }
        Self::calculate_metric(METRIC_DAG_MERGE_BASE_DEEP, iterations, start.elapsed())
    }

    /// Benchmarks reverse-order `IgnoreMatcher` evaluation over realistic rules with negation.
    pub fn bench_ignore_matcher_reverse_eval(iterations: usize) -> BenchmarkMetric {
        const RULES: [&str; 4] = ["*.log", "target/", "!important.log", "build/*.o"];
        const SUBJECTS: [&str; 3] = ["src/a.rs", "target/a.o", "important.log"];
        let rules: Vec<_> = RULES
            .iter()
            .enumerate()
            .filter_map(|(idx, line)| parse_line(line, (Path::new(".gitignore"), idx + 1), ""))
            .collect();
        let matcher = IgnoreMatcher::from_rules(rules);
        let (start, mut ignored_count) = (Instant::now(), 0usize);
        for idx in 0..iterations {
            if std::hint::black_box(matcher.is_ignored(SUBJECTS[idx % SUBJECTS.len()], false)) {
                ignored_count += 1;
            }
        }
        let elapsed = start.elapsed();
        std::hint::black_box(ignored_count);
        Self::calculate_metric(METRIC_IGNORE_MATCHER_REVERSE, iterations, elapsed)
    }

    /// Benchmarks batch `validate_repo_relative_path` throughput with zero-alloc reserved checks.
    pub fn bench_repo_path_validate_batch(iterations: usize) -> BenchmarkMetric {
        const PATHS: [&str; 4] = ["src/lib.rs", "a/b/c.txt", "tests/a.rs", ".gitignore"];
        let (start, mut valid_count) = (Instant::now(), 0usize);
        for _ in 0..iterations {
            for path in PATHS {
                let ok = std::hint::black_box(validate_repo_relative_path(path).is_ok());
                valid_count += usize::from(ok);
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(valid_count, iterations * PATHS.len());
        Self::calculate_metric(METRIC_REPO_PATH_VALIDATE, iterations, elapsed)
    }
}
