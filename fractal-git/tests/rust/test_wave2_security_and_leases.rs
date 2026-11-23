//! Module: tests::test_wave2_security_and_leases — Wave 2B Adversarial Security & Lease Suite
//! File Path: tests/rust/test_wave2_security_and_leases.rs
//! Architecture Role: Exercises Wave 2B security boundaries against the compiled `taxis` binary:
//!   authority verification without config-only bypass, promotion reject/verify_exec isolation,
//!   Strict `--bypass-message-guard`, DiffBounds hook enforcement + admission ledger recording,
//!   cross-card blackboard claims/force/impersonation/worktree --full/preflight fail-closed,
//!   and case-insensitive `.GIT`/`.TAXIS` + symlink/junction containment.
//! Dependencies & Triggers: Included via `tests/rust/test_kernel_strict_bypasses.rs`.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use crate::branch_test_fixtures::{
    cascade_checkout, compliant_kernel_msg, init_strict_repo_with_main_seed, run_taxis_with_auth,
    TEST_AUTHORITY_HEX,
};
use crate::cli_harness::{run_taxis, test_temp_dir};

pub(crate) fn run_taxis_with_env(
    cwd: &Path,
    args: &[&str],
    auth_secret: Option<&str>,
    agent_id: Option<&str>,
) -> Output {
    let bin = env!("CARGO_BIN_EXE_taxis");
    let mut cmd = Command::new(bin);
    cmd.current_dir(cwd)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Taxis Harness")
        .env("GIT_AUTHOR_EMAIL", "harness@taxis.local")
        .env("GIT_COMMITTER_NAME", "Taxis Harness")
        .env("GIT_COMMITTER_EMAIL", "harness@taxis.local");
    match auth_secret {
        Some(secret) => {
            cmd.env("TAXIS_AUTHORITY_SECRET", secret);
        }
        None => {
            cmd.env_remove("TAXIS_AUTHORITY_SECRET");
        }
    }
    match agent_id {
        Some(agent) => {
            cmd.env("TAXIS_AGENT_ID", agent);
        }
        None => {
            cmd.env_remove("TAXIS_AGENT_ID");
        }
    }
    cmd.env_remove("TAXIS_AUTHORITY_TOKEN");
    cmd.output().expect("spawn taxis binary")
}

