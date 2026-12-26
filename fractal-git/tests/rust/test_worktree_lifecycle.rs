//! Integration Test: Worktree Lifecycle (`remove`, `lock`, `unlock`, `prune`, `list`)
//! File Path: tests/rust/test_worktree_lifecycle.rs
//! Architecture Role: Validates `taxis worktree remove [-f]`, `taxis worktree lock [--reason]`,
//!   `taxis worktree unlock`, `worktree list` lock reporting, `worktree prune` lock skipping,
//!   Windows read-only cleanup, Path Jail safety, and pure `.taxis/` container invariants.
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
    let entries: Vec<String> = fs::read_dir(repo.join(".taxis"))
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

fn setup_repo() -> (crate::cli_harness::ScratchDirGuard, std::path::PathBuf) {
    let guard = scratch_scoped_dir("wt_lifecycle", "repo");
    let repo = guard.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");
    provision_dev_repo(&repo);
    run_taxis_ok(&repo, &["config", "user.name", "Lifecycle Tester"]);
    run_taxis_ok(&repo, &["config", "user.email", "wt@taxis.local"]);

    write_file(&repo, "mod_a/a.txt", "alpha\n");
    run_taxis_ok(&repo, &["add", "mod_a/a.txt"]);
    let msg_a = compliant_msg("feat(mod_a): seed mod_a baseline", "mod_a/a.txt");
    run_taxis_ok(&repo, &["commit", "-m", &msg_a]);

    write_file(&repo, "mod_b/b.txt", "beta\n");
    run_taxis_ok(&repo, &["add", "mod_b/b.txt"]);
    let msg_b = compliant_msg("feat(mod_b): seed mod_b baseline", "mod_b/b.txt");
    run_taxis_ok(&repo, &["commit", "-m", &msg_b]);

    write_file(&repo, "Cargo.toml", "[package]\nname = \"demo\"\n");
    run_taxis_ok(&repo, &["add", "Cargo.toml"]);
    let msg_root = compliant_msg("feat(Cargo.toml): seed root manifest", "Cargo.toml");
    run_taxis_ok(&repo, &["commit", "-m", &msg_root]);
    (guard, repo)
}

#[test]
fn worktree_remove_cleans_sparse_cow_and_virtual_with_readonly_files() {
    let (_guard, repo) = setup_repo();

    // Allocate sparse, cow, and virtual worktrees (sparse & cow materialize read-only out-of-scope / root files on Windows).
    run_taxis_ok(
        &repo,
        &[
            "worktree",
            "add",
            "wt_sparse",
            "--scope",
            "mod_a",
            "--mode",
            "sparse",
            "-b",
            "b-sparse",
        ],
    );
    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_cow", "--scope", "mod_a", "--mode", "cow", "-b", "b-cow",
        ],
    );
    run_taxis_ok(
        &repo,
        &[
            "worktree", "add", "wt_virt", "--scope", "mod_b", "--mode", "virtual", "-b", "b-virt",
        ],
    );

    assert!(repo.join("wt_sparse").is_dir());
    assert!(repo.join("wt_cow").is_dir());
    assert!(repo.join("wt_virt").is_dir());

    // Add an extra explicit read-only file inside wt_sparse to stress Windows NTFS read-only removal.
    let ro_path = repo.join("wt_sparse/mod_a/ro_sentinel.txt");
    fs::write(&ro_path, "locked attr\n").expect("write ro_sentinel");
    let mut perms = fs::metadata(&ro_path).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_path, perms).expect("set readonly");

    // 1. Dirty worktree refuses removal without -f, succeeds with -f.
    let dirty_fail = run_taxis(&repo, &["worktree", "remove", "wt_sparse"]);
    assert!(
        !dirty_fail.status.success(),
        "dirty worktree remove must fail without -f"
    );
    assert!(repo.join("wt_sparse").is_dir());

    run_taxis_ok(&repo, &["worktree", "remove", "-f", "wt_sparse"]);
    assert!(!repo.join("wt_sparse").exists());

    // 2. Clean cow and clean virtual worktrees remove cleanly without -f (even though virtual has unmaterialized files on disk).
    run_taxis_ok(&repo, &["worktree", "remove", "wt_cow"]);
    assert!(!repo.join("wt_cow").exists());

    run_taxis_ok(&repo, &["worktree", "remove", "wt_virt"]);
    assert!(!repo.join("wt_virt").exists());

    let listed_json = run_taxis_ok(&repo, &["worktree", "list", "--json"]);
    assert!(
        !listed_json.contains("wt_sparse")
            && !listed_json.contains("wt_cow")
            && !listed_json.contains("wt_virt"),
        "all removed worktrees must disappear from WKTR list: {listed_json}"
    );

    // 3. Operation log records lifecycle action.
    let ops = run_taxis_ok(&repo, &["op", "--limit", "5"]);
    assert!(
        ops.contains("worktree remove"),
        "expected op entry in:\n{ops}"
    );
    assert_pure_top_level_taxis(&repo);
}

