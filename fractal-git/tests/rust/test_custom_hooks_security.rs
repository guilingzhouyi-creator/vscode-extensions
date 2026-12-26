//! Integration Suite: Constrained Custom Hook Adversarial Security (Declarative, SM3 Tamper
//!   Pinning under Advisory Mode, Authority Secret Stripping, CommitMsg & Layer 0 Precedence).
//! File Path: tests/rust/test_custom_hooks_security.rs

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Output;
use std::sync::Arc;

use fg_core::models::{
    is_forbidden_env_key, ActorIdentity, CustomHookFailureMode, CustomHookRegistry,
    CustomHookRuntime, CustomHookSpec, DeclarativeRuleKind, FileTaxonomyPolicy, HookPhase,
    HookTierFilter, HygieneProfile, ProjectionTier, TaxisPolicy, DEFAULT_CUSTOM_HOOK_TIMEOUT_MS,
    MAX_CUSTOM_HOOK_OUTPUT_BYTES,
};
use fg_gate::{HookContext, HookPipeline, HookTier, WorktreeScopeHook, WorktreeScopeInput};
use fg_topology::ScopeProjection;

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

fn run_ok_secret(cwd: &Path, args: &[&str], secret: Option<&str>, label: &str) {
    assert_ok(&run_taxis_secret(cwd, args, secret), label);
}

fn run_err_secret(cwd: &Path, args: &[&str], secret: Option<&str>, label: &str) {
    assert_err(&run_taxis_secret(cwd, args, secret), label);
}

