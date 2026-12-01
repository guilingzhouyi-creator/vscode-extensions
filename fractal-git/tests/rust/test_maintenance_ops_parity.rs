//! Module: tests::test_maintenance_ops_parity — Maintenance and Sparse Parity
//! File Path: tests/rust/test_maintenance_ops_parity.rs
//! Architecture Role: Proves `sparse-checkout`, `maintenance`, and `rerere`
//!   behave with differential parity against standard Git expectations.
//! Dependencies & Triggers: Run by `cargo test --workspace`.
//! Responsibilities: Validate sparse cone configuration and maintenance tasks.
//!
//! Domain Governance Rules: FGT-COR-001, FGT-CLI-001.

use std::fs;
use std::path::PathBuf;

use crate::cli_harness::run_taxis;

fn scratch_repo(label: &str) -> PathBuf {
    crate::cli_harness::scratch_repo("taxis_maint", label)
}

#[test]
fn test_maintenance_run_and_removed_stubs() {
    let repo = scratch_repo("sparse_maint");
    let init_out = run_taxis(&repo, &["init", "--dev"]);
    assert!(init_out.status.success());

    // Removed Git stubs must fail closed
    assert!(!run_taxis(&repo, &["sparse-checkout", "init"])
        .status
        .success());
    assert!(!run_taxis(&repo, &["rerere", "status"]).status.success());
    assert!(!run_taxis(&repo, &["maintenance", "start"]).status.success());

    // Maintenance run executes real commit-graph / repack / midx pipeline
    let maint_run = run_taxis(&repo, &["maintenance", "run"]);
    assert!(maint_run.status.success());

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn test_native_commit_graph_write_error_propagation_and_query_parity() {
    use crate::cli_harness::{compliant_msg, run_taxis_ok};

    let repo = scratch_repo("native_cg_err");
    run_taxis_ok(&repo, &["init", "--dev"]);
    run_taxis_ok(&repo, &["switch", "-c", "work"]);

    for (idx, rel) in [(1, "mod_a.txt"), (2, "mod_b.txt"), (3, "mod_a.txt")] {
        fs::write(repo.join(rel), format!("step={idx}\n")).expect("write fixture file");
        run_taxis_ok(&repo, &["add", rel]);
        run_taxis_ok(
            &repo,
            &[
                "commit",
                "-m",
                &compliant_msg(&format!("feat(root): native cg commit {idx}"), rel),
            ],
        );
    }

    let before_json = run_taxis_ok(
        &repo,
        &[
            "--json", "view", "commits", "--revset", "all()", "-n", "100",
        ],
    );

    run_taxis_ok(&repo, &["commit-graph", "write"]);
    let graph_path = repo.join(".taxis/objects/info/commit-graph");
    assert!(
        graph_path.is_file(),
        "commit-graph write must materialize .taxis/objects/info/commit-graph"
    );
    run_taxis_ok(&repo, &["commit-graph", "verify"]);

    let after_json = run_taxis_ok(
        &repo,
        &[
            "--json", "view", "commits", "--revset", "all()", "-n", "100",
        ],
    );
    assert_eq!(after_json, before_json);

    // Add commit after graph build to test stale-graph fallback parity
    fs::write(repo.join("mod_b.txt"), "stale=4\n").expect("write stale fixture");
    run_taxis_ok(&repo, &["add", "mod_b.txt"]);
    run_taxis_ok(
        &repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(root): native stale cg commit 4", "mod_b.txt"),
        ],
    );
    let stale_json = run_taxis_ok(
        &repo,
        &[
            "--json", "view", "commits", "--revset", "all()", "-n", "100",
        ],
    );
    fs::remove_file(&graph_path).expect("remove graph");
    let no_graph_json = run_taxis_ok(
        &repo,
        &[
            "--json", "view", "commits", "--revset", "all()", "-n", "100",
        ],
    );
    assert_eq!(stale_json, no_graph_json);

    // Replace commit-graph target file with a directory to force write failure: must NOT report success
    fs::create_dir_all(&graph_path).expect("create blocking directory at commit-graph path");
    let failed_cg = run_taxis(&repo, &["commit-graph", "write"]);
    assert!(
        !failed_cg.status.success(),
        "commit-graph write must fail when target path is blocked"
    );
    let failed_maint = run_taxis(&repo, &["maintenance", "run"]);
    assert!(
        !failed_maint.status.success(),
        "maintenance run must fail when commit-graph write fails"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn test_external_git_split_commit_graph_cli_query_parity() {
    use crate::cli_harness::{run_git_ok, run_taxis_ok, system_git_available};

    if !system_git_available() {
        return;
    }

    let repo = scratch_repo("git_split_parity");
    run_git_ok(&repo, &["init", "-q"]);
    for (idx, rel) in [(1, "mod_a/f.txt"), (2, "mod_b/f.txt"), (3, "mod_a/f.txt")] {
        let full = repo.join(rel);
        fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
        fs::write(&full, format!("v={idx}\n")).expect("write");
        run_git_ok(&repo, &["add", "."]);
        run_git_ok(&repo, &["commit", "-q", "-m", &format!("layer1-{idx}")]);
        run_git_ok(
            &repo,
            &["commit-graph", "write", "--reachable", "--split=no-merge"],
        );
    }

    let tip_a = run_git_ok(&repo, &["rev-parse", "HEAD~2"]);
    let tip_b = run_git_ok(&repo, &["rev-parse", "HEAD"]);
    let range_expr = format!("{tip_a} :: {tip_b}");

    let split_all = run_taxis_ok(
        &repo,
        &[
            "--json", "view", "commits", "--revset", "all()", "-n", "100",
        ],
    );
    let split_anc = run_taxis_ok(
        &repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            "ancestors(@)",
            "-n",
            "100",
        ],
    );
    let split_rng = run_taxis_ok(
        &repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            &range_expr,
            "-n",
            "100",
        ],
    );
    let split_files = run_taxis_ok(
        &repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            "all()",
            "--fileset",
            "root:mod_b",
            "-n",
            "100",
        ],
    );

    fs::remove_dir_all(repo.join(".git/objects/info/commit-graphs")).expect("remove split graphs");

    let odb_all = run_taxis_ok(
        &repo,
        &[
            "--json", "view", "commits", "--revset", "all()", "-n", "100",
        ],
    );
    let odb_anc = run_taxis_ok(
        &repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            "ancestors(@)",
            "-n",
            "100",
        ],
    );
    let odb_rng = run_taxis_ok(
        &repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            &range_expr,
            "-n",
            "100",
        ],
    );
    let odb_files = run_taxis_ok(
        &repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            "all()",
            "--fileset",
            "root:mod_b",
            "-n",
            "100",
        ],
    );

    assert_eq!(split_all, odb_all);
    assert_eq!(split_anc, odb_anc);
    assert_eq!(split_rng, odb_rng);
    assert_eq!(split_files, odb_files);

    let _ = fs::remove_dir_all(&repo);
}
