//! Integration Tests: Ephemeral Overlay (`taxis vfs`) & MCTS Checkpoints (`taxis checkpoint`)
//! File Path: tests/rust/test_overlay_and_checkpoints.rs
//! Architecture Role: Exercises off-disk VFS overlay mutations, scope jail enforcement, incremental
//!   flush, ephemeral MCTS save/fork/rewind isolation, merge refusal, and Ring 0 promote gates.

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

fn setup_dev_repo(tag: &str) -> (crate::cli_harness::ScratchDirGuard, std::path::PathBuf) {
    let guard = scratch_scoped_dir(tag, "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "OverlayTester"]);
    run_taxis_ok(&repo, &["config", "user.email", "overlay@taxis.local"]);
    write_text(&repo, "src/lib.rs", "pub fn version() -> u32 { 1 }\n");
    run_taxis_ok(&repo, &["add", "."]);
    let msg = compliant_msg("feat(core): seed baseline source", "version");
    run_taxis_ok(&repo, &["commit", "-m", &msg]);
    run_taxis_ok(
        &repo,
        &[
            "checkout",
            "-b",
            "feat/trial",
            "refs/fractal/cell/cell-default/main",
        ],
    );
    (guard, repo)
}

#[test]
fn vfs_overlay_lifecycle_scope_jail_and_flush() {
    let (_guard, repo) = setup_dev_repo("vfs_lifecycle");

    run_taxis_ok(
        &repo,
        &[
            "vfs",
            "write",
            "src/draft.rs",
            "--content",
            "pub fn draft() -> u32 { 7 }\n",
            "--session",
            "s1",
        ],
    );
    assert!(
        !repo.join("src/draft.rs").exists(),
        "VFS overlay writes must stay off-disk until flush"
    );

    let bad_escape = run_taxis(
        &repo,
        &[
            "vfs",
            "write",
            "../escape.rs",
            "--content",
            "bad",
            "--session",
            "s1",
        ],
    );
    assert!(!bad_escape.status.success());

    let bad_meta = run_taxis(
        &repo,
        &[
            "vfs",
            "write",
            ".taxis/repo.txc",
            "--content",
            "bad",
            "--session",
            "s1",
        ],
    );
    assert!(!bad_meta.status.success());

    let out_of_scope = run_taxis(
        &repo,
        &[
            "vfs",
            "write",
            "outside/blocked.rs",
            "--content",
            "bad",
            "--scope",
            "src",
            "--session",
            "s1",
        ],
    );
    assert!(!out_of_scope.status.success());

    run_taxis_ok(
        &repo,
        &[
            "vfs",
            "edit",
            "src/draft.rs",
            "--find",
            "7",
            "--replace",
            "42",
            "--session",
            "s1",
        ],
    );
    let read_json = run_taxis_ok(
        &repo,
        &["--json", "vfs", "read", "src/draft.rs", "--session", "s1"],
    );
    let read_parsed: serde_json::Value = serde_json::from_str(&read_json).expect("read json");
    assert_eq!(
        read_parsed["content"],
        serde_json::json!("pub fn draft() -> u32 { 42 }\n")
    );

    let list_json = run_taxis_ok(&repo, &["--json", "vfs", "list", "--session", "s1"]);
    assert!(list_json.contains("src/draft.rs"));

    let stat_json = run_taxis_ok(
        &repo,
        &["--json", "vfs", "stat", "src/draft.rs", "--session", "s1"],
    );
    let stat_parsed: serde_json::Value = serde_json::from_str(&stat_json).expect("stat json");
    assert_eq!(stat_parsed["source"], serde_json::json!("overlay"));

    let diff_json = run_taxis_ok(&repo, &["--json", "vfs", "diff", "--session", "s1"]);
    assert!(diff_json.contains("src/draft.rs"));

    let flush_json = run_taxis_ok(
        &repo,
        &["--json", "vfs", "flush", "--session", "s1", "--clear"],
    );
    let flush_parsed: serde_json::Value = serde_json::from_str(&flush_json).expect("flush json");
    assert_eq!(flush_parsed["cleared"], serde_json::json!(true));
    assert_eq!(
        fs::read_to_string(repo.join("src/draft.rs")).expect("flushed file"),
        "pub fn draft() -> u32 { 42 }\n"
    );

    let clear_out = run_taxis_ok(&repo, &["--json", "vfs", "clear", "--session", "s1"]);
    let clear_parsed: serde_json::Value = serde_json::from_str(&clear_out).expect("clear json");
    assert_eq!(clear_parsed["cleared"], serde_json::json!(false));

    let doctor_json = run_taxis_ok(&repo, &["--json", "doctor"]);
    let doctor_parsed: serde_json::Value = serde_json::from_str(&doctor_json).expect("doctor json");
    assert_eq!(doctor_parsed["healthy"], serde_json::json!(true));
    let findings = doctor_parsed["findings"].as_array().expect("findings");
    assert!(findings
        .iter()
        .any(|entry| entry["check"] == "ephemeral overlays" && entry["status"] == "PASS"));
}

const TRIAL_SRC: &str = "/// Validated trial implementation.\npub fn version() -> u32 {\n    let major = 2;\n    let minor = 0;\n    let patch = 1;\n    major + minor + patch\n}\n";

#[test]
fn checkpoint_mcts_save_fork_rewind_and_ring0_promote_gates() {
    let (_guard, repo) = setup_dev_repo("ckpt_mcts_gates");

    write_text(&repo, "src/lib.rs", TRIAL_SRC);
    let save_json = run_taxis_ok(&repo, &["--json", "checkpoint", "save", "--id", "try-a"]);
    let save_parsed: serde_json::Value = serde_json::from_str(&save_json).expect("save json");
    let ephem_ref = save_parsed["ref_name"]
        .as_str()
        .expect("checkpoint ref_name")
        .to_owned();
    assert!(ephem_ref.starts_with("refs/fractal/ephemeral/"));

    run_taxis_ok(&repo, &["checkpoint", "fork", "try-a", "--to", "try-b"]);
    let list_json = run_taxis_ok(&repo, &["--json", "checkpoint", "list"]);
    assert!(list_json.contains("try-a"));
    assert!(list_json.contains("try-b"));

    let diff_json = run_taxis_ok(&repo, &["--json", "checkpoint", "diff", "try-a", "try-b"]);
    let diff_parsed: serde_json::Value = serde_json::from_str(&diff_json).expect("diff json");
    assert_eq!(diff_parsed["modified"], serde_json::json!([]));

    write_text(&repo, "src/lib.rs", "pub fn version() -> u32 { 999 }\n");
    run_taxis_ok(&repo, &["checkpoint", "rewind", "try-a"]);
    assert_eq!(
        fs::read_to_string(repo.join("src/lib.rs")).expect("rewound file"),
        TRIAL_SRC
    );

    let direct_merge = run_taxis(&repo, &["merge", &ephem_ref]);
    assert!(
        !direct_merge.status.success(),
        "direct merge of ephemeral checkpoint ref must be refused"
    );

    let bad_msg_promote = run_taxis(&repo, &["checkpoint", "promote", "try-a", "-m", "bad msg"]);
    assert!(
        !bad_msg_promote.status.success(),
        "checkpoint promote must enforce Ring 0 CommitMessageGuard"
    );
    let bad_msg_err = String::from_utf8_lossy(&bad_msg_promote.stderr);
    assert!(
        bad_msg_err.contains("rejected") || bad_msg_err.contains("COMMIT_GOVERNANCE_FAIL"),
        "expected commit governance rejection, got: {bad_msg_err}"
    );

    let synthetic_marker = format!(
        "/// Bad trial implementation.\npub fn broken() -> u32 {{\n    let left = 1;\n    let right = 2;\n    left + right\n}}\n{} HEAD\nours\n",
        "<".repeat(7)
    );
    write_text(&repo, "src/lib.rs", &synthetic_marker);
    run_taxis_ok(&repo, &["--json", "checkpoint", "save", "--id", "try-bad"]);
    let gate_msg = compliant_msg("feat(core): reject conflict marker", "broken");
    let bad_snapshot_promote = run_taxis(
        &repo,
        &["checkpoint", "promote", "try-bad", "-m", &gate_msg],
    );
    assert!(
        !bad_snapshot_promote.status.success(),
        "checkpoint promote must enforce Ring 0 snapshot audit"
    );
    let bad_audit_err = String::from_utf8_lossy(&bad_snapshot_promote.stderr);
    assert!(
        bad_audit_err.contains("snapshot audit") || bad_audit_err.contains("FGT-GAT-001"),
        "expected snapshot audit rejection, got: {bad_audit_err}"
    );

    run_taxis_ok(&repo, &["checkpoint", "rewind", "try-a"]);
    let clean_msg = compliant_msg("feat(core): promote validated trial v2", "version");
    let ok_json = run_taxis_ok(
        &repo,
        &["--json", "checkpoint", "promote", "try-a", "-m", &clean_msg],
    );
    let ok_parsed: serde_json::Value = serde_json::from_str(&ok_json).expect("promote json");
    assert_eq!(
        ok_parsed["operation"],
        serde_json::json!("checkpoint_promote")
    );
    assert_eq!(
        fs::read_to_string(repo.join("src/lib.rs")).expect("promoted worktree file"),
        TRIAL_SRC
    );
}