#[test]
fn wave2b_authority_issue_blocks_config_only_and_accepts_token_or_env() {
    let tmp = test_temp_dir("fgt_w2_auth_issue_");
    let repo = tmp.path();

    let init = run_taxis_with_auth(
        repo,
        &["init", "--dev", "--authority-secret", TEST_AUTHORITY_HEX],
        None,
    );
    assert!(
        init.status.success(),
        "init with --authority-secret failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );

    // Config-only secret without env or --token must be blocked.
    let blocked = run_taxis_with_env(
        repo,
        &["authority", "issue", "--subject", "dev"],
        None,
        None,
    );
    assert!(
        !blocked.status.success(),
        "authority issue with config-only secret must fail without env or --token"
    );

    // With TAXIS_AUTHORITY_SECRET matching pinned config -> succeeds and issues a valid token.
    let issued = run_taxis_with_env(
        repo,
        &["--json", "authority", "issue", "--subject", "supervisor"],
        Some(TEST_AUTHORITY_HEX),
        None,
    );
    assert!(
        issued.status.success(),
        "authority issue with matching env failed: {}",
        String::from_utf8_lossy(&issued.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&issued.stdout).expect("parse authority issue JSON");
    let token = parsed["token"]
        .as_str()
        .expect("token string in authority issue JSON");

    // Presenting --token without TAXIS_AUTHORITY_SECRET env also passes human proof check.
    let reissued = run_taxis_with_env(
        repo,
        &[
            "authority",
            "issue",
            "--subject",
            "worker",
            "--token",
            token,
        ],
        None,
        None,
    );
    assert!(
        reissued.status.success(),
        "authority issue with valid --token failed: {}",
        String::from_utf8_lossy(&reissued.stderr)
    );
}

#[test]
fn wave2b_promotion_reject_requires_auth_and_blocks_verify_exec_receipt() {
    let tmp = test_temp_dir("fgt_w2_promo_sec_");
    let repo = tmp.path();

    let init = run_taxis_with_auth(
        repo,
        &["init", "--dev", "--authority-secret", TEST_AUTHORITY_HEX],
        None,
    );
    assert!(init.status.success());

    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    let (probe_rel, probe_body) = if cfg!(feature = "ast-gate") {
        (
            "src/lib_probe.rs",
            "//! Probe module.\n\n/// Doubles input.\npub fn probe_double(x: u32) -> u32 {\n    let doubled = x.saturating_mul(2);\n    doubled.saturating_add(1)\n}\n",
        )
    } else {
        (
            "src/probe_helper.py",
            "\"\"\"Probe module.\"\"\"\n\n\ndef probe_double(value: int) -> int:\n    \"\"\"Doubles input safely.\"\"\"\n    doubled = value * 2\n    return doubled + 1\n",
        )
    };
    fs::write(repo.join(probe_rel), probe_body).expect("write probe file");
    assert!(run_taxis(repo, &["add", probe_rel]).status.success());
    let msg = compliant_kernel_msg("feat(core): add probe helper", "probe_double");
    let committed = run_taxis_with_auth(
        repo,
        &["--json", "commit", "-m", &msg],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        committed.status.success(),
        "commit failed: {}",
        String::from_utf8_lossy(&committed.stderr)
    );
    let commit_json: serde_json::Value =
        serde_json::from_slice(&committed.stdout).expect("commit json");
    let candidate_oid = commit_json["commit_oid"]
        .as_str()
        .expect("candidate commit_oid");

    // 1. `verify --exec` receipt must never be accepted for trunk promotion.
    let exec_cmd = if cfg!(windows) {
        "cmd /c exit 0"
    } else {
        "true"
    };
    let vexec = run_taxis_with_auth(
        repo,
        &["verify", "--exec", exec_cmd],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        vexec.status.success(),
        "verify --exec failed: {}",
        String::from_utf8_lossy(&vexec.stderr)
    );
    let exec_promo = run_taxis_with_auth(
        repo,
        &[
            "promotion",
            "request",
            "--candidate",
            candidate_oid,
            "--require-receipt",
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        !exec_promo.status.success(),
        "promotion request must reject verify --exec receipts"
    );

    // 2. Seal real Fractal Audit Tree and stage promotion candidate.
    let audit_run = run_taxis_with_auth(
        repo,
        &[
            "audit",
            "run",
            "--git-dir",
            &repo.join(".taxis").to_string_lossy(),
            "--sync",
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        audit_run.status.success(),
        "audit run failed: {}",
        String::from_utf8_lossy(&audit_run.stderr)
    );
    let staged = run_taxis_with_auth(
        repo,
        &[
            "promotion",
            "request",
            "--candidate",
            candidate_oid,
            "--require-audit-tree",
            "--agent",
            "agent-w2",
            "--score",
            "92.0",
            "--cai",
            "90.0",
            "--ci-lower",
            "85.0",
            "--summary",
            "Verified clean audit tree candidate",
        ],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(
        staged.status.success(),
        "promotion request with sealed audit tree failed: {}\n{}",
        String::from_utf8_lossy(&staged.stdout),
        String::from_utf8_lossy(&staged.stderr)
    );

    // 3. Unauthenticated `promotion reject` must be rejected.
    let unauth_reject = run_taxis_with_env(
        repo,
        &[
            "promotion",
            "reject",
            "--operator",
            "spoof",
            "--reason",
            "unauth attempt",
        ],
        None,
        None,
    );
    assert!(
        !unauth_reject.status.success(),
        "unauthenticated promotion reject MUST fail"
    );

    // 4. Authenticated `promotion reject` succeeds.
    let auth_reject = run_taxis_with_env(
        repo,
        &[
            "promotion",
            "reject",
            "--operator",
            "reviewer",
            "--reason",
            "needs additional coverage",
        ],
        Some(TEST_AUTHORITY_HEX),
        None,
    );
    assert!(
        auth_reject.status.success(),
        "authenticated promotion reject failed: {}",
        String::from_utf8_lossy(&auth_reject.stderr)
    );
}

#[test]
fn wave2b_strict_bypass_message_guard_blocked_without_human_authority() {
    let tmp = test_temp_dir("fgt_w2_strict_bypass_msg_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);

    cascade_checkout(repo, "integration", "integration");
    cascade_checkout(repo, "fractal-git", "cell/fractal-git/main");
    cascade_checkout(repo, "k1", "cell/fractal-git/card/k1/main");
    cascade_checkout(repo, "worker-1", "cell/fractal-git/card/k1/sub/worker-1");

    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    let body = "//! Bypass probe.\n\npub fn bypass_a() -> u32 { 1 }\npub fn bypass_b() -> u32 { 2 }\npub fn bypass_c() -> u32 { 3 }\npub fn bypass_d() -> u32 { 4 }\n";
    fs::write(repo.join("src/bypass.rs"), body).expect("write src/bypass.rs");
    assert!(run_taxis(repo, &["add", "src/bypass.rs"]).status.success());

    let unauth = run_taxis_with_env(
        repo,
        &[
            "commit",
            "--bypass-message-guard",
            "--reason",
            "unauthenticated bypass reason for emergency",
            "-m",
            "wip commit",
        ],
        None,
        None,
    );
    assert!(
        !unauth.status.success(),
        "unauthenticated --bypass-message-guard under Strict vault MUST fail"
    );

    let auth = run_taxis_with_env(
        repo,
        &[
            "commit",
            "--bypass-message-guard",
            "--reason",
            "verified operator emergency bypass test",
            "-m",
            "wip commit",
        ],
        Some(TEST_AUTHORITY_HEX),
        None,
    );
    assert!(
        auth.status.success(),
        "authenticated --bypass-message-guard failed: {}\n{}",
        String::from_utf8_lossy(&auth.stdout),
        String::from_utf8_lossy(&auth.stderr)
    );
}
