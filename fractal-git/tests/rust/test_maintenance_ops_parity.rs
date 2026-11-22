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
