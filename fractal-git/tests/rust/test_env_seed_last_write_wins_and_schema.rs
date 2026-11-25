//! Integration Tests: Orthogonal EnvSeedLayer, Policy-Gated LWW & Call Schema
//! File Path: tests/rust/test_env_seed_last_write_wins_and_schema.rs
//! Architecture Role: Validates SM3-keyed env seed creation/mounting, tracked-path collision refusal,
//!   worktree removal payload preservation, `.taxis-lww` source guards, and `taxis schema --calls`.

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

fn setup_repo(tag: &str) -> (crate::cli_harness::ScratchDirGuard, std::path::PathBuf) {
    let guard = scratch_scoped_dir(tag, "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "SeedLwwTester"]);
    run_taxis_ok(&repo, &["config", "user.email", "seedlww@taxis.local"]);
    write_text(&repo, "src/lib.rs", "pub fn alpha() -> u32 { 1 }\n");
    write_text(&repo, "notes/status.md", "baseline note\n");
    write_text(&repo, "package-lock.json", "{\"lockfileVersion\":3}\n");
    write_text(&repo, ".taxis-lww", "notes/*.md\nsrc/*.rs\n");
    run_taxis_ok(&repo, &["add", "."]);
    let msg = compliant_msg("feat(core): seed lww and package fixture", "alpha");
    run_taxis_ok(&repo, &["commit", "-m", &msg]);
    run_taxis_ok(
        &repo,
        &[
            "checkout",
            "-b",
            "feat/base",
            "refs/fractal/cell/cell-default/main",
        ],
    );
    (guard, repo)
}

#[test]
fn env_seed_create_mount_worktree_flag_and_tracked_collision_refusal() {
    let (guard, repo) = setup_repo("env_seed_cli");
    let seed_src = guard.path().join("seed_modules");
    write_text(&seed_src, "pkg-demo/index.js", "module.exports = 77;\n");

    let create_json = run_taxis_ok(
        &repo,
        &[
            "--json",
            "seed",
            "create",
            "--kind",
            "node",
            "--lockfile",
            repo.join("package-lock.json").to_str().expect("lock path"),
            "--from",
            seed_src.to_str().expect("seed src path"),
            "--mount-path",
            "node_modules",
        ],
    );
    let created: serde_json::Value = serde_json::from_str(&create_json).expect("seed create json");
    let seed_id = created["seed_id"]
        .as_str()
        .expect("seed_id field")
        .to_owned();

    let list_json = run_taxis_ok(&repo, &["--json", "seed", "list"]);
    assert!(list_json.contains(&seed_id));

    let wt_json = run_taxis_ok(
        &repo,
        &[
            "--json",
            "worktree",
            "add",
            "wt-seed",
            "--mode",
            "cow",
            "--seed-mount",
            &seed_id,
        ],
    );
    assert!(wt_json.contains(&seed_id));
    assert_eq!(
        fs::read_to_string(repo.join("wt-seed/node_modules/pkg-demo/index.js"))
            .expect("read mounted seed"),
        "module.exports = 77;\n"
    );

    let collision = run_taxis(
        &repo,
        &[
            "seed",
            "mount",
            &seed_id,
            "--worktree",
            repo.to_str().expect("repo path"),
            "--mount-path",
            "src",
        ],
    );
    assert!(
        !collision.status.success(),
        "mounting seed onto tracked prefix must fail closed"
    );

    run_taxis_ok(&repo, &["worktree", "remove", "-f", "wt-seed"]);
    assert!(!repo.join("wt-seed").exists());
    let canonical_payload = repo
        .join(".taxis/cache/env-seeds/payloads")
        .join(&seed_id)
        .join("pkg-demo/index.js");
    assert_eq!(
        fs::read_to_string(&canonical_payload).expect("canonical seed payload intact"),
        "module.exports = 77;\n"
    );

    let doctor_json = run_taxis_ok(&repo, &["--json", "doctor"]);
    let doctor_parsed: serde_json::Value = serde_json::from_str(&doctor_json).expect("doctor json");
    assert_eq!(doctor_parsed["healthy"], serde_json::json!(true));
    let findings = doctor_parsed["findings"].as_array().expect("findings");
    assert!(findings
        .iter()
        .any(|entry| entry["check"] == "env seed store" && entry["status"] == "PASS"));

    let gc_json = run_taxis_ok(&repo, &["--json", "gc", "--prune-cache"]);
    let gc_parsed: serde_json::Value = serde_json::from_str(&gc_json).expect("gc json");
    assert!(gc_parsed["env_seeds_pruned"].as_u64().unwrap_or(0) >= 1);
}

#[test]
fn policy_gated_lww_allows_non_source_and_refuses_source_code() {
    let (_guard, repo) = setup_repo("lww_policy_guard");
    run_taxis_ok(&repo, &["config", "merge.allowlww", "true"]);

    run_taxis_ok(&repo, &["checkout", "-b", "feat/doc-theirs"]);
    write_text(&repo, "notes/status.md", "branch doc update\n");
    run_taxis_ok(&repo, &["add", "notes/status.md"]);
    let doc_msg_theirs = compliant_msg("docs(core): update status note", "notes/status.md");
    run_taxis_ok(&repo, &["commit", "-m", &doc_msg_theirs]);

    run_taxis_ok(&repo, &["switch", "feat/base"]);
    write_text(&repo, "notes/status.md", "main doc update\n");
    run_taxis_ok(&repo, &["add", "notes/status.md"]);
    let doc_msg_ours = compliant_msg("docs(core): main status note", "notes/status.md");
    run_taxis_ok(&repo, &["commit", "-m", &doc_msg_ours]);

    let merge_doc_msg = compliant_msg("feat(core): merge doc via lww", "notes/status.md");
    run_taxis_ok(&repo, &["merge", "feat/doc-theirs", "-m", &merge_doc_msg]);
    let merged_doc = fs::read_to_string(repo.join("notes/status.md")).expect("merged doc");
    assert!(!merged_doc.contains(&"=".repeat(7)));

    run_taxis_ok(&repo, &["checkout", "-b", "feat/src-theirs"]);
    write_text(&repo, "src/lib.rs", "pub fn alpha() -> u32 { 2 }\n");
    run_taxis_ok(&repo, &["add", "src/lib.rs"]);
    let src_msg_theirs = compliant_msg("feat(core): branch alpha edit", "alpha");
    run_taxis_ok(&repo, &["commit", "-m", &src_msg_theirs]);

    run_taxis_ok(&repo, &["switch", "feat/base"]);
    write_text(&repo, "src/lib.rs", "pub fn alpha() -> u32 { 3 }\n");
    run_taxis_ok(&repo, &["add", "src/lib.rs"]);
    let src_msg_ours = compliant_msg("feat(core): main alpha edit", "alpha");
    run_taxis_ok(&repo, &["commit", "-m", &src_msg_ours]);

    let src_merge = run_taxis(&repo, &["merge", "feat/src-theirs"]);
    assert!(
        !src_merge.status.success(),
        "SourceCode conflict must never auto-resolve via .taxis-lww"
    );
}

#[test]
fn schema_calls_json_matches_registered_commands() {
    let guard = scratch_scoped_dir("schema_calls", "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");

    let all_json = run_taxis_ok(&repo, &["--json", "schema", "--calls"]);
    let parsed: serde_json::Value = serde_json::from_str(&all_json).expect("schema calls json");
    assert_eq!(parsed["ok"], serde_json::json!(true));
    assert_eq!(parsed["surface"], serde_json::json!("cli-only-stub"));
    let expected_commands = if cfg!(feature = "bench") { 104 } else { 103 };
    assert_eq!(
        parsed["total_commands"],
        serde_json::json!(expected_commands)
    );
    let codes = parsed["refusal_codes"].as_array().expect("refusal_codes");
    assert!(codes
        .iter()
        .any(|entry| entry["wire_name"] == "ephemeral_merge_blocked"));
    assert!(codes
        .iter()
        .any(|entry| entry["wire_name"] == "lww_source_code_blocked"));

    let vfs_json = run_taxis_ok(&repo, &["--json", "schema", "--calls", "--group", "vfs"]);
    let vfs_parsed: serde_json::Value = serde_json::from_str(&vfs_json).expect("vfs group json");
    assert_eq!(vfs_parsed["contracts"].as_array().map(Vec::len), Some(1));

    let bad_group = run_taxis(&repo, &["schema", "--calls", "--group", "nonexistent"]);
    assert!(!bad_group.status.success());
}
