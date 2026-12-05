//! Module: taxis_cmd::daemon_runtime_tests — Resident Hot-State IPC Session Tests
//! File Path: src/bin/taxis_cmd/daemon_runtime_tests.rs
//! Architecture Role: Unit test suite verifying cache invalidation, SIEVE blob/preflight caching,
//!   header-injection rejection, and secret inspection on resident `DaemonHotSession` instances.
//! Dependencies & Triggers: Executed as `#[cfg(test)] mod tests` under `daemon_runtime.rs`.
//! Responsibilities: Exercise hot-session state refresh, ODB router reuse, and inline guards.
//! Exit Semantics & Design Rationale: Keeps test fixtures external to `daemon_runtime.rs` so
//!   production IPC runtime code stays compact and within the ELOC ceiling.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-IDX-001`: Lockless in-memory git index concurrency guard

use super::*;
use fg_core::constants::git::OBJ_BLOB;
use fg_native::sections::indx::IndexEntry as NativeIndexEntry;
use fg_native::{LayoutMode, RepoLayout};
use std::time::Duration;

fn init_dev_repo() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let layout = RepoLayout::dev(dir.path());
    layout.initialize().expect("init native repo");
    let taxis_dir = layout.repo_dir().to_path_buf();
    (dir, taxis_dir)
}

fn stage_entry(path: &str, content: Option<&str>, oid: Option<String>) -> IpcStageEntry {
    IpcStageEntry {
        path: path.to_owned(),
        mode: "100644".to_owned(),
        content: content.map(str::to_owned),
        oid,
    }
}

#[test]
fn refresh_from_disk_if_stale_picks_up_external_container_index_write() {
    let (_dir, taxis_dir) = init_dev_repo();
    let txc_path = fg_native::container_path(&taxis_dir);

    let blob_a = Oid::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("oid a");
    let blob_b = Oid::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").expect("oid b");
    RepoDocument::update_indx_atomic(&txc_path, |indx| {
        indx.upsert(NativeIndexEntry::new(
            "src/a.rs",
            FileMode::RegularFile,
            blob_a,
        ))
    })
    .expect("save indx 1");

    let session = DaemonHotSession::open(&taxis_dir);
    assert_eq!(session.entry_count(), 1);
    assert!(!session.refresh_from_disk_if_stale());

    std::thread::sleep(Duration::from_millis(25));
    RepoDocument::update_indx_atomic(&txc_path, |indx| {
        indx.upsert(NativeIndexEntry::new(
            "src/b.rs",
            FileMode::RegularFile,
            blob_b,
        ))
    })
    .expect("save indx 2");

    assert!(session.refresh_from_disk_if_stale());
    assert_eq!(session.entry_count(), 2);
    let core = session.core.read().expect("read");
    assert!(core.index_tree.contains_path("src/b.rs"));
    assert!(!taxis_dir.join("index").exists());
    let _ = LayoutMode::Dev;
}

#[test]
fn exec_commit_rejects_header_injection_and_enforces_guards() {
    let oid = Oid::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("oid");
    let ok = |n, e, tz| format_commit_payload(&oid, &[], "ok", (n, e, None, Some(tz))).is_ok();
    assert!(!ok("Evil\nRoot", "e@x", "+0000") && !ok("Agent", "a@x>", "+0000"));
    assert!(!ok("Agent", "a@x", "+0000\nbad") && ok("Agent", "a@x", "+0000"));
    let dir = tempfile::tempdir().expect("tempdir");
    let git_dir = dir.path().join(".git");
    let core = DaemonHotSession::open(&git_dir).core;
    let g = core.read().expect("read");
    let chk = |r, m| g.enforce_commit_guards(r, &[], m).is_ok();
    assert!(chk("refs/heads/main", "ok"));
    let p = fg_native::container_path(&git_dir);
    std::fs::create_dir_all(p.parent().expect("p")).expect("mkdir");
    std::fs::write(&p, b"stub").expect("txc");
    assert!(!chk("refs/heads/main", "feat: ok"));
}

#[test]
fn hot_session_reuses_odb_router_when_pack_sig_is_unchanged() {
    let (_dir, taxis_dir) = init_dev_repo();
    let mut session = DaemonHotSession::open(&taxis_dir);
    let initial_ptr = session.odb_router_ptr().expect("odb router present");

    let ping = session.execute(&IpcMessage::Ping { timestamp_ms: 1 });
    assert!(ping.ok);
    let stage = session.execute(&IpcMessage::Stage {
        entries: vec![stage_entry("src/ok.rs", Some("pub fn ok() {}\n"), None)],
    });
    assert!(stage.ok);
    assert_eq!(session.odb_router_ptr(), Some(initial_ptr));
}

