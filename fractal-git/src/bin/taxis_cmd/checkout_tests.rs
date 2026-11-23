//! Module: taxis_cmd::checkout_tests — Checkout Option Parsing & Path-Jail Tests
//! File Path: src/bin/taxis_cmd/checkout_tests.rs
//! Architecture Role: Unit tests for `taxis checkout` option parsing, worktree path-jail
//!   traversal/Windows-device rejection, and zero-touch filesystem preflight guarantees.
//! Dependencies & Triggers: Runs under `cargo test --bin taxis`.
//! Responsibilities: Guard checkout path-jail confinement and flag parser contracts.
//! Exit Semantics & Design Rationale: Uses workspace-local `target/test_tmp` scratch paths.

use std::path::Path;

use super::checkout::{
    check_switch_conflicts, parse_checkout_options, plan_worktree_path, preflight_worktree_paths,
};
use super::repo_view::RepoView;
use super::tree_view::TreeEntry;
use fg_core::models::{FileMode, Oid};
use std::collections::BTreeMap;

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

#[test]
fn force_checkout_clears_carried_set_so_dirty_files_are_reset() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let git_dir = tmp.path().join(".git");
    fs_setup_empty_repo(&git_dir);
    let ctx = super::common::CliContext {
        git_dir: tmp.path().to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = RepoView::open(&ctx).expect("open view");
    let mut tree = BTreeMap::new();
    tree.insert(
        "shared.txt".to_owned(),
        TreeEntry {
            mode: FileMode::RegularFile,
            oid: Oid::from_bytes([1u8; 20]),
        },
    );
    assert_eq!(check_switch_conflicts(&view, &tree, &tree, false).len(), 1);
    assert!(check_switch_conflicts(&view, &tree, &tree, true).is_empty());
}

fn fs_setup_empty_repo(git_dir: &Path) {
    let _ = std::fs::create_dir_all(git_dir.join("objects"));
    let _ = std::fs::create_dir_all(git_dir.join("refs/heads"));
    let _ = std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n");
}
