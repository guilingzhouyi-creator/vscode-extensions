//! Module: taxis_cmd::bench_simd — SIMD & Advanced Diff Micro-Benchmark Suite
//! File Path: src/bin/taxis_cmd/bench_simd.rs
//! Architecture Role: Measures hardware-accelerated SIMD primitives, adaptive diff engines,
//!   Teddy secret prefiltering, and zero-copy FlatIndxView parsing under `taxis bench --simd`.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Instant;

use fg_algorithms::diff::{bit_parallel_wide_diff, AdvancedDiffEngine, AdvancedDiffOptions};
use fg_core::simd::{common_prefix_len_simd, cpu_caps, crc32c, scan_text_stats_simd, CpuCaps};
use fg_gate::audit_engine::scan_content_secrets;
use fg_native::FlatIndxView;
use fractal_git::bench::{BenchmarkMetric, BenchmarkProfile, TaxisBenchmarkSuite};
use fractal_git::constants::cli::CliTag;
use serde::{Deserialize, Serialize};

#[path = "bench_simd_fixtures.rs"]
mod fixtures;

use self::fixtures::{build_10k_pair, build_5k_indx, build_moved_150_pair, repeat_rust};
use super::super::common::{fail_io, find_arg_value, print_json, CliContext};

const SIMD_BASELINE_DIR: &str = "baselines";
const SIMD_SAMPLES: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SimdBenchMetric {
    name: String,
    iterations: usize,
    total_duration_us: u64,
    us_per_op: f64,
    #[serde(default)]
    sample_count: u32,
    #[serde(default)]
    observed_min_us: f64,
    #[serde(default)]
    observed_max_us: f64,
    throughput_gb_s: Option<f64>,
    throughput_mb_s: Option<f64>,
    detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SimdBenchReport {
    engine: String,
    operation: String,
    #[serde(default)]
    profile: BenchmarkProfile,
    cpu_caps: CpuCapsJson,
    metrics: Vec<SimdBenchMetric>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct CpuCapsJson {
    sse2: bool,
    ssse3: bool,
    sse42: bool,
    pclmulqdq: bool,
    avx2: bool,
    neon: bool,
}

/// Executes all 8 SIMD and advanced-diff micro-benchmarks with optional baseline save/verify.
pub fn handle_simd_bench(ctx: &CliContext) {
    let c = cpu_caps();
    let report = SimdBenchReport {
        engine: "taxis".to_owned(),
        operation: "simd_bench".to_owned(),
        profile: BenchmarkProfile::current(),
        cpu_caps: CpuCapsJson {
            sse2: c.sse2,
            ssse3: c.ssse3,
            sse42: c.sse42,
            pclmulqdq: c.pclmulqdq,
            avx2: c.avx2,
            neon: c.neon,
        },
        metrics: collect_simd_metrics(),
    };
    if let Some(save_file) = find_arg_value(&ctx.args, &["--save-baseline"]).map(PathBuf::from) {
        save_simd_baseline(&save_file, &report);
    }
    if let Some(verify_arg) = find_arg_value(&ctx.args, &["--verify-baseline"]).map(PathBuf::from) {
        verify_simd_baseline(&verify_arg, &report);
    }
    if ctx.json_mode {
        print_json(&report);
    } else {
        print_simd_table(&report, c);
    }
}

fn collect_simd_metrics() -> Vec<SimdBenchMetric> {
    let buf: Vec<u8> = (0..65_536).map(|i| ((i * 31) ^ (i >> 5)) as u8).collect();
    let mut buf_b = buf.clone();
    buf_b[65_535] ^= 0x55;
    let (txt_64k, clean_1mb) = (repeat_rust(65_536), repeat_rust(1 << 20));
    let ((o10k, n10k), (omv, nmv)) = (build_10k_pair(), build_moved_150_pair());
    let h_o: Vec<u32> = (0..256).map(|i: u32| i.wrapping_mul(0x9E37_79B9)).collect();
    let mut h_n = h_o.clone();
    h_n[64] ^= 0xDEAD_BEEF;
    h_n[192] ^= 0xCAFE_BABE;
    let (indx, opts) = (build_5k_indx(), AdvancedDiffOptions::default());

    let m1 = bench(
        ("crc32c_64k_simd", 2048, 65_536, true),
        || u64::from(crc32c(black_box(&buf))),
        |_| "buf_bytes=65536".to_owned(),
    );
    let m2 = bench(
        ("text_stats_64k_simd", 1024, txt_64k.len(), true),
        || scan_text_stats_simd(black_box(txt_64k.as_bytes()), false).lf,
        |_| format!("buf_bytes={}", txt_64k.len()),
    );
    let m3 = bench(
        ("common_prefix_64k_simd", 2048, 65_536, true),
        || common_prefix_len_simd(black_box(&buf), black_box(&buf_b)) as u64,
        |_| "matched_prefix=65535".to_owned(),
    );
    let m4 = bench(
        ("diff_10k_lines_single_edit", 64, 0, false),
        || {
            AdvancedDiffEngine::diff(black_box(&o10k), black_box(&n10k), &opts)
                .line_edits
                .len() as u64
        },
        |h| format!("lines=10000, hunks={h}"),
    );
    let m5 = bench(
        ("diff_256_lines_bit_parallel_wide", 1024, 0, false),
        || {
            let (o, n) = bit_parallel_wide_diff(black_box(&h_o), black_box(&h_n));
            (o.len() + n.len()) as u64
        },
        |_| "lines=256".to_owned(),
    );
    let m6 = bench(
        ("diff_moved_150_lines_agent_compact", 64, 0, false),
        || {
            let out = AdvancedDiffEngine::diff(black_box(&omv), black_box(&nmv), &opts);
            let inner = out.moved_blocks.first().map_or(0, |b| b.inner_edits.len());
            ((out.moved_blocks.len() as u64) << 32) | (inner as u64)
        },
        |p| format!("moved_blocks={}, inner_edits={}", p >> 32, p & 0xFFFF_FFFF),
    );
    let m7 = bench(
        ("secrets_scan_clean_1mb_teddy", 32, clean_1mb.len(), false),
        || scan_content_secrets(black_box(&clean_1mb)).len() as u64,
        |f| format!("clean_bytes={}, findings={f}", clean_1mb.len()),
    );
    let m8 = bench(
        ("flat_indx_5k_zero_copy", 256, 0, false),
        || {
            FlatIndxView::parse(black_box(&indx)).map_or(0, |v| {
                let _ = black_box(
                    v.iter()
                        .fold(0u64, |a, e| a.wrapping_add(e.path.len() as u64)),
                );
                v.len() as u64
            })
        },
        |n| format!("entries={n}, bytes={}", indx.len()),
    );
    vec![m1, m2, m3, m4, m5, m6, m7, m8]
}

fn bench(
    spec: (&'static str, usize, usize, bool),
    mut op: impl FnMut() -> u64,
    detail: impl FnOnce(u64) -> String,
) -> SimdBenchMetric {
    let (name, iters, bpo, gb) = spec;
    (0..8).for_each(|_| {
        let _ = black_box(op());
    });
    let mut best_elapsed = std::time::Duration::MAX;
    let mut worst_elapsed = std::time::Duration::ZERO;
    let mut last = 0u64;
    for _ in 0..SIMD_SAMPLES {
        let (started, mut acc) = (Instant::now(), 0u64);
        for _ in 0..iters {
            last = black_box(op());
            acc = acc.wrapping_add(last);
        }
        let elapsed = started.elapsed();
        let _ = black_box(acc);
        best_elapsed = best_elapsed.min(elapsed);
        worst_elapsed = worst_elapsed.max(elapsed);
    }
    let denom = iters.max(1) as f64;
    let secs = best_elapsed.as_secs_f64().max(1e-9);
    let total_b = (bpo * iters) as f64;
    let (throughput_gb_s, throughput_mb_s) = match (bpo, gb) {
        (0, _) => (None, None),
        (_, true) => (Some(total_b / secs / 1e9), None),
        (_, false) => (None, Some(total_b / secs / 1e6)),
    };
    let min_us = (best_elapsed.as_secs_f64() * 1e6) / denom;
    let max_us = (worst_elapsed.as_secs_f64() * 1e6) / denom;
    SimdBenchMetric {
        name: name.to_owned(),
        iterations: iters,
        total_duration_us: best_elapsed.as_micros() as u64,
        us_per_op: min_us,
        sample_count: SIMD_SAMPLES as u32,
        observed_min_us: min_us,
        observed_max_us: max_us,
        throughput_gb_s,
        throughput_mb_s,
        detail: detail(last),
    }
}

fn simd_report_to_suite(report: &SimdBenchReport) -> TaxisBenchmarkSuite {
    let metrics = report
        .metrics
        .iter()
        .map(|m| {
            let avg_ns = (m.us_per_op * 1000.0).round().max(1.0) as u64;
            let min_ns = if m.observed_min_us > 0.0 {
                (m.observed_min_us * 1000.0).round().max(1.0) as u64
            } else {
                avg_ns
            };
            let max_ns = if m.observed_max_us > 0.0 {
                (m.observed_max_us * 1000.0).round().max(min_ns as f64) as u64
            } else {
                avg_ns
            };
            BenchmarkMetric {
                name: m.name.clone(),
                iterations: m.iterations,
                total_duration_us: m.total_duration_us,
                avg_latency_ns: avg_ns,
                ops_per_sec: 1e9 / avg_ns as f64,
                sample_count: m.sample_count.max(1),
                observed_min_ns: min_ns,
                observed_max_ns: max_ns,
            }
        })
        .collect();
    TaxisBenchmarkSuite {
        engine: report.engine.clone(),
        version: "0.1.0".to_owned(),
        timestamp_ms: 1_700_000_000_000,
        profile: report.profile,
        metrics,
    }
}

fn resolve_simd_baseline(verify_arg: &Path) -> PathBuf {
    let raw = verify_arg.to_string_lossy();
    let trimmed = raw.trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
    if trimmed.eq_ignore_ascii_case("auto") {
        let name = format!(
            "taxis-simd.{}.baseline.json",
            BenchmarkProfile::current().as_str()
        );
        return PathBuf::from(SIMD_BASELINE_DIR).join(name);
    }
    PathBuf::from(trimmed)
}

fn save_simd_baseline(save_file: &Path, report: &SimdBenchReport) {
    if let Some(parent) = save_file.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            fail_io(
                format!("create SIMD baseline directory '{}'", parent.display()),
                err,
            );
        }
    }
    let json = match serde_json::to_string_pretty(report) {
        Ok(s) => s,
        Err(err) => fail_io("serialize SIMD benchmark baseline", err),
    };
    if let Err(err) = std::fs::write(save_file, format!("{json}\n")) {
        fail_io(
            format!("save SIMD baseline to '{}'", save_file.display()),
            err,
        );
    }
    println!(
        "Saved '{}' profile SIMD benchmark baseline to {}",
        report.profile.as_str(),
        save_file.display()
    );
}

fn verify_simd_baseline(verify_arg: &Path, report: &SimdBenchReport) {
    let path = resolve_simd_baseline(verify_arg);
    let content = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => fail_io(format!("read SIMD baseline '{}'", path.display()), err),
    };
    let baseline: SimdBenchReport = match serde_json::from_str(&content) {
        Ok(parsed) => parsed,
        Err(err) => fail_io(format!("parse SIMD baseline '{}'", path.display()), err),
    };
    let current_suite = simd_report_to_suite(report);
    let base_suite = simd_report_to_suite(&baseline);
    let tol = report.profile.tolerance_pct();
    let verdict = current_suite.compare_with_baseline(&base_suite, tol);
    if verdict.passed {
        println!(
            "TB-REGRESSION (SIMD): Performance ratchet passed (within {:.0}% tolerance for '{}' profile).",
            tol,
            report.profile.as_str()
        );
        for imp in &verdict.improvements {
            println!("  {} {}", CliTag::OPTIMIZED, imp);
        }
        return;
    }
    if let Some(detail) = &verdict.profile_mismatch {
        eprintln!("TB-REGRESSION (SIMD): Baseline profile mismatch — {detail}");
    }
    for reg in &verdict.regressions {
        eprintln!("  {} {}", CliTag::FAIL, reg);
    }
    for name in &verdict.unbaselined {
        eprintln!(
            "  {} {}: omitted from frozen SIMD baseline",
            CliTag::FAIL,
            name
        );
    }
    std::process::exit(1);
}