fn pin_test_secret(repo: &Path) {
    run_ok_secret(
        repo,
        &["config", "core.authoritysecret", TEST_SECRET_HEX],
        Some(TEST_SECRET_HEX),
        "pin secret",
    );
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
fn constrained_custom_hooks_enforce_declarative_sm3_pin_and_env_stripping() {
    let guard = scratch_scoped_dir("custom_hooks_sec", "constrained_sec");
    let repo = guard.path();
    run_ok_secret(
        repo,
        &["init", "--dev", "--strict", "--lock-policy"],
        Some(TEST_SECRET_HEX),
        "init strict",
    );
    pin_test_secret(repo);
    assert!(
        is_forbidden_env_key("TAXIS_AUTHORITY_SECRET")
            && is_forbidden_env_key("AWS_SECRET_ACCESS_KEY")
    );
    assert!(!is_forbidden_env_key("CARGO_TERM_COLOR"));

    run_ok_secret(
        repo,
        &[
            "policy",
            "hook",
            "add",
            "--id",
            "block-forbidden",
            "--phase",
            "pre-stage",
            "--rule",
            "forbid-path-prefix",
            "--pattern",
            "forbidden/",
        ],
        Some(TEST_SECRET_HEX),
        "add declarative pre-stage hook",
    );

    write_repo_file(repo, "forbidden/a.rs", "pub fn nope() {}\n");
    write_repo_file(repo, "src/ok.rs", "pub fn ok() -> u32 { 1 }\n");
    run_err_secret(
        repo,
        &["add", "forbidden/a.rs"],
        Some(TEST_SECRET_HEX),
        "block forbidden/a.rs",
    );
    run_ok_secret(
        repo,
        &["add", "src/ok.rs"],
        Some(TEST_SECRET_HEX),
        "pass src/ok.rs",
    );

    // Register with `--mode advisory-warn` to prove FGT-SEC-HOOK-TAMPER ALWAYS fails closed.
    let (script_rel, program, prog_args): (&str, &str, &[&str]) = if cfg!(windows) {
        write_repo_file(
            repo,
            "scripts/check_env.ps1",
            "if ($env:TAXIS_AUTHORITY_SECRET) { Write-Output '{\"verdict\":\"block\",\"reason\":\"SECRET_LEAKED\"}'; exit 1 }\nWrite-Output '{\"verdict\":\"pass\"}'\n",
        );
        (
            "scripts/check_env.ps1",
            "powershell.exe",
            &[
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                "scripts/check_env.ps1",
            ],
        )
    } else {
        write_repo_file(
            repo,
            "scripts/check_env.sh",
            "#!/bin/sh\nif [ -n \"$TAXIS_AUTHORITY_SECRET\" ]; then echo '{\"verdict\":\"block\",\"reason\":\"SECRET_LEAKED\"}'; exit 1; fi\necho '{\"verdict\":\"pass\"}'\n",
        );
        ("scripts/check_env.sh", "sh", &["scripts/check_env.sh"])
    };
    let mut hook_args = vec![
        "policy",
        "hook",
        "add",
        "--id",
        "sm3-env-guard",
        "--phase",
        "pre-stage",
        "--mode",
        "advisory-warn",
        "--program",
        program,
    ];
    for arg in prog_args {
        hook_args.extend(["--arg", arg]);
    }
    hook_args.extend(["--pin-file", script_rel, "--timeout-ms", "15000"]);
    run_ok_secret(
        repo,
        &hook_args,
        Some(TEST_SECRET_HEX),
        "add SM3-pinned advisory hook",
    );

    let list_out = run_taxis_secret(repo, &["policy", "hook", "list", "--json"], None);
    assert_ok(&list_out, "policy hook list --json");
    let list_json: serde_json::Value = serde_json::from_slice(&list_out.stdout).expect("list json");
    let pinned_row = list_json["hooks"]
        .as_array()
        .expect("hooks")
        .iter()
        .find(|r| r["id"] == "sm3-env-guard")
        .expect("row");
    assert_eq!(pinned_row["runtime"]["pinned_path"], script_rel);
    assert_eq!(pinned_row["runtime"]["sm3_pinned"], true);

    write_repo_file(repo, "src/ok2.rs", "pub fn ok2() -> u32 { 2 }\n");
    run_ok_secret(
        repo,
        &["add", "src/ok2.rs"],
        Some(TEST_SECRET_HEX),
        "pinned hook passes before tamper",
    );

    let script_path = repo.join(script_rel);
    let mut bytes = fs::read(&script_path).expect("read pinned script");
    bytes.push(b' ');
    fs::write(&script_path, bytes).expect("tamper 1 byte");

    write_repo_file(repo, "src/ok3.rs", "pub fn ok3() -> u32 { 3 }\n");
    let tampered = run_taxis_secret(repo, &["add", "src/ok3.rs"], Some(TEST_SECRET_HEX));
    assert_err(
        &tampered,
        "tampered SM3-pinned hook must fail closed even under advisory-warn",
    );
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&tampered.stdout),
        String::from_utf8_lossy(&tampered.stderr)
    );
    assert!(
        combined.contains("SM3 digest mismatch") || combined.contains("FGT-SEC-HOOK-TAMPER"),
        "expected SM3 tamper rejection, got:\n{combined}"
    );

    let anom_out = run_taxis_secret(repo, &["diagnostics", "anomalies", "--json"], None);
    assert_ok(&anom_out, "diagnostics anomalies --json");
    let anom_json: serde_json::Value = serde_json::from_slice(&anom_out.stdout).expect("json");
    let traces = anom_json["traces"].as_array().expect("traces array");
    assert!(
        traces
            .iter()
            .any(|row| row["rule_id"] == "FGT-SEC-HOOK-TAMPER"),
        "expected tamper trace: {anom_json}"
    );
}

#[test]
fn commit_msg_phase_require_trailer_fires_on_taxis_commit() {
    let guard = scratch_scoped_dir("custom_hooks_sec", "commit_msg_phase");
    let repo = guard.path();
    run_ok_secret(repo, &["init", "--dev", "--normal"], None, "init normal");
    pin_test_secret(repo);
    run_ok_secret(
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
        "policy init",
    );
    run_ok_secret(
        repo,
        &[
            "policy",
            "hook",
            "add",
            "--id",
            "require-reviewed",
            "--phase",
            "commit-msg",
            "--rule",
            "require-trailer",
            "--pattern",
            "Reviewed-by:",
        ],
        Some(TEST_SECRET_HEX),
        "add commit-msg trailer hook",
    );

    write_repo_file(repo, "src/lib.rs", "pub fn answer() -> u32 { 42 }\n");
    run_ok_secret(repo, &["add", "src/lib.rs"], None, "stage src/lib.rs");
    run_err_secret(
        repo,
        &["commit", "-m", "feat: missing reviewer trailer"],
        None,
        "reject missing Reviewed-by:",
    );
    run_ok_secret(
        repo,
        &[
            "commit",
            "-m",
            "feat: reviewed change\n\nReviewed-by: Alice <alice@example.com>",
        ],
        None,
        "admit Reviewed-by:",
    );
}

