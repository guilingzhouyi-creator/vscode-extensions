//! Integration Test: Linked Worktree Staging, HEAD & Workflow Isolation
//! File Path: tests/rust/test_linked_worktree_isolation.rs
//! Architecture Role: Regression suite proving that mutating commands run inside a linked fractal
//!   worktree (`projections/<wt_id>/`) isolate per-worktree `HEAD`, `index.txi`, and `workflow.txw`
//!   without corrupting the primary trunk `HEAD`, `INDX`, or `WKFL` in `repo.txc`.
//! Dependencies & Triggers: Mounted in `tests/integration_cli.rs`.

use std::fs;
use std::path::Path;

use crate::cli_harness::{
    compliant_msg, provision_dev_repo, run_taxis, run_taxis_ok, scratch_scoped_dir,
};

fn write_file(dir: &Path, rel: &str, body: &str) {
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("mkdir parent");
    }
    fs::write(&full, body).expect("write test file");
}

fn assert_pure_top_level_taxis(repo: &Path) {
    let taxis_dir = repo.join(".taxis");
    let entries: Vec<String> = fs::read_dir(&taxis_dir)
        .expect("read .taxis")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    for forbidden in [
        ".git",
        "HEAD",
        "refs",
        "packed-refs",
        "index",
        "config",
        "logs",
        "hooks",
        "worktrees",
        "ORIG_HEAD",
        "FETCH_HEAD",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
    ] {
        assert!(
            !entries.iter().any(|name| name == forbidden),
            "forbidden loose entry '.taxis/{forbidden}' leaked into {entries:?}"
        );
    }
}

fn setup_repo_with_linked_worktree() -> (
    crate::cli_harness::ScratchDirGuard,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let guard = scratch_scoped_dir("linked_wt_iso", "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "Iso Tester"]);
    run_taxis_ok(&repo, &["config", "user.email", "iso@taxis.local"]);

    write_file(&repo, "mod_a/core.txt", "base\n");
    write_file(&repo, "mod_b/other.txt", "other\n");
    run_taxis_ok(&repo, &["add", "."]);
    let msg1 = compliant_msg("feat(core): initial baseline", "mod_a/core.txt");
    run_taxis_ok(&repo, &["commit", "-m", &msg1]);

    write_file(&repo, "mod_a/core.txt", "v2\n");
    run_taxis_ok(&repo, &["add", "mod_a/core.txt"]);
    let msg2 = compliant_msg("feat(core): second commit", "mod_a/core.txt");
    run_taxis_ok(&repo, &["commit", "-m", &msg2]);

    // Stage a primary-only pending change to prove linked operations never clobber primary INDX.
    write_file(&repo, "mod_b/primary_staged.txt", "keep me staged\n");
    run_taxis_ok(&repo, &["add", "mod_b/primary_staged.txt"]);

    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_agent", "--scope", "mod_a", "--mode", "sparse", "-b", "agent-a",
        ],
    );
    let wt_dir = repo.join("wt_agent");
    assert!(
        wt_dir.join(".taxis").is_file(),
        "linked .taxis pointer file must exist"
    );
    (guard, repo, wt_dir)
}

