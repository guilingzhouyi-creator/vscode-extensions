//! Integration Test: Agent Composite Primitives (`preflight`, `diff --format ast-summary`, `schema`)
//! File Path: tests/rust/test_agent_primitives.rs

use crate::cli_harness::{provision_dev_repo, scratch_scoped_dir};
use std::fs;
use std::process::Command;

#[test]
fn agent_preflight_ast_summary_diff_and_schema() {
    let dir = scratch_scoped_dir("agent-primitives", "preflight-ast-schema");
    provision_dev_repo(dir.path());
    fs::create_dir_all(dir.path().join("fractal-git/src")).expect("mkdir");

    // 1. Seed initial Rust file and commit
    fs::write(
        dir.path().join("fractal-git/src/calc.rs"),
        "pub fn compute_sum(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )
    .expect("write calc.rs");
    let add_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["add", "fractal-git/src/calc.rs"])
        .output()
        .expect("add");
    assert!(add_out.status.success());

    let commit_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args([
            "commit",
            "-m",
            "feat(fractal-git): seed calc module\n\n[Project]\nfractal-git\n\n[Why]\nSeed initial calc baseline for AST diff comparison.\n\n[Added]\n- fractal-git/src/calc.rs (compute_sum)\n\n[Changed]\n- fractal-git/src/calc.rs\n\n[Verification]\nVerified compute_sum in fractal-git/src/calc.rs via test_agent_primitives.",
        ])
        .output()
        .expect("commit");
    assert!(commit_out.status.success(), "{:?}", commit_out);

    // 2. Edit calc.rs (new exported fn + broken TS file to confirm graceful AST fallback)
    fs::write(
        dir.path().join("fractal-git/src/calc.rs"),
        "pub fn compute_sum(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn compute_mul(a: i32, b: i32) -> i32 {\n    if a == 0 { return 0; }\n    a * b\n}\n",
    )
    .expect("update calc.rs");
    fs::write(
        dir.path().join("fractal-git/src/broken.ts"),
        "export function broken( { return ;;",
    )
    .expect("write broken.ts");
    let add2 = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["add", "fractal-git/src/broken.ts"])
        .output()
        .expect("add broken.ts");
    assert!(add2.status.success());

    // 3. Test `diff --format ast-summary --json` across worktree and staged
    let ast_diff = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "diff", "--format", "ast-summary"])
        .output()
        .expect("ast diff");
    assert!(ast_diff.status.success(), "{:?}", ast_diff);
    let diff_json: serde_json::Value =
        serde_json::from_slice(&ast_diff.stdout).expect("valid ast diff JSON");
    assert_eq!(diff_json["format"], "ast-summary");
    let calc_entry = diff_json["files"]
        .as_array()
        .expect("files array")
        .iter()
        .find(|f| f["path"] == "fractal-git/src/calc.rs")
        .expect("calc.rs summary present");
    if cfg!(feature = "ast-gate") {
        assert_eq!(calc_entry["exported_delta"], 1);
        assert_eq!(calc_entry["functions_after"], 2);
        assert_eq!(calc_entry["parse_mode"], "ast");
    } else {
        assert_eq!(calc_entry["parse_mode"], "line-fallback");
        assert!(calc_entry["lines_after"].as_u64().unwrap_or(0) >= 2);
    }

    // Staged broken.ts still succeeds cleanly without crashing
    let ast_staged = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "diff", "--cached", "--format=ast-summary"])
        .output()
        .expect("ast diff staged");
    assert!(ast_staged.status.success());
    let staged_json: serde_json::Value =
        serde_json::from_slice(&ast_staged.stdout).expect("valid staged ast JSON");
    assert!(staged_json["file_count"].as_u64().unwrap_or(0) >= 1);

    // 4. Test `preflight --claim` by agent-1, then collision rejection by agent-2
    let pre1 = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args([
            "--json",
            "preflight",
            "--scope",
            "fractal-git/src",
            "--file",
            "fractal-git/src/calc.rs",
            "--agent",
            "agent-1",
            "--claim",
            "--ttl",
            "120",
        ])
        .output()
        .expect("preflight claim agent-1");
    assert!(
        pre1.status.success(),
        "preflight claim failed: {}",
        String::from_utf8_lossy(&pre1.stdout)
    );
    let pre1_json: serde_json::Value =
        serde_json::from_slice(&pre1.stdout).expect("preflight 1 JSON");
    assert_eq!(pre1_json["ok"], true);
    assert!(pre1_json["blackboard"]["claimed"].is_object());
    assert!(pre1_json["status"]["total_changes"].as_u64().unwrap_or(0) >= 1);

    let pre2 = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args([
            "--json",
            "preflight",
            "--scope",
            "fractal-git/src",
            "--file",
            "fractal-git/src/calc.rs",
            "--agent",
            "agent-2",
            "--claim",
        ])
        .output()
        .expect("preflight claim agent-2 collision");
    assert_eq!(pre2.status.code(), Some(1));
    let pre2_json: serde_json::Value =
        serde_json::from_slice(&pre2.stdout).expect("preflight collision JSON");
    assert_eq!(pre2_json["ok"], false);
    assert_eq!(pre2_json["tag"], "[VERIFY_FAIL]");

    // 5. Test `taxis schema --json`
    let schema_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "--compact", "schema", "--group", "verify"])
        .output()
        .expect("taxis schema");
    assert!(schema_out.status.success());
    let schema_json: serde_json::Value =
        serde_json::from_slice(&schema_out.stdout).expect("schema JSON");
    assert_eq!(schema_json["ok"], true);
    assert!(schema_json["total_commands"].as_u64().unwrap_or(0) >= 96);
}