fn print_simd_table(report: &SimdBenchReport, c: CpuCaps) {
    let sep = "-".repeat(94);
    println!("=== Taxis SIMD & Advanced Diff Micro-Benchmarks ===");
    println!(
        "CPU Capabilities: sse2={} ssse3={} sse4.2={} pclmulqdq={} avx2={} neon={}",
        c.sse2, c.ssse3, c.sse42, c.pclmulqdq, c.avx2, c.neon
    );
    println!(
        "{:<36} {:>7} {:>12} {:>12}  Detail\n{sep}",
        "Benchmark Metric", "Iters", "Latency", "Throughput"
    );
    let (mut lat, mut tp) = (String::with_capacity(24), String::with_capacity(24));
    for m in &report.metrics {
        lat.clear();
        tp.clear();
        let (val, unit) = if m.us_per_op >= 1000.0 {
            (m.us_per_op / 1000.0, "ms")
        } else {
            (m.us_per_op, "us")
        };
        let _ = write!(lat, "{val:.2} {unit}/op");
        let _ = match (m.throughput_gb_s, m.throughput_mb_s) {
            (Some(gb), _) => write!(tp, "{gb:.2} GB/s"),
            (_, Some(mb)) => write!(tp, "{mb:.2} MB/s"),
            (None, None) => write!(tp, "-"),
        };
        println!(
            "{:<36} {:>7} {:>12} {:>12}  {}",
            m.name, m.iterations, lat, tp, m.detail
        );
    }
    println!("{sep}");
}
