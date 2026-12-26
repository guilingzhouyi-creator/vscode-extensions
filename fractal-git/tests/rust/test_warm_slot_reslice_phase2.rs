//! Integration Tests: Phase 2 L2 Warm Worktree Slot Ring & Incremental Diff Reslice
//! File Path: tests/rust/test_warm_slot_reslice_phase2.rs
//! Architecture Role: Validates `worktree remove --recycle`, sanitization of untracked
//!   secrets and dirty edits, warm-slot reuse on `worktree add`, in-place `worktree reslice`
//!   with NTFS hardlink Detach-on-Write isolation, and `doctor` / `gc --prune-cache` coverage.

use std::fs;
use std::path::Path;

use crate::cli_harness::{
    compliant_msg, provision_dev_repo, run_taxis, run_taxis_ok, scratch_scoped_dir,
};

fn write_text(root: &Path, rel: &str, body: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("mkdir parent");
    }
    fs::write(&full, body).expect("write file");
}

fn setup_multi_module_repo(tag: &str) -> (crate::cli_harness::ScratchDirGuard, std::path::PathBuf) {
    let guard = scratch_scoped_dir(tag, "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "WarmTester"]);
    run_taxis_ok(&repo, &["config", "user.email", "warm@taxis.local"]);

    write_text(&repo, "mod_a/a1.rs", "pub fn a1() -> u32 { 1 }\n");
    write_text(&repo, "mod_a/a2.rs", "pub fn a2() -> u32 { 2 }\n");
    write_text(&repo, "mod_b/b1.rs", "pub fn b1() -> u32 { 10 }\n");
    write_text(&repo, "mod_b/b2.rs", "pub fn b2() -> u32 { 20 }\n");
    run_taxis_ok(&repo, &["add", "."]);
    let msg1 = compliant_msg("feat(core): seed v1 modules", "a1");
    run_taxis_ok(&repo, &["commit", "-m", &msg1]);

    write_text(&repo, "mod_a/a1.rs", "pub fn a1() -> u32 { 101 }\n");
    run_taxis_ok(&repo, &["add", "mod_a/a1.rs"]);
    let msg2 = compliant_msg("feat(core): update a1 to v2", "a1");
    run_taxis_ok(&repo, &["commit", "-m", &msg2]);
    (guard, repo)
}

#[test]
fn worktree_remove_recycle_and_add_reuse_performs_incremental_diff_projection() {
    let (_guard, repo) = setup_multi_module_repo("phase2_recycle_reuse");

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt1", "--mode", "cow", "--scope", "mod_a", "--commit", "HEAD~1",
        ],
    );
    let rm_json = run_taxis_ok(&repo, &["--json", "worktree", "remove", "--recycle", "wt1"]);
    let rm_val: serde_json::Value = serde_json::from_str(&rm_json).expect("parse rm json");
    assert!(
        rm_val["recycled_slot_id"].as_u64().is_some(),
        "expected recycled_slot_id, got: {rm_json}"
    );
    assert!(repo.join(".taxis/cache/warm-slots/slots.txm").is_file());

    let add_json = run_taxis_ok(
        &repo,
        &[
            "--json", "worktree", "add", "wt2", "--mode", "cow", "--scope", "mod_a", "--commit",
            "HEAD",
        ],
    );
    let add_val: serde_json::Value = serde_json::from_str(&add_json).expect("parse add json");
    assert_eq!(add_val["warm_slot_hit"], serde_json::json!(true));
    let reslice = &add_val["reslice_stats"];
    assert!(reslice["noop_files"].as_u64().unwrap_or(0) >= 3);
    assert_eq!(reslice["diff_written"].as_u64(), Some(1));
    assert_eq!(
        fs::read_to_string(repo.join("wt2/mod_a/a1.rs")).expect("wt2 a1"),
        "pub fn a1() -> u32 { 101 }\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join("wt2/mod_b/b1.rs")).expect("wt2 b1"),
        "pub fn b1() -> u32 { 10 }\n"
    );

    run_taxis_ok(&repo, &["worktree", "remove", "--recycle", "wt2"]);
    let bypass_json = run_taxis_ok(
        &repo,
        &[
            "--json",
            "worktree",
            "add",
            "wt_bypass",
            "--no-warm-slot",
            "--mode",
            "cow",
            "--scope",
            "mod_a",
            "--commit",
            "HEAD",
        ],
    );
    let bypass_val: serde_json::Value = serde_json::from_str(&bypass_json).expect("bypass json");
    assert_eq!(bypass_val["warm_slot_hit"], serde_json::json!(false));
}

