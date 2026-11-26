//! Module: taxis_cmd::bench_simd_fixtures — Deterministic Input Fixtures for SIMD Micro-Benchmarks
//! File Path: src/bin/taxis_cmd/bench_simd_fixtures.rs
//! Architecture Role: Cold input builders separated from `bench_simd.rs` to keep module volume bounded.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use std::fmt::Write as _;

use fg_core::models::{FileMode, Oid};
use fg_native::{IndexEntry, IndxSection};

#[cold]
pub(super) fn repeat_rust(target: usize) -> String {
    let unit = "pub fn compute_metric(input_val: u64, scale_factor: u64) -> u64 {\n\tlet shifted = input_val.rotate_left(7) ^ scale_factor;\n\tshifted.wrapping_add(0x9E37_79B9)\n}\n";
    let mut buf = unit.repeat(target / unit.len() + 1);
    buf.truncate(target);
    buf
}

#[cold]
pub(super) fn build_10k_pair() -> (String, String) {
    let (mut o, mut n) = (
        String::with_capacity(280_000),
        String::with_capacity(280_000),
    );
    for i in 0..10_000usize {
        let _ = writeln!(o, "let line_value_{i:05} = {i}_usize;");
        let val = if i == 5_000 { 999_999 } else { i };
        let _ = writeln!(n, "let line_value_{i:05} = {val}_usize;");
    }
    (o, n)
}

#[cold]
pub(super) fn build_moved_150_pair() -> (String, String) {
    let mut anchor = String::with_capacity(8192);
    for i in 0..180usize {
        let _ = writeln!(anchor, "const ANCHOR_SLOT_{i:03}: usize = {i};");
    }
    let (mut o, mut n) = (String::with_capacity(6000), String::with_capacity(6000));
    o.push_str("fn relocated_pipeline(seed_alpha: u64) -> u64 {\n    let mut acc = seed_alpha;\n");
    n.push_str("fn relocated_pipeline(seed_beta: u64) -> u64 {\n    let mut acc = seed_beta;\n");
    for i in 0..146usize {
        let _ = writeln!(o, "    acc = acc.wrapping_add({i}_u64 ^ 0x55);");
        let mask = if i == 75 { 0xAA } else { 0x55 };
        let _ = writeln!(n, "    acc = acc.wrapping_add({i}_u64 ^ 0x{mask:02X});");
    }
    o.push_str("    acc\n}\n");
    n.push_str("    acc\n}\n");
    (format!("{anchor}{o}"), format!("{n}{anchor}"))
}

#[cold]
pub(super) fn build_5k_indx() -> Vec<u8> {
    let entries: Vec<IndexEntry> = (0..5_000usize)
        .map(|i| {
            IndexEntry::new(
                format!("crates/mod_{:02}/file_{:04}.rs", i % 20, i),
                FileMode::RegularFile,
                Oid::from_bytes([(i & 0xFF) as u8; 20]),
            )
        })
        .collect();
    IndxSection::from_entries(entries)
        .and_then(|s| s.encode())
        .unwrap_or_default()
}
