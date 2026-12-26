//! Integration Tests: Phase 0 (`restore --staged`) & Phase 1 (L1 SIEVE-CAS Ring Cache)
//! File Path: tests/rust/test_ring_cache_phase1.rs
//! Architecture Role: Verifies that `taxis restore --staged` invalidates index stat cache,
//!   that ODB worktree materialization populates and reuses `<common_dir>/cache/blobs`,
//!   that NTFS/POSIX writable copies never pollute cached blobs or sibling read-only ghosts,
//!   and that `taxis doctor` / `taxis gc --prune-cache` maintain cache hygiene.

use std::fs;
use std::path::Path;

use crate::cli_harness::{
    compliant_msg, provision_dev_repo, run_taxis, run_taxis_ok, scratch_scoped_dir,
};

fn write_text(root: &Path, rel: &str, body: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(&full, body).expect("write file");
}

#[test]
fn restore_staged_invalidates_stat_cache_so_status_reports_unstaged_modifications() {
    let guard = scratch_scoped_dir("phase0_restore_stat", "repo");
    let repo = guard.path().join("workspace");
    fs::create_dir_all(&repo).expect("mkdir repo");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "Stat Tester"]);
    run_taxis_ok(&repo, &["config", "user.email", "stat@taxis.local"]);

    write_text(&repo, "alpha.txt", "baseline version one\n");
    run_taxis_ok(&repo, &["add", "alpha.txt"]);
    let msg = compliant_msg("feat(core): add alpha baseline", "alpha.txt");
    run_taxis_ok(&repo, &["commit", "-m", &msg]);

    write_text(&repo, "alpha.txt", "modified dirty worktree content\n");
    run_taxis_ok(&repo, &["add", "alpha.txt"]);
    let staged_status = run_taxis_ok(&repo, &["status", "--short"]);
    assert!(
        staged_status.contains("M  alpha.txt"),
        "expected staged modification before restore, got:\n{staged_status}"
    );

    run_taxis_ok(&repo, &["restore", "--staged", "alpha.txt"]);
    let status_out = run_taxis(&repo, &["status", "--short"]);
    assert!(status_out.status.success(), "status must succeed");
    let after_restore = String::from_utf8_lossy(&status_out.stdout);
    assert!(
        after_restore.contains(" M alpha.txt"),
        "restore --staged MUST invalidate stat cache so unstaged modification remains visible, got:\n{after_restore}"
    );
    assert!(
        !after_restore.contains("M  alpha.txt"),
        "alpha.txt must no longer be staged after restore --staged, got:\n{after_restore}"
    );
}

#[test]
fn worktree_odb_materialization_populates_and_isolates_sieve_cas_pool() {
    let guard = scratch_scoped_dir("phase1_cas_pool", "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir repo");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "Pool Tester"]);
    run_taxis_ok(&repo, &["config", "user.email", "pool@taxis.local"]);

    write_text(&repo, "mod_a/hot.rs", "pub fn hot() -> u32 { 42 }\n");
    write_text(&repo, "mod_b/ghost.rs", "pub fn ghost() -> u32 { 7 }\n");
    run_taxis_ok(&repo, &["add", "."]);
    let msg = compliant_msg("feat(core): seed modules for cas cache", "hot");
    run_taxis_ok(&repo, &["commit", "-m", &msg]);

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_one", "--mode", "cow", "--scope", "mod_a", "--commit", "HEAD",
        ],
    );
    let ring_idx = repo
        .join(".taxis")
        .join("cache")
        .join("blobs")
        .join("ring-index.txm");
    assert!(
        ring_idx.is_file(),
        "expected L1 ring-index.txm at {}",
        ring_idx.display()
    );

    let hot_oid = run_taxis_ok(&repo, &["hash-object", "mod_a/hot.rs"]);
    let cached_hot = repo
        .join(".taxis")
        .join("cache")
        .join("blobs")
        .join(&hot_oid[..2])
        .join(&hot_oid);
    assert!(
        cached_hot.is_file(),
        "expected cached blob at {}",
        cached_hot.display()
    );

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_two", "--mode", "cow", "--scope", "mod_a", "--commit", "HEAD",
        ],
    );
    let wt1_hot = repo.join("wt_one/mod_a/hot.rs");
    let wt2_hot = repo.join("wt_two/mod_a/hot.rs");
    let wt1_ghost = repo.join("wt_one/mod_b/ghost.rs");
    let wt2_ghost = repo.join("wt_two/mod_b/ghost.rs");

    assert_eq!(
        fs::read_to_string(&wt1_hot).expect("wt1 hot"),
        "pub fn hot() -> u32 { 42 }\n"
    );
    assert_eq!(
        fs::read_to_string(&wt2_hot).expect("wt2 hot"),
        "pub fn hot() -> u32 { 42 }\n"
    );
    assert!(
        fs::metadata(&wt1_ghost)
            .expect("ghost1 meta")
            .permissions()
            .readonly(),
        "out-of-scope ghost file must be read-only"
    );
    assert!(
        fs::metadata(&wt2_ghost)
            .expect("ghost2 meta")
            .permissions()
            .readonly(),
        "out-of-scope ghost file must be read-only"
    );

    fs::write(&wt1_hot, "pub fn hot() -> u32 { 999 }\n").expect("mutate wt1 hot");
    assert_eq!(
        fs::read_to_string(&wt2_hot).expect("wt2 hot untouched"),
        "pub fn hot() -> u32 { 42 }\n"
    );
    assert_eq!(
        fs::read_to_string(&cached_hot).expect("cas hot untouched"),
        "pub fn hot() -> u32 { 42 }\n"
    );
}

#[test]
fn doctor_reports_materialized_cache_and_gc_prune_cache_reclaims_it() {
    let guard = scratch_scoped_dir("phase1_doctor_gc", "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir repo");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "Hygiene Tester"]);
    run_taxis_ok(&repo, &["config", "user.email", "hygiene@taxis.local"]);

    write_text(&repo, "src/lib.rs", "pub fn ok() -> bool { true }\n");
    run_taxis_ok(&repo, &["add", "."]);
    let msg = compliant_msg("feat(core): add lib", "ok");
    run_taxis_ok(&repo, &["commit", "-m", &msg]);

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_cache", "--mode", "sparse", "--scope", "src", "--commit", "HEAD",
        ],
    );

    let doctor_json = run_taxis_ok(&repo, &["--json", "doctor"]);
    let doctor_val: serde_json::Value =
        serde_json::from_str(&doctor_json).expect("parse doctor json");
    assert_eq!(doctor_val["healthy"], serde_json::json!(true));
    let findings = doctor_val["findings"].as_array().expect("findings array");
    let cache_finding = findings
        .iter()
        .find(|f| f["check"] == "materialized cache")
        .expect("materialized cache check present");
    assert_eq!(cache_finding["status"], serde_json::json!("PASS"));

    let gc_json = run_taxis_ok(&repo, &["--json", "gc", "--prune-cache"]);
    let gc_val: serde_json::Value = serde_json::from_str(&gc_json).expect("parse gc json");
    assert!(
        gc_val["cache_pruned_entries"].as_u64().unwrap_or(0) >= 1,
        "expected gc --prune-cache to prune cached blobs, got: {gc_json}"
    );
    assert!(
        !repo.join(".taxis/cache/blobs/ring-index.txm").exists(),
        "ring-index.txm must be removed after --prune-cache"
    );
}
