//! Integration Suite: Dual-Track Arbitrary Extension Taxonomy & Normal-Mode Opt-In Policy Vault.
//! File Path: tests/rust/test_custom_hooks_and_taxonomy.rs

use std::fs;
use std::path::Path;
use std::process::Output;

use fg_core::models::{AuditTreatment, BranchEnforcementTier, ProjectionTreatment};
use fg_topology::{PolicyVaultState, PolicyVaultStore};

use crate::cli_harness::{scratch_scoped_dir, taxis_cmd_in};

const TEST_SECRET_HEX: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

fn run_taxis_secret(cwd: &Path, args: &[&str], secret: Option<&str>) -> Output {
    let mut cmd = taxis_cmd_in(cwd, args);
    cmd.env("TAXIS_NO_DAEMON", "1");
    if let Some(val) = secret {
        cmd.env("TAXIS_AUTHORITY_SECRET", val);
    }
    cmd.output().expect("spawn taxis CLI")
}

fn assert_ok(out: &Output, label: &str) {
    assert!(
        out.status.success(),
        "{label} expected exit 0, got {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn assert_err(out: &Output, label: &str) {
    assert!(
        !out.status.success(),
        "{label} expected non-zero exit, got 0\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write_repo_file(repo: &Path, rel: &str, body: &str) {
    let target = repo.join(rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(target, body).expect("write repo file");
}

#[test]
fn dual_track_arbitrary_extension_registration_and_inspect() {
    let guard = scratch_scoped_dir("custom_hooks_tax", "dual_track_ext");
    let repo = guard.path();
    assert_ok(
        &run_taxis_secret(
            repo,
            &["init", "--dev", "--strict", "--lock-policy"],
            Some(TEST_SECRET_HEX),
        ),
        "taxis init strict",
    );
    assert_ok(
        &run_taxis_secret(
            repo,
            &["config", "core.authoritysecret", TEST_SECRET_HEX],
            Some(TEST_SECRET_HEX),
        ),
        "pin authoritysecret",
    );

    assert_ok(
        &run_taxis_secret(
            repo,
            &[
                "policy",
                "ext",
                "set",
                ".proto",
                "--kind",
                "source",
                "--audit",
                "secret",
                "--projection",
                "shared-ro",
                "--dialect",
                "config",
            ],
            Some(TEST_SECRET_HEX),
        ),
        "register .proto dual-track rule",
    );
    assert_ok(
        &run_taxis_secret(
            repo,
            &[
                "policy",
                "ext",
                "set",
                "exact:BUILD.bazel",
                "--kind",
                "doc",
                "--projection",
                "virtual",
            ],
            Some(TEST_SECRET_HEX),
        ),
        "register exact:BUILD.bazel virtual rule",
    );

    let proto_out = run_taxis_secret(
        repo,
        &["policy", "ext", "inspect", "api/order.proto", "--json"],
        None,
    );
    assert_ok(&proto_out, "inspect api/order.proto");
    let proto_json: serde_json::Value =
        serde_json::from_slice(&proto_out.stdout).expect("proto json");
    assert_eq!(proto_json["kind"], "source");
    assert_eq!(proto_json["audit_treatment"], "secret");
    assert_eq!(proto_json["projection_treatment"], "shared-ro");
    assert_eq!(proto_json["dialect"], "config");
    assert_eq!(proto_json["has_explicit_override"], true);
    assert_eq!(proto_json["allow_in_agent_projection"], false);

    let bazel_out = run_taxis_secret(
        repo,
        &["policy", "ext", "inspect", "svc/BUILD.bazel", "--json"],
        None,
    );
    assert_ok(&bazel_out, "inspect svc/BUILD.bazel");
    let bazel_json: serde_json::Value =
        serde_json::from_slice(&bazel_out.stdout).expect("bazel json");
    assert_eq!(bazel_json["kind"], "doc");
    assert_eq!(bazel_json["projection_treatment"], "virtual");
    assert_eq!(bazel_json["has_explicit_override"], true);
    assert_eq!(bazel_json["allow_in_agent_projection"], false);

    let PolicyVaultState::Sealed(loaded) = PolicyVaultStore::load_state(&repo.join(".taxis"))
    else {
        panic!("expected sealed TXPF v4 vault");
    };
    let index = loaded.payload.file_taxonomy.compile_index();
    let proto_fast = index.classify_path("api/order.proto", false);
    assert_eq!(
        proto_fast.audit_treatment,
        AuditTreatment::SecretAndConflict
    );
    assert_eq!(
        proto_fast.projection_treatment,
        ProjectionTreatment::SharedReadOnly
    );
    let bazel_fast = index.classify_path("svc/BUILD.bazel", false);
    assert_eq!(
        bazel_fast.projection_treatment,
        ProjectionTreatment::VirtualOnly
    );
}

#[test]
fn normal_mode_opt_in_vault_fires_custom_hooks_via_real_cli() {
    let guard = scratch_scoped_dir("custom_hooks_tax", "normal_opt_in");
    let repo = guard.path();
    assert_ok(
        &run_taxis_secret(repo, &["init", "--dev", "--normal"], None),
        "taxis init normal",
    );

    let git_dir = repo.join(".taxis");
    assert!(matches!(
        PolicyVaultStore::load_state(&git_dir),
        PolicyVaultState::UninitializedExternal
    ));

    write_repo_file(repo, "src/hello.rs", "pub fn hi() -> u32 { 1 }\n");
    assert_ok(
        &run_taxis_secret(repo, &["add", "src/hello.rs"], None),
        "normal add",
    );
    assert_ok(
        &run_taxis_secret(repo, &["commit", "-m", "initial normal commit"], None),
        "normal commit without vault",
    );

    // Opt into TXPF v4 policy vault in RepoMode::Normal via real CLI commands.
    assert_ok(
        &run_taxis_secret(
            repo,
            &["config", "core.authoritysecret", TEST_SECRET_HEX],
            Some(TEST_SECRET_HEX),
        ),
        "pin authoritysecret in normal repo",
    );
    assert_ok(
        &run_taxis_secret(
            repo,
            &[
                "policy",
                "init",
                "--branch-tier",
                "native",
                "--commit-tier",
                "native",
            ],
            Some(TEST_SECRET_HEX),
        ),
        "normal opt-in taxis policy init",
    );
    let PolicyVaultState::Sealed(loaded) = PolicyVaultStore::load_state(&git_dir) else {
        panic!("expected opt-in Normal vault to load as Sealed");
    };
    assert_eq!(loaded.payload.branch_floor, BranchEnforcementTier::Native);

    assert_ok(
        &run_taxis_secret(
            repo,
            &[
                "policy",
                "hook",
                "add",
                "--id",
                "normal-pre-stage",
                "--phase",
                "pre-stage",
                "--rule",
                "forbid-path-prefix",
                "--pattern",
                "blocked/",
            ],
            Some(TEST_SECRET_HEX),
        ),
        "register normal pre-stage hook via CLI",
    );
    assert_ok(
        &run_taxis_secret(
            repo,
            &[
                "policy",
                "hook",
                "add",
                "--id",
                "normal-pre-commit",
                "--phase",
                "pre-commit",
                "--rule",
                "require-trailer",
                "--pattern",
                "Signed-off-by:",
            ],
            Some(TEST_SECRET_HEX),
        ),
        "register normal pre-commit trailer hook via CLI",
    );

    write_repo_file(repo, "blocked/secret.txt", "nope\n");
    assert_err(
        &run_taxis_secret(repo, &["add", "blocked/secret.txt"], None),
        "normal opt-in pre-stage hook must block blocked/",
    );

    write_repo_file(repo, "src/clean.rs", "pub fn ok() -> u32 { 2 }\n");
    assert_ok(
        &run_taxis_secret(repo, &["add", "src/clean.rs"], None),
        "clean normal add",
    );
    assert_err(
        &run_taxis_secret(
            repo,
            &["commit", "-m", "normal commit missing trailer"],
            None,
        ),
        "normal CLI commit must fire opt-in pre-commit hook and reject missing trailer",
    );
    assert_ok(
        &run_taxis_secret(
            repo,
            &[
                "commit",
                "-m",
                "normal commit with trailer\n\nSigned-off-by: Dev <dev@local>",
            ],
            None,
        ),
        "normal CLI commit succeeds when Signed-off-by trailer is present",
    );
    assert_ok(
        &run_taxis_secret(repo, &["diagnostics", "config", "--json"], None),
        "diagnostics config accessible in RepoMode::Normal",
    );
}