#[test]
fn worktree_lock_unlock_prune_and_double_force_remove() {
    let (_guard, repo) = setup_repo();

    run_taxis_ok(
        &repo,
        &[
            "worktree",
            "add",
            "wt_locked",
            "--scope",
            "mod_a",
            "--mode",
            "sparse",
            "-b",
            "b-lock",
        ],
    );
    run_taxis_ok(
        &repo,
        &[
            "worktree",
            "add",
            "wt_unlocked",
            "--scope",
            "mod_b",
            "--mode",
            "sparse",
            "-b",
            "b-unlock",
        ],
    );

    // Reject unlocking an unlocked worktree.
    let early_unlock = run_taxis(&repo, &["worktree", "unlock", "wt_locked"]);
    assert!(!early_unlock.status.success());

    // Lock with reason; double lock must fail.
    run_taxis_ok(
        &repo,
        &[
            "worktree",
            "lock",
            "--reason",
            "release freeze",
            "wt_locked",
        ],
    );
    let double_lock = run_taxis(&repo, &["worktree", "lock", "wt_locked"]);
    assert!(!double_lock.status.success());

    // Human, porcelain, and JSON list outputs surface lock status and reason.
    let list_human = run_taxis_ok(&repo, &["worktree", "list"]);
    assert!(
        list_human.contains("[locked: release freeze]"),
        "expected lock badge in:\n{list_human}"
    );
    let list_porcelain = run_taxis_ok(&repo, &["worktree", "list", "--porcelain"]);
    assert!(
        list_porcelain.contains("locked release freeze"),
        "expected porcelain lock line in:\n{list_porcelain}"
    );
    let list_json: serde_json::Value =
        serde_json::from_str(&run_taxis_ok(&repo, &["worktree", "list", "--json"]))
            .expect("parse list json");
    let projections = list_json["active_projections"].as_array().expect("array");
    let locked_entry = projections
        .iter()
        .find(|p| p["path"] == "wt_locked")
        .expect("wt_locked entry");
    assert_eq!(locked_entry["locked"], true);
    assert_eq!(locked_entry["lock_reason"], "release freeze");

    // `worktree prune` must skip locked worktrees while reclaiming unlocked ones!
    let prune_out: serde_json::Value =
        serde_json::from_str(&run_taxis_ok(&repo, &["--json", "worktree", "prune"]))
            .expect("parse prune json");
    assert_eq!(prune_out["reclaimed_worktrees"], 1);
    assert_eq!(prune_out["skipped_locked"], 1);
    assert!(
        repo.join("wt_locked").is_dir(),
        "locked worktree survived prune"
    );
    assert!(
        !repo.join("wt_unlocked").exists(),
        "unlocked worktree pruned"
    );

    // Locked worktree resists `remove` and single `-f`, yields only to `-f -f`.
    assert!(!run_taxis(&repo, &["worktree", "remove", "wt_locked"])
        .status
        .success());
    assert!(
        !run_taxis(&repo, &["worktree", "remove", "-f", "wt_locked"])
            .status
            .success()
    );
    assert!(repo.join("wt_locked").is_dir());

    // Main worktree and Path Jail traversal targets are always refused.
    assert!(!run_taxis(&repo, &["worktree", "remove", "-f", "-f", "."])
        .status
        .success());
    assert!(!run_taxis(&repo, &["worktree", "lock", "."])
        .status
        .success());
    assert!(!run_taxis(&repo, &["worktree", "remove", "../escape"])
        .status
        .success());
    assert!(!run_taxis(&repo, &["worktree", "lock", ".taxis"])
        .status
        .success());

    // Unlock allows normal removal; add a fresh second locked worktree to also verify -f -f.
    run_taxis_ok(&repo, &["worktree", "unlock", "wt_locked"]);
    run_taxis_ok(&repo, &["worktree", "remove", "wt_locked"]);
    assert!(!repo.join("wt_locked").exists());

    run_taxis_ok(
        &repo,
        &[
            "worktree",
            "add",
            "wt_force_lock",
            "--scope",
            "mod_a",
            "--mode",
            "sparse",
            "-b",
            "b-fl",
        ],
    );
    run_taxis_ok(&repo, &["worktree", "lock", "wt_force_lock"]);
    run_taxis_ok(&repo, &["worktree", "remove", "-f", "-f", "wt_force_lock"]);
    assert!(!repo.join("wt_force_lock").exists());
    assert_pure_top_level_taxis(&repo);
}
