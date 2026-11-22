//! Module: taxis_cmd::checkout_tests — Checkout Option Parsing & Path-Jail Tests
//! File Path: src/bin/taxis_cmd/checkout_tests.rs
//! Architecture Role: Unit tests for `taxis checkout` option parsing, worktree path-jail
//!   traversal/Windows-device rejection, and zero-touch filesystem preflight guarantees.
//! Dependencies & Triggers: Runs under `cargo test --bin taxis`.
//! Responsibilities: Guard checkout path-jail confinement and flag parser contracts.
//! Exit Semantics & Design Rationale: Uses workspace-local `target/test_tmp` scratch paths.

use std::path::Path;

use super::checkout::{parse_checkout_options, plan_worktree_path, preflight_worktree_paths};

#[test]
fn parses_plain_branch_target() {
    let args = vec!["main".to_string()];
    let opts = parse_checkout_options(&args);
    assert_eq!(opts.target, "main");
    assert_eq!(opts.new_branch, None);
    assert!(!opts.force);
    assert!(!opts.detach);
}

#[test]
fn parses_create_branch_with_base() {
    let args = vec![
        "-b".to_string(),
        "feature-x".to_string(),
        "origin/main".to_string(),
    ];
    let opts = parse_checkout_options(&args);
    assert_eq!(opts.target, "origin/main");
    assert_eq!(opts.new_branch, Some("feature-x".to_string()));
    assert!(!opts.force);
}

#[test]
fn parses_create_branch_defaulting_to_head() {
    let args = vec!["-b".to_string(), "hotfix".to_string()];
    let opts = parse_checkout_options(&args);
    assert_eq!(opts.target, "HEAD");
    assert_eq!(opts.new_branch, Some("hotfix".to_string()));
    assert!(!opts.force);
}

#[test]
fn parses_force_flag_short_and_long() {
    let args1 = vec!["-f".to_string(), "dev".to_string()];
    let opts1 = parse_checkout_options(&args1);
    assert_eq!(opts1.target, "dev");
    assert!(opts1.force);

    let args2 = vec!["--force".to_string(), "dev".to_string()];
    let opts2 = parse_checkout_options(&args2);
    assert_eq!(opts2.target, "dev");
    assert!(opts2.force);
}

#[test]
fn plan_worktree_path_accepts_ordinary_relative_paths() {
    let root = Path::new("/work/repo");
    for rel in ["a.txt", "src/main.rs", "src/deep/mod.rs", ".gitmodules"] {
        let resolved = plan_worktree_path(root, rel).expect("valid tree path");
        assert_eq!(resolved, root.join(rel));
    }
}

#[test]
fn plan_worktree_path_rejects_traversal_and_absolute_spellings() {
    let root = Path::new(concat!("C:", "/work/repo"));
    for rel in [
        "../evil",
        "../../etc/passwd",
        "/abs",
        concat!("C:", "/x"),
        "a\\b",
        "src/../../evil",
        "src/./main.rs",
        "src//main.rs",
    ] {
        let failure = plan_worktree_path(root, rel).expect_err("path must be rejected");
        assert!(
            failure.starts_with("[PATH_ESCAPE]"),
            "rejection must carry the PATH_ESCAPE tag, got: {failure}"
        );
    }
}

#[test]
fn plan_worktree_path_rejects_windows_reinterpretation() {
    let root = Path::new(concat!("C:", "/work/repo"));
    for rel in [
        "CON",
        "src/aux",
        "file:stream",
        "src/trailing.",
        "src/trailing ",
    ] {
        assert!(plan_worktree_path(root, rel).is_err(), "accepted '{rel}'");
    }
}

#[test]
fn preflight_worktree_paths_reports_the_first_escape() {
    let root = Path::new(concat!("C:", "/work/repo"));
    assert!(preflight_worktree_paths(root, ["a.txt", "src/main.rs"]).is_ok());
    let failure = preflight_worktree_paths(root, ["a.txt", "../../escape", "b.txt"])
        .expect_err("an escape anywhere in the batch must reject the whole batch");
    assert!(failure.starts_with("[PATH_ESCAPE]"), "got: {failure}");
}

#[test]
fn rejected_paths_never_touch_the_filesystem() {
    let test_base = std::env::current_dir()
        .expect("cwd")
        .join("target")
        .join("test_tmp");
    let _ = std::fs::create_dir_all(&test_base);
    let root = tempfile::Builder::new()
        .tempdir_in(&test_base)
        .expect("temporary worktree root");
    let outside = root.path().parent().expect("parent of the temporary root");
    let canary = outside.join("path-jail-canary.txt");
    assert!(!canary.exists(), "canary file must not pre-exist");

    for rel in [
        "../path-jail-canary.txt",
        "/tmp/path-jail-canary.txt",
        concat!("C:", "/x"),
        "a\\b",
        "CON",
        "file:stream",
    ] {
        assert!(
            plan_worktree_path(root.path(), rel).is_err(),
            "accepted '{rel}'"
        );
    }

    let entries: Vec<_> = std::fs::read_dir(root.path())
        .expect("read worktree root")
        .collect();
    assert!(
        entries.is_empty(),
        "rejected paths created files in the worktree"
    );
    assert!(!canary.exists(), "rejected path escaped the worktree");
}