#[test]
fn warm_slot_recycle_sanitizes_untracked_secrets_and_dirty_edits() {
    let (_guard, repo) = setup_multi_module_repo("phase2_sanitize");

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_dirty", "--mode", "cow", "--scope", "mod_a", "--commit", "HEAD",
        ],
    );
    write_text(&repo, "wt_dirty/.env", "API_SECRET=should_not_leak\n");
    write_text(
        &repo,
        "wt_dirty/mod_a/a1.rs",
        "pub fn a1() -> u32 { 999 }\n",
    );

    let rm_json = run_taxis_ok(
        &repo,
        &[
            "--json",
            "worktree",
            "remove",
            "-f",
            "--recycle",
            "wt_dirty",
        ],
    );
    let rm_val: serde_json::Value = serde_json::from_str(&rm_json).expect("parse rm json");
    assert!(rm_val["recycled_slot_id"].as_u64().is_some());

    let add_json = run_taxis_ok(
        &repo,
        &[
            "--json", "worktree", "add", "wt_clean", "--mode", "cow", "--scope", "mod_a",
            "--commit", "HEAD",
        ],
    );
    let add_val: serde_json::Value = serde_json::from_str(&add_json).expect("parse add json");
    assert_eq!(add_val["warm_slot_hit"], serde_json::json!(true));
    assert!(!repo.join("wt_clean/.env").exists());
    assert_eq!(
        fs::read_to_string(repo.join("wt_clean/mod_a/a1.rs")).expect("clean baseline restored"),
        "pub fn a1() -> u32 { 101 }\n"
    );
}

#[test]
fn worktree_reslice_flips_scope_with_detach_on_write_and_doctor_gc_cover_slots() {
    let (_guard, repo) = setup_multi_module_repo("phase2_reslice");

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_flex", "--mode", "cow", "--scope", "mod_a", "--commit", "HEAD",
        ],
    );
    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_sib", "--mode", "cow", "--scope", "mod_a", "--commit", "HEAD",
        ],
    );

    let reslice_json = run_taxis_ok(
        &repo,
        &[
            "--json", "worktree", "reslice", "wt_flex", "--scope", "mod_b",
        ],
    );
    let reslice_val: serde_json::Value =
        serde_json::from_str(&reslice_json).expect("parse reslice");
    let stats = &reslice_val["reslice_stats"];
    assert!(stats["scope_flipped_to_writable"].as_u64().unwrap_or(0) >= 2);
    assert!(stats["scope_flipped_to_readonly"].as_u64().unwrap_or(0) >= 2);

    assert!(fs::metadata(repo.join("wt_flex/mod_a/a1.rs"))
        .expect("a1 meta")
        .permissions()
        .readonly());
    assert!(!fs::metadata(repo.join("wt_flex/mod_b/b1.rs"))
        .expect("b1 meta")
        .permissions()
        .readonly());

    // Mutate detached mod_b/b1.rs inside wt_flex and verify sibling wt_sib & CAS blob stay intact.
    write_text(&repo, "wt_flex/mod_b/b1.rs", "pub fn b1() -> u32 { 777 }\n");
    assert_eq!(
        fs::read_to_string(repo.join("wt_sib/mod_b/b1.rs")).expect("sibling untouched"),
        "pub fn b1() -> u32 { 10 }\n"
    );
    let b1_oid = run_taxis_ok(&repo, &["hash-object", "mod_b/b1.rs"]);
    let cas_b1 = repo
        .join(".taxis/cache/blobs")
        .join(&b1_oid[..2])
        .join(&b1_oid);
    assert_eq!(
        fs::read_to_string(&cas_b1).expect("cas untouched"),
        "pub fn b1() -> u32 { 10 }\n"
    );
    let dirty_reslice = run_taxis(
        &repo,
        &["worktree", "reslice", "wt_flex", "--scope", "mod_a"],
    );
    assert!(
        !dirty_reslice.status.success(),
        "dirty worktree reslice without -f must refuse"
    );

    // Also verify recycle -> doctor -> gc --prune-cache covers warm slot ring.
    run_taxis_ok(&repo, &["worktree", "remove", "--recycle", "wt_sib"]);
    let doctor_json = run_taxis_ok(&repo, &["--json", "doctor"]);
    let doctor_val: serde_json::Value = serde_json::from_str(&doctor_json).expect("doctor json");
    assert_eq!(doctor_val["healthy"], serde_json::json!(true));
    let findings = doctor_val["findings"].as_array().expect("findings");
    assert!(findings
        .iter()
        .any(|f| f["check"] == "warm slot ring" && f["status"] == "PASS"));

    let gc_json = run_taxis_ok(&repo, &["--json", "gc", "--prune-cache"]);
    let gc_val: serde_json::Value = serde_json::from_str(&gc_json).expect("gc json");
    assert!(gc_val["warm_slots_pruned"].as_u64().unwrap_or(0) >= 1);
}