#[test]
fn linked_checkout_switch_and_reset_do_not_clobber_primary_head_or_index() {
    let (_guard, repo, wt_dir) = setup_repo_with_linked_worktree();

    let primary_head_before = run_taxis_ok(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(primary_head_before, "main");
    let primary_status_before = run_taxis_ok(&repo, &["status", "--short"]);
    assert!(
        primary_status_before.contains("A  mod_b/primary_staged.txt"),
        "expected primary staged file before linked ops, got:\n{primary_status_before}"
    );

    // 1. Checkout & switch inside linked worktree
    run_taxis_ok(&wt_dir, &["checkout", "-b", "wt-feat"]);
    assert_eq!(
        run_taxis_ok(&wt_dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "wt-feat"
    );
    assert_eq!(
        run_taxis_ok(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main",
        "primary branch must remain 'main' after linked checkout -b"
    );

    // 2. Switch back with `-` verifying linked PREV_HEAD works independently
    run_taxis_ok(&wt_dir, &["switch", "-"]);
    assert_eq!(
        run_taxis_ok(&wt_dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "agent-a"
    );
    assert_eq!(
        run_taxis_ok(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main"
    );

    // 3. Reset --hard HEAD~1 inside linked worktree must not touch primary HEAD or primary INDX
    run_taxis_ok(&wt_dir, &["reset", "--hard", "HEAD~1"]);
    assert_eq!(
        fs::read_to_string(wt_dir.join("mod_a/core.txt")).expect("read linked file"),
        "base\n"
    );
    assert_eq!(
        run_taxis_ok(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main"
    );
    assert_eq!(
        fs::read_to_string(repo.join("mod_a/core.txt")).expect("read primary file"),
        "v2\n"
    );
    let primary_status_after = run_taxis_ok(&repo, &["status", "--short"]);
    assert_eq!(
        primary_status_after, primary_status_before,
        "primary status/INDX must remain untouched after linked reset"
    );
    assert_pure_top_level_taxis(&repo);
}

#[test]
fn linked_stash_merge_and_cherry_pick_isolate_index_and_workflow() {
    let (_guard, repo, wt_dir) = setup_repo_with_linked_worktree();
    let primary_head_oid = run_taxis_ok(&repo, &["rev-parse", "HEAD"]);
    let primary_status_before = run_taxis_ok(&repo, &["status", "--short"]);

    // 1. Linked stash push / list / pop isolates index.txi and reads shared CONF stash stack
    write_file(&wt_dir, "mod_a/core.txt", "stashed draft\n");
    run_taxis_ok(&wt_dir, &["add", "mod_a/core.txt"]);
    run_taxis_ok(&wt_dir, &["stash", "push", "-m", "linked draft"]);
    assert_eq!(
        run_taxis_ok(&repo, &["status", "--short"]),
        primary_status_before,
        "linked stash push must not overwrite primary INDX"
    );
    let stash_list = run_taxis_ok(&wt_dir, &["stash", "list"]);
    assert!(
        stash_list.contains("linked draft"),
        "linked stash list should read shared stash stack: {stash_list}"
    );
    run_taxis_ok(&wt_dir, &["stash", "pop"]);
    assert_eq!(
        fs::read_to_string(wt_dir.join("mod_a/core.txt")).expect("restored draft"),
        "stashed draft\n"
    );
    assert_eq!(
        run_taxis_ok(&repo, &["status", "--short"]),
        primary_status_before
    );

    // Discard local change cleanly before cherry-pick / merge tests
    run_taxis_ok(&wt_dir, &["reset", "--hard", "HEAD"]);

    // 2. Create two diverging commits on separate branches for cherry-pick and conflict merge
    run_taxis_ok(&wt_dir, &["checkout", "-b", "cp-source", "HEAD~1"]);
    write_file(&wt_dir, "mod_a/picked.txt", "from pick\n");
    run_taxis_ok(&wt_dir, &["add", "mod_a/picked.txt"]);
    let pick_msg = compliant_msg("feat(mod_a): add picked file", "mod_a/picked.txt");
    run_taxis_ok(&wt_dir, &["commit", "-m", &pick_msg]);
    let pick_oid = run_taxis_ok(&wt_dir, &["rev-parse", "HEAD"]);

    write_file(&wt_dir, "mod_a/core.txt", "branch side conflict\n");
    run_taxis_ok(&wt_dir, &["add", "mod_a/core.txt"]);
    let conflict_msg = compliant_msg("feat(mod_a): edit mod_a core", "mod_a/core.txt");
    run_taxis_ok(&wt_dir, &["commit", "-m", &conflict_msg]);

    // Cherry-pick onto agent-a inside linked worktree
    run_taxis_ok(&wt_dir, &["checkout", "agent-a"]);
    run_taxis_ok(&wt_dir, &["cherry-pick", &pick_oid]);
    assert!(wt_dir.join("mod_a/picked.txt").is_file());
    assert_eq!(
        run_taxis_ok(&repo, &["rev-parse", "HEAD"]),
        primary_head_oid
    );
    assert_eq!(
        run_taxis_ok(&repo, &["status", "--short"]),
        primary_status_before
    );

    // 3. Conflicted merge + merge --abort in linked worktree isolates workflow.txw
    let merge_out = run_taxis(&wt_dir, &["merge", "cp-source"]);
    assert!(
        !merge_out.status.success(),
        "diverging merge on mod_a/core.txt should pause with conflict"
    );
    let projections_dir = repo.join(".taxis").join("projections");
    let has_workflow_txw = fs::read_dir(&projections_dir)
        .expect("read projections dir")
        .filter_map(Result::ok)
        .any(|entry| entry.path().join("workflow.txw").is_file());
    assert!(
        has_workflow_txw,
        "conflicted merge in linked worktree must persist per-worktree workflow.txw"
    );

    // Primary must still commit/status cleanly with zero merge-in-progress leakage!
    assert_eq!(
        run_taxis_ok(&repo, &["status", "--short"]),
        primary_status_before
    );
    let abort_out = run_taxis(&repo, &["merge", "--abort"]);
    assert!(
        !abort_out.status.success(),
        "primary must NOT see linked worktree's merge in progress"
    );

    run_taxis_ok(&wt_dir, &["merge", "--abort"]);
    assert_eq!(
        run_taxis_ok(&repo, &["status", "--short"]),
        primary_status_before
    );
    assert_pure_top_level_taxis(&repo);
}
