//! Module: fractal-git — Deterministic Fixtures for Math-Driven Micro-Benchmarks
//! File Path: src/bench_math_fixtures.rs
//! Architecture Role: Synthesizes repeatable in-memory workloads (synthetic 2,000-node DAG,
//!   64 KiB clean source, mixed-basename pack blobs, and skewed Rust audit slices) for
//!   `src/bench_math_probes.rs`.
//! Dependencies & Triggers: Included by `src/bench_math_probes.rs` under `--features bench`.
//! Responsibilities: Keep fixture construction decoupled from timed benchmark execution loops.
//! Exit Semantics & Design Rationale: Pure in-memory deterministic fixtures with zero disk I/O.

use std::fmt::Write as _;

use fg_algorithms::pack::PackDeltaItem;
use fg_algorithms::query::{FilesetExpr, RevsetGraph};
use fg_core::error::FractalResult;
use fg_core::models::{compute_object_oid, FastOidMap, ObjectKind, Oid};

pub(super) struct SyntheticRevsetDag {
    parents: FastOidMap<Vec<Oid>>,
    timestamps: FastOidMap<u64>,
    head: Oid,
    from_oid: Oid,
    to_oid: Oid,
}

impl SyntheticRevsetDag {
    pub(super) fn build(node_count: usize) -> Self {
        let mut oids = Vec::with_capacity(node_count);
        let mut parents: FastOidMap<Vec<Oid>> =
            FastOidMap::with_capacity_and_hasher(node_count, Default::default());
        let mut timestamps: FastOidMap<u64> =
            FastOidMap::with_capacity_and_hasher(node_count, Default::default());

        for idx in 0..node_count {
            let mut raw = [0u8; 20];
            raw[..4].copy_from_slice(&(idx as u32).to_be_bytes());
            raw[4] = 0xA5;
            let oid = Oid::from_bytes(raw);
            let mut p = Vec::with_capacity(2);
            if idx > 0 {
                p.push(oids[idx - 1]);
            }
            if idx >= 16 && idx % 16 == 0 {
                p.push(oids[idx - 16]);
            }
            parents.insert(oid, p);
            timestamps.insert(oid, 1_700_000_000u64 + (idx as u64) * 60);
            oids.push(oid);
        }

        let head = oids[node_count - 1];
        let from_oid = oids[node_count.saturating_sub(24)];
        let to_oid = oids[node_count.saturating_sub(4)];
        Self {
            parents,
            timestamps,
            head,
            from_oid,
            to_oid,
        }
    }
}

impl RevsetGraph for SyntheticRevsetDag {
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
        match symbol {
            "HEAD" | "@" => Ok(Some(self.head)),
            "from_tag" => Ok(Some(self.from_oid)),
            "to_tag" => Ok(Some(self.to_oid)),
            _ => Ok(None),
        }
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parents.get(commit).cloned().unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        vec![self.head]
    }

    fn commit_touches_fileset(&self, _commit: &Oid, _fileset: &FilesetExpr) -> FractalResult<bool> {
        Ok(false)
    }

    fn commit_timestamp(&self, commit: &Oid) -> Option<u64> {
        self.timestamps.get(commit).copied()
    }
}

pub(super) fn build_clean_source_64k() -> Vec<u8> {
    let unit = b"pub fn compute_metric(x: u64, y: u64) -> u64 { x.wrapping_mul(31).wrapping_add(y ^ 0x55AA) }\n";
    let mut buf = Vec::with_capacity(65_536 + unit.len());
    while buf.len() < 65_536 {
        buf.extend_from_slice(unit);
    }
    buf.truncate(65_536);
    buf
}

pub(super) fn build_pack_delta_fixture() -> Vec<PackDeltaItem> {
    let mut items = Vec::with_capacity(24);
    let mut base_a = vec![b'a'; 2048];
    let mut base_b = vec![b'z'; 2048];
    for (idx, slot) in base_a.iter_mut().enumerate() {
        *slot = b'a' + ((idx * 7 + (idx >> 4)) % 26) as u8;
    }
    for (idx, slot) in base_b.iter_mut().enumerate() {
        *slot = b'0' + ((idx * 13 + (idx >> 3)) % 10) as u8;
    }
    let paths = [
        "src/alpha.rs",
        "src/beta.rs",
        "src/gamma.rs",
        "src/delta.rs",
    ];
    for idx in 0..24usize {
        let family = idx & 1;
        let mut payload = if family == 0 {
            base_a.clone()
        } else {
            base_b.clone()
        };
        let pos = (idx * 73) % 1900;
        payload[pos] ^= 0x1F;
        payload[pos + 1] ^= 0x2A;
        let oid = compute_object_oid(ObjectKind::Blob, &payload);
        items.push(PackDeltaItem::new(oid, ObjectKind::Blob, payload).with_path(paths[idx % 4]));
    }
    items
}

pub(super) fn build_skewed_audit_payloads() -> (Vec<String>, Vec<Vec<u8>>) {
    let mut paths = Vec::with_capacity(12);
    let mut payloads = Vec::with_capacity(12);
    let small_unit = "pub fn leaf_helper(v: u32) -> u32 {\n    v.wrapping_add(1)\n}\n";
    for idx in 0..12usize {
        let mut rel = String::with_capacity(24);
        let _ = write!(rel, "src/mod_{idx}.rs");
        let repeats = if idx < 2 { 120 } else { 8 };
        let mut body = String::with_capacity(repeats * small_unit.len());
        for rep in 0..repeats {
            let _ = write!(
                body,
                "pub fn helper_{idx}_{rep}(v: u32) -> u32 {{\n    v.wrapping_add({})\n}}\n",
                rep + 1
            );
        }
        paths.push(rel);
        payloads.push(body.into_bytes());
    }
    (paths, payloads)
}