#[test]
fn hot_caches_sieve_blob_ring_hits_on_repeated_oid_reads() {
    let (_dir, taxis_dir) = init_dev_repo();
    let odb = LooseOdb::new(&taxis_dir);
    let blob_oid = odb
        .write_object(OBJ_BLOB, b"pub fn cached_fast() -> u8 { 7 }\n")
        .expect("write blob");

    let session = DaemonHotSession::open(&taxis_dir);
    let read_blob = || {
        let core = session.core.read().expect("read");
        read_daemon_object_payload(core.odb_router.as_deref(), &core.hot_caches, &blob_oid)
            .expect("read blob")
    };
    assert_eq!(read_blob(), read_blob());
    let stats = session.hot_cache_stats().expect("stats");
    assert!(stats.blobs.entries == 1 && stats.blobs.misses >= 1 && stats.blobs.hits >= 1);
}

#[test]
fn hot_caches_record_real_blob_and_commit_tree_hits_and_clear_on_refresh() {
    let (_dir, taxis_dir) = init_dev_repo();
    let mut session = DaemonHotSession::open(&taxis_dir);

    // Seed an initial commit with one tracked file on refs/heads/dev-cache so HEAD tree exists.
    let initial_commit = session.execute(&IpcMessage::Commit {
        target_ref: "refs/heads/dev-cache".to_owned(),
        parent_oids: Vec::new(),
        entries: vec![stage_entry(
            "src/base.rs",
            Some("pub fn base() -> u32 { 1 }\n"),
            None,
        )],
        message: "feat(cache): seed initial tree".to_owned(),
        author_name: "Agent".to_owned(),
        author_email: "agent@example.com".to_owned(),
        timestamp_sec: Some(1_700_000_000),
        tz_offset: Some("+0000".to_owned()),
    });
    assert!(
        initial_commit.ok,
        "initial commit failed: {}",
        initial_commit.detail
    );

    // Stage a second file into cached_indx without advancing refs/heads/dev-cache so
    // collect_guard_payloads reads both the committed HEAD tree (preflight cache) and the
    // newly staged blob (blobs cache).
    let stage = session.execute(&IpcMessage::Stage {
        entries: vec![stage_entry(
            "src/extra.rs",
            Some("pub fn extra() -> u32 { 2 }\n"),
            None,
        )],
    });
    assert!(stage.ok, "stage failed: {}", stage.detail);

    {
        let core = session.core.read().expect("read");
        for pass in 0..2 {
            let collected = core
                .collect_guard_payloads("refs/heads/dev-cache", &[])
                .expect("guard payload collection");
            assert_eq!(collected.len(), 1, "pass {pass}");
            assert_eq!(collected[0].path, "src/extra.rs");
        }
    }

    let stats = session.hot_cache_stats().expect("stats");
    assert!(
        stats.blobs.entries >= 1 && stats.blobs.hits >= 1,
        "blobs={:?}",
        stats.blobs
    );
    assert!(
        stats.preflight.entries == 1
            && stats.preflight.hits >= 1
            && stats.preflight.current_bytes > 0,
        "preflight={:?}",
        stats.preflight
    );

    {
        let core = session.core.read().expect("read");
        core.hot_caches.clear_on_pack_refresh();
    }
    let after_clear = session.hot_cache_stats().expect("stats after clear");
    assert_eq!(after_clear.preflight.entries, 0);
    assert_eq!(after_clear.preflight.current_bytes, 0);
    assert!(after_clear.blobs.entries >= 1);
}

#[test]
fn commit_guards_inspect_oid_when_both_oid_and_content_are_supplied() {
    let (_dir, taxis_dir) = init_dev_repo();
    let odb = LooseOdb::without_cache(&taxis_dir);
    let secret_payload = format!("const KEY: &str = \"{}{}\";\n", "AK", "IAIOSFODNN7QWER1234");
    let secret_oid = odb
        .write_object(OBJ_BLOB, secret_payload.as_bytes())
        .expect("write secret blob");

    let session = DaemonHotSession::open(&taxis_dir);
    let core = session.core.read().expect("read");
    let dual_entry = vec![stage_entry(
        "src/config.rs",
        Some("pub fn benign() {}\n"),
        Some(secret_oid.to_hex()),
    )];

    let collected = core
        .collect_guard_payloads("refs/heads/dev-guard", &dual_entry)
        .expect("collect guard payloads");
    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].bytes.as_ref(), secret_payload.as_bytes());

    let err = core
        .enforce_commit_guards(
            "refs/heads/dev-guard",
            &dual_entry,
            "feat(guard): test dual oid and content",
        )
        .expect_err("secret-bearing oid must be rejected even with benign inline content");
    assert!(
        matches!(err, FractalError::GateRejection { .. }),
        "expected GateRejection, got {err:?}"
    );
}

#[test]
fn query_graph_tracks_hits_across_repeated_status_queries() {
    let (_dir, taxis_dir) = init_dev_repo();
    let session = DaemonHotSession::open(&taxis_dir);
    let _ = session.execute_concurrent(&IpcMessage::Status { scope_prefix: None });
    let _ = session.execute_concurrent(&IpcMessage::Status { scope_prefix: None });
    let _ = session.execute_concurrent(&IpcMessage::Status { scope_prefix: None });
    let stats = session.hot_cache_stats().expect("stats");
    assert_eq!(stats.query_graph.recomputations, 1);
    assert!(
        stats.query_graph.hits >= 2,
        "expected >=2 Salsa revision hits, got {:?}",
        stats.query_graph
    );
}
