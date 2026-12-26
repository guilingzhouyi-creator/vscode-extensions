//! Integration Test: Taxis Native Architecture Purification Invariants
//! File Path: tests/rust/test_native_purification_invariants.rs
//! Architecture Role: Permanently locks the purified native `.taxis/` directory contract and
//!   fail-closed retirement of removed Git projection and porcelain commands.
//! Dependencies & Triggers: Mounted in `tests/integration_cli.rs`.
//! Responsibilities: Exercise end-to-end native repository lifecycle (`init`, `config`, `add`,
//!   `commit`, `branch`, `checkout`, `merge`, `stash`, `tag`, `worktree`, `remote`, `bundle`,
//!   `clone`) asserting ZERO Git directory-layout artifacts in `.taxis/` or workspace root, and
//!   verify every retired command fails closed with a non-zero exit code.
//! Exit Semantics & Design Rationale: Fails immediately if any future change reintroduces
//!   loose `.taxis/{.git,HEAD,refs,index,config,logs,hooks,worktrees,ORIG_HEAD,FETCH_HEAD}`.

use std::fs;
use std::path::Path;

use crate::cli_harness::{
    compliant_msg, run_git_ok, run_taxis, run_taxis_ok, system_git_available, test_temp_dir,
};

const FORBIDDEN_GIT_LAYOUT_ENTRIES: &[&str] = &[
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
];

fn assert_pure_native_taxis_layout(workspace_root: &Path, label: &str) {
    assert!(
        !workspace_root.join(".git").exists(),
        "{label}: workspace root must never contain a .git directory or file"
    );
    let taxis_dir = workspace_root.join(".taxis");
    assert!(
        taxis_dir.join("repo.txc").is_file(),
        "{label}: .taxis/repo.txc container must exist"
    );
    assert!(
        taxis_dir.join("objects").is_dir(),
        "{label}: .taxis/objects CAS directory must exist"
    );
    assert!(
        taxis_dir.join("journal").is_dir(),
        "{label}: .taxis/journal directory must exist"
    );

    let entries: Vec<String> = fs::read_dir(&taxis_dir)
        .expect("read .taxis dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();

    for forbidden in FORBIDDEN_GIT_LAYOUT_ENTRIES {
        assert!(
            !entries.iter().any(|name| name == forbidden),
            "{label}: forbidden Git layout artifact '.taxis/{forbidden}' found in {entries:?}"
        );
    }
}

#[test]
fn native_taxis_lifecycle_produces_zero_git_layout_artifacts() {
    let tmp = test_temp_dir("taxis_pure_invariants_");
    let repo = tmp.path().join("primary");
    fs::create_dir_all(&repo).expect("mkdir primary");

    // 1. Initialize and configure purely inside repo.txc CONF
    run_taxis_ok(&repo, &["init", "--dev"]);
    run_taxis_ok(&repo, &["config", "user.name", "Pure Taxis"]);
    run_taxis_ok(&repo, &["config", "user.email", "pure@taxis.local"]);
    run_taxis_ok(&repo, &["config", "core.autocrlf", "false"]);
    assert_eq!(
        run_taxis_ok(&repo, &["config", "--get", "user.name"]),
        "Pure Taxis"
    );
    assert_pure_native_taxis_layout(&repo, "after init+config");

    // 2. Stage and commit initial file
    fs::write(repo.join("app.rs"), "pub fn init_v1() -> u32 { 1 }\n").expect("write app.rs");
    run_taxis_ok(&repo, &["add", "app.rs"]);
    run_taxis_ok(
        &repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(app): initialize pure native repo", "init_v1"),
        ],
    );
    assert_pure_native_taxis_layout(&repo, "after initial commit");

    // 3. Branch, checkout, commit, merge, tag
    run_taxis_ok(&repo, &["checkout", "-b", "topic"]);
    fs::write(repo.join("topic.rs"), "pub fn topic_fn() -> u32 { 2 }\n").expect("write topic.rs");
    run_taxis_ok(&repo, &["add", "topic.rs"]);
    run_taxis_ok(
        &repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(topic): add topic module", "topic_fn"),
        ],
    );
    run_taxis_ok(&repo, &["checkout", "main"]);
    run_taxis_ok(&repo, &["merge", "topic"]);
    run_taxis_ok(&repo, &["tag", "v1.0.0"]);
    assert_pure_native_taxis_layout(&repo, "after branch+merge+tag");

    // 4. Stash push & pop
    fs::write(repo.join("app.rs"), "pub fn init_v1() -> u32 { 99 }\n").expect("dirty app.rs");
    run_taxis_ok(&repo, &["stash", "push", "-m", "wip-pure"]);
    run_taxis_ok(&repo, &["stash", "pop"]);
    assert_pure_native_taxis_layout(&repo, "after stash push+pop");
    run_taxis_ok(&repo, &["checkout", "--", "app.rs"]);

    // 5. Remote add & remove
    run_taxis_ok(&repo, &["remote", "add", "mirror", "/tmp/nonexistent"]);
    run_taxis_ok(&repo, &["remote", "remove", "mirror"]);
    assert_pure_native_taxis_layout(&repo, "after remote add+remove");

    // 6. Virtual worktree add, list & prune
    run_taxis_ok(
        &repo,
        &[
            "worktree",
            "add",
            "wt-virtual",
            "--mode",
            "virtual",
            "--scope",
            "app.rs",
        ],
    );
    let wt_list = run_taxis_ok(&repo, &["worktree", "list"]);
    assert!(
        wt_list.contains("wt-virtual"),
        "virtual worktree should be registered: {wt_list}"
    );
    fs::remove_dir_all(repo.join("wt-virtual")).expect("remove virtual worktree dir");
    run_taxis_ok(&repo, &["worktree", "prune"]);
    assert_pure_native_taxis_layout(&repo, "after virtual worktree lifecycle");

    // 7. Data-protocol Git Bundle v2 round-trip into a fresh native clone
    let bundle_path = tmp.path().join("transfer.bundle");
    let bundle_str = bundle_path.to_string_lossy().into_owned();
    run_taxis_ok(&repo, &["bundle", "create", &bundle_str, "HEAD"]);
    run_taxis_ok(&repo, &["bundle", "verify", &bundle_str]);

    let cloned = tmp.path().join("cloned-from-bundle");
    let cloned_str = cloned.to_string_lossy().into_owned();
    run_taxis_ok(tmp.path(), &["clone", &bundle_str, &cloned_str]);
    assert_pure_native_taxis_layout(&cloned, "bundle-cloned repo");
    assert_eq!(
        run_taxis_ok(&cloned, &["rev-parse", "HEAD"]),
        run_taxis_ok(&repo, &["rev-parse", "HEAD"])
    );
    assert!(cloned.join("topic.rs").is_file());
}

