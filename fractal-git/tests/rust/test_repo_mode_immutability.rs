//! Integration Tests: Immutable Repository Mode (`normal` vs `strict`)
//! File Path: tests/rust/test_repo_mode_immutability.rs
//! Architecture Role: Verifies that repository mode is chosen strictly at `taxis init`,
//!   cannot be switched at runtime through CLI or `fg-native`, and cleanly isolates `normal`
//!   Git-equivalent workflows from `strict`-only governance and Agent-OS capabilities.

use std::fs;

use fg_core::models::RepoMode;
use fg_native::{MetaSection, NativeError, RepoDocument, SectionPatch};

use crate::cli_harness::{run_taxis, run_taxis_ok, scratch_scoped_dir};

#[test]
fn normal_mode_init_runs_git_equivalent_workflow_and_passes_doctor() {
    let dir = scratch_scoped_dir("repo-mode", "normal-lifecycle");
    let repo = dir.path();

    let init_json_raw = run_taxis_ok(repo, &["--json", "init", "--normal"]);
    let init_json: serde_json::Value =
        serde_json::from_str(&init_json_raw).expect("parse init json");
    assert_eq!(init_json["repo_mode"], "normal");
    assert_eq!(init_json["repo_mode_immutable"], true);
    assert!(
        !repo.join(".taxis/.taxis-policy.txp").exists(),
        "normal mode must not create strict policy vault"
    );

    fs::write(repo.join("hello.txt"), "hello world\n").expect("write hello.txt");
    run_taxis_ok(repo, &["add", "hello.txt"]);
    // Arbitrary casual commit message is accepted in normal Git-equivalent mode without [Why]/[Verification].
    run_taxis_ok(repo, &["commit", "-m", "initial commit"]);

    let log_out = run_taxis_ok(repo, &["log", "--oneline"]);
    assert!(log_out.contains("initial commit"), "log output: {log_out}");

    // Arbitrary Git branch names & normal worktrees work without 5-tier strict grammar.
    run_taxis_ok(repo, &["branch", "wip/quick-test"]);
    run_taxis_ok(repo, &["checkout", "wip/quick-test"]);
    fs::write(repo.join("hello.txt"), "branch edit\n").expect("update hello.txt");
    run_taxis_ok(repo, &["add", "hello.txt"]);
    run_taxis_ok(repo, &["commit", "-m", "branch tweak"]);

    run_taxis_ok(repo, &["checkout", "main"]);
    run_taxis_ok(repo, &["merge", "wip/quick-test"]);
    assert_eq!(
        fs::read_to_string(repo.join("hello.txt")).expect("read merged file"),
        "branch edit\n"
    );

    let doc_json_raw = run_taxis_ok(repo, &["--json", "doctor"]);
    let doc_json: serde_json::Value =
        serde_json::from_str(&doc_json_raw).expect("parse doctor json");
    assert_eq!(doc_json["healthy"], true, "doctor output: {doc_json}");

    run_taxis_ok(repo, &["fsck"]);
}

#[test]
fn normal_mode_refuses_strict_only_commands_and_runtime_mode_switch() {
    let dir = scratch_scoped_dir("repo-mode", "normal-refusals");
    let repo = dir.path();

    // Conflicting init flags must fail immediately.
    let conflict = run_taxis(repo, &["init", "--normal", "--strict"]);
    assert!(!conflict.status.success());
    let lock_bad = run_taxis(repo, &["init", "--normal", "--lock-policy"]);
    assert!(!lock_bad.status.success());

    run_taxis_ok(repo, &["init", "--mode", "normal"]);

    // Opt-in policy inspection works in normal mode without requiring a sealed vault.
    let policy_status_raw = run_taxis_ok(repo, &["--json", "policy", "status"]);
    let policy_status: serde_json::Value =
        serde_json::from_str(&policy_status_raw).expect("parse normal policy status json");
    assert_eq!(policy_status["health"], "uninitialized_external");

    // Every strict-only fractal governance command still fails closed on a normal repository.
    for cmd_args in [
        &["audit", "status"][..],
        &["vfs", "sessions"][..],
        &["blackboard", "list"][..],
        &["promotion", "status"][..],
        &["quarantine", "list"][..],
        &["checkpoint", "list"][..],
        &["seed", "list"][..],
        &["undo"][..],
        &["operation"][..],
        &["verify"][..],
        &["gate-slice"][..],
        &["worktree", "reslice", "wt1"][..],
        &["branch", "--cascade", "slug"][..],
    ] {
        let out = run_taxis(repo, cmd_args);
        assert!(
            !out.status.success(),
            "command {:?} must be refused in normal mode",
            cmd_args
        );
    }

    // Switching mode via config is rejected.
    for key in [
        "core.repomode",
        "core.repo-mode",
        "taxis.mode",
        "taxis.repomode",
    ] {
        let cfg_out = run_taxis(repo, &["config", key, "strict"]);
        assert!(
            !cfg_out.status.success(),
            "config {key} must be immutable after init"
        );
    }
}

#[test]
fn strict_mode_is_default_and_native_container_blocks_mode_mutation() {
    let dir = scratch_scoped_dir("repo-mode", "strict-immutable");
    let repo = dir.path();

    let init_json_raw = run_taxis_ok(repo, &["--json", "init"]);
    let init_json: serde_json::Value =
        serde_json::from_str(&init_json_raw).expect("parse init json");
    assert_eq!(init_json["repo_mode"], "strict");
    assert_eq!(init_json["repo_mode_immutable"], true);
    assert!(repo.join(".taxis/.taxis-policy.txp").is_file());

    let cfg_out = run_taxis(repo, &["config", "core.repomode", "normal"]);
    assert!(!cfg_out.status.success());

    // Direct fg-native overwrite / patch attempts must reject switching RepoMode fail-closed.
    let container_path = repo.join(".taxis/repo.txc");
    let mut doc = RepoDocument::load(&container_path).expect("load strict container");
    assert_eq!(doc.meta.repo_mode, RepoMode::Strict);

    doc.meta.repo_mode = RepoMode::Normal;
    let save_err = doc
        .save_atomic(&container_path)
        .expect_err("save_atomic must forbid mutating repo_mode");
    assert!(matches!(
        save_err,
        NativeError::ImmutableMetaField {
            field: "repo_mode",
            ..
        }
    ));

    let existing_meta: MetaSection =
        RepoDocument::load_meta_section(&container_path).expect("load meta");
    let tampered_meta = existing_meta.with_repo_mode(RepoMode::Normal);
    let patch_err = RepoDocument::apply_section_patch_atomic(
        &container_path,
        &SectionPatch {
            meta: Some(tampered_meta),
            ..Default::default()
        },
    )
    .expect_err("apply_section_patch_atomic must forbid mutating repo_mode");
    assert!(matches!(
        patch_err,
        NativeError::ImmutableMetaField {
            field: "repo_mode",
            ..
        }
    ));
}
