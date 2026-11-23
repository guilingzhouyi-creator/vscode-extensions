//! Module: tests::test_wave2_leases_and_bounds — Wave 2B Blackboard Lease Isolation Tests
//! File Path: tests/rust/test_wave2_leases_and_bounds.rs
//! Architecture Role: Verifies cross-card blackboard lease conflict enforcement, preflight claim
//!   blocking, `worktree add --full` contention denial, impersonation & unauthenticated `--force`
//!   rejection, and fail-closed corrupt blackboard handling.
//! Dependencies & Triggers: Included via `tests/rust/test_kernel_strict_bypasses.rs`.
//! Responsibilities: Adversarial multi-card lease isolation verification.
//! Exit Semantics & Design Rationale: Fails test binary on any cross-card lease bypass.

use std::fs;

use super::test_wave2_security_and_leases::run_taxis_with_env;
use crate::branch_test_fixtures::{
    cascade_checkout, init_strict_repo_with_main_seed, TEST_AUTHORITY_HEX,
};
use crate::cli_harness::{run_taxis, test_temp_dir};

#[test]
fn wave2b_blackboard_cross_card_force_impersonation_worktree_and_preflight() {
    let tmp = test_temp_dir("fgt_w2_blackboard_sec_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    cascade_checkout(repo, "integration", "integration");
    cascade_checkout(repo, "fractal-git", "cell/fractal-git/main");
    cascade_checkout(repo, "k1", "cell/fractal-git/card/k1/main");
    cascade_checkout(repo, "agent-a", "cell/fractal-git/card/k1/sub/agent-a");

    let claim_k1 = run_taxis_with_env(
        repo,
        &[
            "blackboard",
            "claim",
            "--agent",
            "agent-a",
            "--file",
            "src/shared.rs",
            "--scope",
            "*",
            "--ttl",
            "300",
        ],
        None,
        Some("agent-a"),
    );
    assert!(
        claim_k1.status.success(),
        "card k1 claim failed: {}",
        String::from_utf8_lossy(&claim_k1.stderr)
    );

    // Create second card k2 and try cross-card colliding claim + preflight --claim + worktree --full.
    assert!(run_taxis(repo, &["checkout", "cell/fractal-git/main"])
        .status
        .success());
    cascade_checkout(repo, "k2", "cell/fractal-git/card/k2/main");
    cascade_checkout(repo, "agent-b", "cell/fractal-git/card/k2/sub/agent-b");

    let cross_card_claim = run_taxis_with_env(
        repo,
        &[
            "blackboard",
            "claim",
            "--agent",
            "agent-b",
            "--file",
            "src/shared.rs",
            "--scope",
            "*",
            "--ttl",
            "300",
        ],
        None,
        Some("agent-b"),
    );
    assert!(
        !cross_card_claim.status.success(),
        "cross-card claim collision on src/shared.rs MUST be blocked"
    );

    let preflight_claim = run_taxis_with_env(
        repo,
        &[
            "preflight",
            "--claim",
            "--agent",
            "agent-b",
            "--file",
            "src/shared.rs",
            "--scope",
            "src/shared.rs",
        ],
        None,
        Some("agent-b"),
    );
    assert!(
        !preflight_claim.status.success(),
        "preflight --claim on cross-card claimed path MUST be blocked"
    );

    assert!(
        run_taxis(repo, &["checkout", "cell/fractal-git/card/k2/main"])
            .status
            .success()
    );
    let wt_full = run_taxis_with_env(
        repo,
        &[
            "worktree",
            "add",
            "wt-full-conflict",
            "--cascade",
            "worker-full",
            "--full",
        ],
        None,
        Some("agent-b"),
    );
    assert!(
        !wt_full.status.success(),
        "worktree add --full must be blocked when another agent holds an active lease"
    );
    assert!(
        !repo.join("wt-full-conflict").exists(),
        "blocked worktree add --full must leave zero residue"
    );

    // Return HEAD to card k1 before testing card k1 lease release ownership and --force.
    assert!(
        run_taxis(repo, &["checkout", "cell/fractal-git/card/k1/main"])
            .status
            .success()
    );
    // Impersonation and unauthenticated --force on release must be rejected.
    let impersonate = run_taxis_with_env(
        repo,
        &[
            "blackboard",
            "release",
            "--card",
            "k1",
            "--agent",
            "agent-a",
        ],
        None,
        None,
    );
    assert!(
        !impersonate.status.success(),
        "release --agent agent-a without TAXIS_AGENT_ID or sub/agent-a HEAD MUST be blocked"
    );

    let unauth_force = run_taxis_with_env(
        repo,
        &[
            "blackboard",
            "release",
            "--card",
            "k1",
            "--agent",
            "agent-a",
            "--force",
        ],
        None,
        Some("agent-b"),
    );
    assert!(
        !unauth_force.status.success(),
        "blackboard release --force without verified human authority MUST be blocked"
    );

    let auth_force = run_taxis_with_env(
        repo,
        &[
            "blackboard",
            "release",
            "--card",
            "k1",
            "--agent",
            "agent-a",
            "--force",
        ],
        Some(TEST_AUTHORITY_HEX),
        None,
    );
    assert!(
        auth_force.status.success(),
        "authenticated blackboard release --force failed: {}",
        String::from_utf8_lossy(&auth_force.stderr)
    );

    // Corrupt blackboard JSON must fail closed when `preflight --claim` is invoked.
    let corrupt_bb = repo.join(".taxis/blackboard/corrupt.intent.json");
    fs::create_dir_all(corrupt_bb.parent().expect("bb parent")).expect("mkdir blackboard");
    fs::write(&corrupt_bb, "{corrupt json").expect("write corrupt intent json");
    let corrupt_preflight = run_taxis_with_env(
        repo,
        &[
            "preflight",
            "--claim",
            "--agent",
            "agent-b",
            "--file",
            "src/clean.rs",
        ],
        None,
        Some("agent-b"),
    );
    assert!(
        !corrupt_preflight.status.success(),
        "preflight --claim MUST fail closed on corrupt blackboard JSON"
    );
}