#[test]
fn retired_git_projection_and_porcelain_commands_fail_closed() {
    let tmp = test_temp_dir("taxis_retired_cmds_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);

    let retired_cases: &[&[&str]] = &[
        &["git-export"],
        &["git-import"],
        &["init", "--git-compat"],
        &["var", "-l"],
        &["check-attr", "text", "README.md"],
        &["stripspace"],
        &["am"],
        &["format-patch", "HEAD"],
        &["notes", "list"],
        &["replace", "-l"],
        &["rerere", "status"],
        &["sparse-checkout", "list"],
        &["branch", "migrate"],
        &["maintenance", "start"],
    ];

    for args in retired_cases {
        let out = run_taxis(repo, args);
        assert!(
            !out.status.success(),
            "retired command `taxis {}` must fail closed (got exit {:?})",
            args.join(" "),
            out.status.code()
        );
    }
}

#[test]
fn bare_git_repo_allows_read_and_data_exchange_but_refuses_writes() {
    if !system_git_available() {
        return;
    }
    let tmp = test_temp_dir("a2-bare-git-invariants");
    let git_repo = tmp.path().join("git-origin");
    std::fs::create_dir_all(&git_repo).expect("create git repo dir");
    run_git_ok(&git_repo, &["init", "-b", "main"]);
    run_git_ok(&git_repo, &["config", "user.name", "Tester"]);
    run_git_ok(&git_repo, &["config", "user.email", "tester@example.com"]);
    std::fs::write(git_repo.join("README.md"), "hello a2\n").expect("write readme");
    run_git_ok(&git_repo, &["add", "README.md"]);
    run_git_ok(&git_repo, &["commit", "-m", "initial git commit"]);

    let write_cases: &[&[&str]] = &[
        &[
            "commit",
            "--allow-empty",
            "-m",
            &compliant_msg("Feat", "try write"),
        ],
        &["checkout", "-b", "feat/x"],
        &["switch", "-c", "feat/y"],
        &["branch", "feat/z"],
        &["tag", "v0.1.0"],
        &["stash", "push"],
        &["config", "user.name", "Other"],
        &["remote", "add", "origin", "https://example.com/repo.git"],
        &["add", "README.md"],
    ];
    for args in write_cases {
        let out = run_taxis(&git_repo, args);
        assert!(
            !out.status.success(),
            "bare .git repo must refuse write `taxis {}`",
            args.join(" ")
        );
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            combined.contains("[TAXC_REQUIRED]"),
            "bare .git write `taxis {}` must report [TAXC_REQUIRED], got: {}",
            args.join(" "),
            combined
        );
    }

    // Read & data-exchange commands must remain functional on external .git repos.
    run_taxis_ok(&git_repo, &["status"]);
    run_taxis_ok(&git_repo, &["log", "-n", "1"]);
    run_taxis_ok(&git_repo, &["view", "commits"]);
    run_taxis_ok(&git_repo, &["rev-parse", "HEAD"]);
    let bundle_path = tmp.path().join("origin.bundle");
    run_taxis_ok(
        &git_repo,
        &[
            "bundle",
            "create",
            bundle_path.to_str().expect("utf8 bundle path"),
            "main",
        ],
    );

    let cloned_native = tmp.path().join("native-clone");
    run_taxis_ok(
        tmp.path(),
        &[
            "clone",
            git_repo.to_str().expect("utf8 origin"),
            cloned_native.to_str().expect("utf8 clone"),
        ],
    );
    assert!(
        cloned_native.join(".taxis/repo.txc").exists(),
        "taxis clone must produce a native .taxis/repo.txc container"
    );

    // Rogue INI authoritysecret in native .taxis/config must be ignored.
    std::fs::write(
        cloned_native.join(".taxis/config"),
        "[core]\n\tauthoritysecret = rogue-secret-123\n",
    )
    .expect("write rogue config");
    run_taxis_ok(&cloned_native, &["status"]);
}
