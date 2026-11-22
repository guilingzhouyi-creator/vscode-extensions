//! Test Suite: Patch Flow (apply)
//! File Path: tests/rust/test_patch_commands.rs
//!
//! Validates patch hunk application, dry-run checking, and worktree patching.

use std::fs;
use std::path::Path;

use crate::cli_harness::{run_in, test_temp_dir};

/// Initializes a dev repository with an initial commit.
fn init_repo_with_commit(dir: &Path) {
    let dir_str = dir.to_str().unwrap();
    let (code, stdout, stderr) = run_in(dir, &["init", "--dev", "--workspace", dir_str]);
    assert_eq!(code, 0, "init failed: {stdout}\n{stderr}");

    let file_path = dir.join("hello.txt");
    fs::write(&file_path, "Hello world\n").expect("write file");
    let (code, _, _) = run_in(dir, &["add", "hello.txt"]);
    assert_eq!(code, 0);

    let msg = "feat(core): 初次创建验证基线测试提交\n\n\
         [Project / 项目归属]\n- fractal-git\n\n\
         [Why / 动机背景]\n- 需要真实提交来验证补丁与重构差异化流程。\n\n\
         [Added / 新增内容]\n- 新增 hello.txt 用于测试统一差异补丁生成。\n\n\
         [Verification / 验证结论]\n- 文件已就绪并通过测试断言验证有效性。";
    let (code, stdout, stderr) = run_in(dir, &["commit", "-m", msg]);
    assert_eq!(code, 0, "commit failed: {stdout}\n{stderr}");
}

#[test]
fn apply_stat_reports_file_and_diff_numbers() {
    let temp = test_temp_dir("apply_stat");
    let dir = temp.path();
    init_repo_with_commit(dir);

    let patch = "diff --git a/hello.txt b/hello.txt\n--- a/hello.txt\n+++ b/hello.txt\n@@ -1 +1,2 @@\n Hello world\n+Added from patch\n";

    let patch_file = dir.join("diff.patch");
    fs::write(&patch_file, patch).unwrap();

    let (code, stdout, stderr) = run_in(dir, &["apply", "--stat", "diff.patch"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("hello.txt"), "stdout was: {stdout}");
    assert!(stdout.contains('+'));
}

#[test]
fn apply_check_validates_clean_patch() {
    let temp = test_temp_dir("apply_check");
    let dir = temp.path();
    init_repo_with_commit(dir);

    let valid_patch = "diff --git a/hello.txt b/hello.txt\n--- a/hello.txt\n+++ b/hello.txt\n@@ -1 +1,2 @@\n Hello world\n+Good line\n";
    fs::write(dir.join("good.patch"), valid_patch).unwrap();

    let (code, _, _) = run_in(dir, &["apply", "--check", "good.patch"]);
    assert_eq!(code, 0);

    let bad_patch = "diff --git a/hello.txt b/hello.txt\n--- a/hello.txt\n+++ b/hello.txt\n@@ -1 +1,2 @@\n Nonexistent context line\n+Bad line\n";
    fs::write(dir.join("bad.patch"), bad_patch).unwrap();

    let (code, _, stderr) = run_in(dir, &["apply", "--check", "bad.patch"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("patch failed") || stderr.contains("does not apply"));
}

#[test]
fn apply_mutates_worktree_cleanly() {
    let temp = test_temp_dir("apply_mutate");
    let dir = temp.path();
    init_repo_with_commit(dir);

    let patch = "diff --git a/hello.txt b/hello.txt\n--- a/hello.txt\n+++ b/hello.txt\n@@ -1 +1,2 @@\n Hello world\n+Line added by apply\n";
    fs::write(dir.join("change.patch"), patch).unwrap();

    let (code, _, stderr) = run_in(dir, &["apply", "change.patch"]);
    assert_eq!(code, 0, "stderr: {stderr}");

    let content = fs::read_to_string(dir.join("hello.txt")).unwrap();
    assert!(content.contains("Line added by apply"));
}
