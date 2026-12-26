//! Module: fg-topology — Reference Store & Protection Unit Tests
//! File Path: crates/fg-topology/src/refs_tests.rs
//! Architecture Role: Unit test suite verifying `packed-refs` stamp cache invalidation,
//!   telemetry ref parsing/protection, CAS zero-guard creation, and append-only deletion locks.
//! Dependencies & Triggers: Exercises `crate::refs` under `cargo test -p fg-topology`.
//! Responsibilities: Guard reference resolution, physical read-only protection, and CAS invariants.
//! Exit Semantics & Design Rationale: Uses workspace-local scratch paths to stay isolated.

use std::fs;

use fg_core::models::Oid;
use fg_core::traits::RefStore;

use crate::refs::{
    apply_os_telemetry_protection, reset_file_write_permission, DiskRefStore, FractalRef,
};

#[test]
fn packed_refs_cache_observes_a_rewritten_file() {
    let base = std::env::var_os("CARGO_TARGET_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default().join("target"));
    let dir = base.join(format!(
        "packed-refs-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(dir.join("refs")).expect("create temp git dir");

    let first_oid = Oid::from_bytes([0x11; 20]);
    let second_oid = Oid::from_bytes([0x22; 20]);
    let packed_path = dir.join("packed-refs");

    std::fs::write(
        &packed_path,
        format!("# pack-refs with: peeled\n{first_oid} refs/heads/main\n"),
    )
    .expect("write first packed-refs");

    let store = DiskRefStore::new(&dir);
    assert_eq!(
        store.get_ref("refs/heads/main").expect("first read"),
        Some(first_oid),
        "first parse must see the first content"
    );
    assert_eq!(
        store.get_ref("refs/heads/main").expect("cached read"),
        Some(first_oid)
    );

    std::fs::write(
        &packed_path,
        format!("# pack-refs with: peeled fully-peeled\n{second_oid} refs/heads/main\n"),
    )
    .expect("rewrite packed-refs");

    assert_eq!(
        store
            .get_ref("refs/heads/main")
            .expect("read after rewrite"),
        Some(second_oid),
        "a stamp change must force a re-parse rather than serve the stale table"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn test_telemetry_ref_roundtrip_and_parsing() {
    let oid = Oid::from_bytes([0x12; 20]);
    let commit_ref = FractalRef::TelemetryCommit { commit_oid: oid };
    let formatted_commit = commit_ref.to_git_ref();
    assert_eq!(
        formatted_commit,
        format!("refs/fractal/telemetry/commit/{}", oid.to_hex())
    );
    assert_eq!(FractalRef::parse(&formatted_commit), Some(commit_ref));

    let ledger_ref = FractalRef::CellTelemetryLedger {
        cell_id: "cell-alpha".into(),
    };
    let formatted_ledger = ledger_ref.to_git_ref();
    assert_eq!(
        formatted_ledger,
        "refs/fractal/telemetry/cell/cell-alpha/ledger"
    );
    assert_eq!(FractalRef::parse(&formatted_ledger), Some(ledger_ref));

    let summary_ref = FractalRef::CardTelemetrySummary {
        cell_id: "cell-alpha".into(),
        card_id: "card-42".into(),
    };
    let formatted_summary = summary_ref.to_git_ref();
    assert_eq!(
        formatted_summary,
        "refs/fractal/telemetry/cell/cell-alpha/card/card-42/summary"
    );
    assert_eq!(FractalRef::parse(&formatted_summary), Some(summary_ref));
}

#[test]
fn test_telemetry_ref_protection_policy() {
    let oid1 = Oid::from_bytes([0x11; 20]);
    let oid2 = Oid::from_bytes([0x22; 20]);
    let ledger_ref = FractalRef::CellTelemetryLedger {
        cell_id: "cell-beta".into(),
    };

    assert!(ledger_ref
        .verify_telemetry_update_policy(Some(oid1), Some(oid2), false)
        .is_ok());
    let force_err = ledger_ref.verify_telemetry_update_policy(Some(oid1), Some(oid2), true);
    assert!(force_err.is_err());
    let delete_err = ledger_ref.verify_telemetry_update_policy(Some(oid1), None, false);
    assert!(delete_err.is_err());

    let trunk_ref = FractalRef::Trunk;
    assert!(trunk_ref
        .verify_telemetry_update_policy(Some(oid1), None, true)
        .is_ok());
}

#[test]
fn test_apply_os_telemetry_protection() {
    let temp_dir = std::path::PathBuf::from("target/test_tmp/taxis_os_lock_test");
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).expect("mkdir");
    let test_file = temp_dir.join("ledger.ndjson");
    fs::write(&test_file, "initial line\n").expect("write");

    assert!(apply_os_telemetry_protection(&test_file).is_ok());
    let metadata = fs::metadata(&test_file).expect("metadata");
    assert!(metadata.permissions().readonly());

    assert!(reset_file_write_permission(&test_file).is_ok());
    let _ = fs::remove_file(&test_file);
    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn non_telemetry_ref_in_telemetry_named_dir_stays_writable() {
    let base = std::path::PathBuf::from("target/test_tmp/telemetry-host-dir/.git");
    let _ = fs::remove_dir_all(base.parent().expect("parent"));
    fs::create_dir_all(base.join("refs/heads")).expect("create test git dir");
    let store = DiskRefStore::new(&base);
    let oid1 = Oid::from_bytes([0x33; 20]);
    let oid2 = Oid::from_bytes([0x44; 20]);
    store
        .update_ref("refs/heads/main", &oid1, None)
        .expect("write initial branch ref");
    let main_path = base.join("refs/heads/main");
    assert!(
        !fs::metadata(&main_path)
            .expect("metadata")
            .permissions()
            .readonly(),
        "ordinary branch ref must remain writable even when parent path contains 'telemetry'"
    );
    store
        .update_ref("refs/heads/main", &oid2, Some(&oid1))
        .expect("CAS update on ordinary branch ref");
    let _ = fs::remove_dir_all(base.parent().expect("parent"));
}

#[test]
fn rogue_heads_do_not_parse_as_system_trunk_and_cas_zero_guards_creation() {
    assert!(FractalRef::parse("refs/heads/rogue").is_none());
    assert!(FractalRef::parse("refs/heads/main").is_some());
    assert!(FractalRef::parse("refs/heads/master").is_some());
    assert!(FractalRef::parse("refs/heads/integration").is_some());
    assert!(FractalRef::parse("refs/fractal/cell/fractal-git/main").is_some());

    let base = std::path::PathBuf::from("target/test_tmp/refs-cas-zero-test/.git");
    let _ = fs::remove_dir_all(base.parent().expect("parent"));
    fs::create_dir_all(base.join("refs/heads")).expect("create test git dir");
    let store = DiskRefStore::new(&base);
    let oid1 = Oid::from_bytes([0x55; 20]);
    let oid2 = Oid::from_bytes([0x66; 20]);

    store
        .update_ref("refs/heads/side", &oid1, Some(&Oid::ZERO))
        .expect("creating non-existent ref with Oid::ZERO must succeed");
    let dup_err = store
        .update_ref("refs/heads/side", &oid2, Some(&Oid::ZERO))
        .expect_err("re-creating existing ref with Oid::ZERO must fail atomically");
    assert!(dup_err.to_string().contains("already exists"));

    assert!(store
        .delete_ref_cas("refs/heads/side", Some(&oid2))
        .is_err());
    assert!(store
        .delete_ref_cas("refs/heads/side", Some(&oid1))
        .expect("matching CAS delete must succeed"));
    assert!(store
        .delete_ref_cas(
            "refs/fractal/telemetry/commit/1111111111111111111111111111111111111111",
            None
        )
        .is_err());
    let _ = fs::remove_dir_all(base.parent().expect("parent"));
}
