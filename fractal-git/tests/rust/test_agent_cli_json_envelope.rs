//! Integration Test: Structured JSON Error Envelopes, `--compact`, & Write Command JSON Outputs
//! File Path: tests/rust/test_agent_cli_json_envelope.rs

use crate::cli_harness::{provision_dev_repo, scratch_scoped_dir};
use std::fs;
use std::process::{Command, Output};

fn run_taxis_raw(repo: &std::path::Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_taxis"));
    cmd.current_dir(repo).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn taxis binary")
}

#[test]
fn agent_json_error_envelopes_and_compact_mode() {
    let dir = scratch_scoped_dir("agent-json-env", "errors-and-writes");
    provision_dev_repo(dir.path());

    // 1. Usage error with --json + --compact emits single-line structured JSON with exit code 129
    let bad_add = run_taxis_raw(dir.path(), &["--json", "--compact", "add"], &[]);
    assert_eq!(bad_add.status.code(), Some(129));
    let out_str = String::from_utf8_lossy(&bad_add.stdout);
    assert!(
        !out_str.trim().contains('\n'),
        "compact JSON must be single-line: {out_str}"
    );
    let err_json: serde_json::Value =
        serde_json::from_str(out_str.trim()).expect("valid JSON on usage error");
    assert_eq!(err_json["engine"], "taxis");
    assert_eq!(err_json["ok"], false);
    assert_eq!(err_json["exit_code"], 129);
    assert_eq!(err_json["tag"], "[USAGE]");

    // 2. Policy / dispatch rejection with TAXIS_FORMAT=json env var works without --json flag
    let unknown_cmd = run_taxis_raw(
        dir.path(),
        &["definitely-not-a-command"],
        &[("TAXIS_FORMAT", "json"), ("TAXIS_COMPACT", "1")],
    );
    assert_eq!(unknown_cmd.status.code(), Some(1));
    let rej_json: serde_json::Value = serde_json::from_slice(&unknown_cmd.stdout)
        .expect("valid JSON on TAXIS_FORMAT=json reject");
    assert_eq!(rej_json["ok"], false);
    assert_eq!(rej_json["exit_code"], 1);

    // 3. Stage add / commit / checkout / mv / rm emit structured JSON
    fs::create_dir_all(dir.path().join("fractal-git")).expect("mkdir fractal-git");
    fs::write(dir.path().join("fractal-git/hello.rs"), "pub fn hi() {}\n").expect("write sample");
    let add_out = run_taxis_raw(dir.path(), &["--json", "add", "fractal-git/hello.rs"], &[]);
    assert!(add_out.status.success(), "add failed: {:?}", add_out);
    let add_json: serde_json::Value =
        serde_json::from_slice(&add_out.stdout).expect("valid JSON from add");
    assert_eq!(add_json["ok"], true);
    assert_eq!(add_json["operation"], "add");
    assert_eq!(add_json["tracked_count"], 1);

    let commit_out = run_taxis_raw(
        dir.path(),
        &[
            "--json",
            "commit",
            "-m",
            "feat(fractal-git): add hello module\n\n[Project]\nfractal-git\n\n[Why]\nVerify JSON commit output.\n\n[Added]\n- fractal-git/hello.rs\n\n[Changed]\n- fractal-git/hello.rs\n\n[Verification]\nIntegration test.",
        ],
        &[],
    );
    assert!(
        commit_out.status.success(),
        "commit failed: {:?}",
        commit_out
    );
    let commit_json: serde_json::Value =
        serde_json::from_slice(&commit_out.stdout).expect("valid JSON from commit");
    assert_eq!(commit_json["ok"], true);
    assert_eq!(commit_json["status"], "committed");

    let co_bad = run_taxis_raw(
        dir.path(),
        &["--json", "checkout", "-b", "cell/c1/card/k1/main"],
        &[],
    );
    assert_eq!(co_bad.status.code(), Some(1));
    let co_bad_json: serde_json::Value =
        serde_json::from_slice(&co_bad.stdout).expect("valid JSON on topology breach");
    assert_eq!(co_bad_json["ok"], false);
    assert_eq!(co_bad_json["tag"], "[VERIFY_FAIL]");

    let co_out = run_taxis_raw(
        dir.path(),
        &["--json", "checkout", "-b", "integration"],
        &[],
    );
    assert!(co_out.status.success(), "checkout failed: {:?}", co_out);
    let co_json: serde_json::Value =
        serde_json::from_slice(&co_out.stdout).expect("valid JSON from checkout");
    assert_eq!(co_json["ok"], true);
    assert_eq!(co_json["operation"], "checkout");
    assert_eq!(co_json["branch"], "integration");

    let mv_out = run_taxis_raw(
        dir.path(),
        &[
            "--json",
            "mv",
            "fractal-git/hello.rs",
            "fractal-git/greet.rs",
        ],
        &[],
    );
    assert!(mv_out.status.success(), "mv failed: {:?}", mv_out);
    let mv_json: serde_json::Value =
        serde_json::from_slice(&mv_out.stdout).expect("valid JSON from mv");
    assert_eq!(mv_json["ok"], true);
    assert_eq!(mv_json["operation"], "mv");
    assert_eq!(mv_json["destination"], "fractal-git/greet.rs");

    let rm_out = run_taxis_raw(dir.path(), &["--json", "rm", "fractal-git/greet.rs"], &[]);
    assert!(rm_out.status.success(), "rm failed: {:?}", rm_out);
    let rm_json: serde_json::Value =
        serde_json::from_slice(&rm_out.stdout).expect("valid JSON from rm");
    assert_eq!(rm_json["ok"], true);
    assert_eq!(rm_json["operation"], "rm");
}
