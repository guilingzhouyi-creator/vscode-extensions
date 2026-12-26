//! Module: fg-storage — Lazy Per-Shard Probe Tests for OdbRouter
//! File Path: crates/fg-storage/src/backends/odb_router_lazy_tests.rs
//! Architecture Role: Unit tests verifying lazy tri-state per-shard loose object discovery and
//!   concurrent `Send + Sync` safety on `OdbRouter`.
//! Dependencies & Triggers: Loaded under `#[cfg(test)]` by `crates/fg-storage/src/backends/odb_router.rs`.
//! Responsibilities: Exercise `SHARD_UNKNOWN` -> `SHARD_ABSENT`/`SHARD_PRESENT` CAS transitions.
//! Exit Semantics & Design Rationale: Keeps loose-shard unit tests external to `odb_router.rs` so
//!   production router code stays within the workspace ELOC ceiling.
//!
//! Domain Governance Rules: FGT-STO-001 (storage hierarchy).

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use flate2::write::ZlibEncoder;
use flate2::Compression;

use fg_core::models::{compute_object_oid, ObjectKind, Oid};

use super::{OdbRouter, SHARD_ABSENT, SHARD_PRESENT, SHARD_UNKNOWN};

fn scratch_dir(label: &str) -> PathBuf {
    let base = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("target")
        .join("test_tmp")
        .join("fg-odb-router-lazy");
    let _ = fs::create_dir_all(&base);
    let path = base.join(format!("{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create scratch");
    path
}

fn write_valid_loose(objects_dir: &std::path::Path, content: &[u8]) -> Oid {
    let oid = compute_object_oid(ObjectKind::Blob, content);
    let hex = oid.to_hex();
    let shard = objects_dir.join(&hex[..2]);
    fs::create_dir_all(&shard).expect("create shard");
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    write!(enc, "blob {}\0", content.len()).expect("hdr");
    enc.write_all(content).expect("body");
    let compressed = enc.finish().expect("finish");
    fs::write(shard.join(&hex[2..]), compressed).expect("write loose");
    oid
}

#[test]
fn odb_router_is_send_and_sync_and_caches_per_shard_lazily() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<OdbRouter>();

    let dir = scratch_dir("lazy_per_shard");
    let present_a = write_valid_loose(&dir, b"shard-present-a");
    let present_b = write_valid_loose(&dir, b"shard-present-b");
    let absent_byte = present_a.as_bytes()[0].wrapping_add(1);
    let absent_byte = if absent_byte == present_b.as_bytes()[0] {
        absent_byte.wrapping_add(1)
    } else {
        absent_byte
    };
    let absent_oid = Oid::from_bytes([absent_byte; 20]);

    let router = Arc::new(OdbRouter::with_cache_budget(&dir, 0).expect("open"));

    // Initially all 256 slots are unknown (0); no upfront 257-read_dir scan occurred.
    assert_eq!(
        router.loose_shards[usize::from(present_a.as_bytes()[0])].load(Ordering::Acquire),
        SHARD_UNKNOWN
    );
    assert_eq!(
        router.loose_shards[usize::from(absent_byte)].load(Ordering::Acquire),
        SHARD_UNKNOWN
    );

    // Absent shard lookup caches SHARD_ABSENT (1) without touching other shards.
    assert!(!router.contains(&absent_oid));
    assert!(matches!(router.read(&absent_oid), Ok(None)));
    assert_eq!(
        router.loose_shards[usize::from(absent_byte)].load(Ordering::Acquire),
        SHARD_ABSENT
    );
    assert_eq!(
        router.loose_shards[usize::from(present_a.as_bytes()[0])].load(Ordering::Acquire),
        SHARD_UNKNOWN
    );

    // Present shard lookup caches SHARD_PRESENT (2) and reads object cleanly.
    assert_eq!(
        router.read_required(&present_a).expect("read a").payload,
        b"shard-present-a"
    );
    assert_eq!(
        router.loose_shards[usize::from(present_a.as_bytes()[0])].load(Ordering::Acquire),
        SHARD_PRESENT
    );

    // Concurrent multi-shard reads across threads exercise CAS transition safely.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let r = Arc::clone(&router);
            scope.spawn(move || {
                assert!(!r.contains(&absent_oid));
                assert_eq!(
                    r.read_required(&present_b).expect("read b").payload,
                    b"shard-present-b"
                );
            });
        }
    });
    assert_eq!(
        router.loose_shards[usize::from(present_b.as_bytes()[0])].load(Ordering::Acquire),
        SHARD_PRESENT
    );

    let _ = fs::remove_dir_all(&dir);
}
