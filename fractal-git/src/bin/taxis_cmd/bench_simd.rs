//! Module: taxis_cmd::bench_simd — SIMD & Advanced Diff Micro-Benchmark Suite
//! File Path: src/bin/taxis_cmd/bench_simd.rs
//! Architecture Role: Measures hardware-accelerated SIMD primitives, adaptive diff engines,
//!   Teddy secret prefiltering, and zero-copy FlatIndxView parsing under `taxis bench --simd`.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use fg_algorithms::diff::{bit_parallel_wide_diff, AdvancedDiffEngine, AdvancedDiffOptions};
use fg_core::simd::{common_prefix_len_simd, cpu_caps, crc32c, scan_text_stats_simd, CpuCaps};
use fg_gate::audit_engine::scan_content_secrets;
use fg_native::FlatIndxView;
use serde::Serialize;

#[path = "bench_simd_fixtures.rs"]
mod fixtures;

use self::fixtures::{build_10k_pair, build_5k_indx, build_moved_150_pair, repeat_rust};
use super::super::common::{print_json, CliContext};

#[derive(Debug, Clone, Serialize)]
struct SimdBenchMetric {
    name: &'static str,
    iterations: usize,
    total_duration_us: u64,
    us_per_op: f64,
    throughput_gb_s: Option<f64>,
    throughput_mb_s: Option<f64>,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
struct SimdBenchReport {
    engine: &'static str,
    operation: &'static str,
    cpu_caps: CpuCapsJson,
    metrics: Vec<SimdBenchMetric>,
}

#[derive(Debug, Clone, Copy, Serialize)]
struct CpuCapsJson {
    sse2: bool,
    ssse3: bool,
    sse42: bool,
    pclmulqdq: bool,
    avx2: bool,
    neon: bool,
}

/// Executes all 8 SIMD and advanced-diff micro-benchmarks and prints table or JSON output.
pub fn handle_simd_bench(ctx: &CliContext) {
    let c = cpu_caps();
    let report = SimdBenchReport {
        engine: "taxis",
        operation: "simd_bench",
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
    let (started, mut acc, mut last) = (Instant::now(), 0u64, 0u64);
    for _ in 0..iters {
        last = black_box(op());
        acc = acc.wrapping_add(last);
    }
    let elapsed = started.elapsed();
    let _ = black_box(acc);
    let (secs, total_b) = (elapsed.as_secs_f64().max(1e-9), (bpo * iters) as f64);
    let (throughput_gb_s, throughput_mb_s) = match (bpo, gb) {
        (0, _) => (None, None),
        (_, true) => (Some(total_b / secs / 1e9), None),
        (_, false) => (None, Some(total_b / secs / 1e6)),
    };
    SimdBenchMetric {
        name,
        iterations: iters,
        total_duration_us: elapsed.as_micros() as u64,
        us_per_op: (elapsed.as_secs_f64() * 1e6) / (iters.max(1) as f64),
        throughput_gb_s,
        throughput_mb_s,
        detail: detail(last),
    }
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