#[test]
fn layer0_scope_and_path_jail_cannot_be_overridden_by_layer2_pass() {
    let mut registry = CustomHookRegistry::default();
    registry
        .upsert(CustomHookSpec {
            id: "layer2-always-pass".to_owned(),
            enabled: true,
            phase: HookPhase::PreCommit,
            tier_filter: HookTierFilter::Any,
            target_audit_mask: 0,
            target_projection_mask: 0,
            target_extensions: Vec::new(),
            priority: 10,
            timeout_ms: DEFAULT_CUSTOM_HOOK_TIMEOUT_MS,
            max_output_bytes: MAX_CUSTOM_HOOK_OUTPUT_BYTES,
            failure_mode: CustomHookFailureMode::FailClosed,
            allow_no_verify_skip: false,
            runtime: CustomHookRuntime::InProcessDeclarative {
                kind: DeclarativeRuleKind::ForbidPathPrefix,
                pattern: "never-matches/".to_owned(),
                limit: 0,
            },
        })
        .expect("register layer 2 pass hook");

    let scope_input = WorktreeScopeInput {
        worktree_path: "wt/sub".to_owned(),
        projection_tier: ProjectionTier::SubAgent,
        scope: ScopeProjection::scoped(vec!["src".to_owned()]),
        staged_paths: vec!["outside/escape.rs".to_owned()],
        staged_file_meta: vec![("outside/escape.rs".to_owned(), 32, false)],
        taxonomy: FileTaxonomyPolicy::default(),
        is_strict: true,
    };
    let mut pipeline = HookPipeline::new();
    pipeline.register(Arc::new(WorktreeScopeHook::with_input(scope_input)));

    let actor = ActorIdentity::human("Sec", "sec@local", "layer0-test");
    let policy = TaxisPolicy::strict_default();
    let blobs = BTreeMap::new();
    let out_files = vec!["outside/escape.rs".to_owned()];
    let ctx = HookContext {
        phase: HookPhase::PreCommit,
        tier: HookTier::SubToCard,
        source_ref: "refs/heads/sub",
        target_ref: "refs/heads/card",
        actor: &actor,
        policy: &policy,
        hygiene: Some(HygieneProfile::Strict.default_capabilities()),
        taxonomy: None,
        custom_hooks: Some(&registry),
        staged_files: &out_files,
        commit_message: None,
        work_root: None,
        staged_blobs: Some(&blobs),
    };
    let scope_rep = pipeline
        .evaluate_phase_layered(&ctx, true, None)
        .expect("eval scope");
    assert!(
        scope_rep.blocked,
        "Layer 0 WorktreeScopeHook must block out-of-scope file"
    );
    assert!(
        scope_rep.records.iter().all(|rec| rec.layer == 0),
        "Layer 0 must short-circuit"
    );

    let jail_files = vec!["../escape.rs".to_owned()];
    let jail_ctx = HookContext {
        staged_files: &jail_files,
        ..ctx
    };
    let jail_rep = pipeline
        .evaluate_phase_layered(&jail_ctx, true, None)
        .expect("eval jail");
    assert!(
        jail_rep.blocked,
        "Layer 0 PathJail must block traversal path"
    );
    assert_eq!(jail_rep.records[0].hook_id, "fgt-kernel-path-jail");
    assert_eq!(jail_rep.records[0].layer, 0);
}
