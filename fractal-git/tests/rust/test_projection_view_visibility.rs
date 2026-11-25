//! Integration Tests: Projection Visibility, Query Composition & `taxis view`
//! File Path: tests/rust/test_projection_view_visibility.rs
//! Architecture Role: End-to-end verification of `taxis view [status|tree|explain|commits|layers|op-diff]`
//!   and `taxis log --fileset` across both `Strict` and `Normal` repositories.

use std::fs;
use std::path::Path;

use crate::branch_test_fixtures::{
    compliant_kernel_msg, init_strict_repo_with_main_seed, run_taxis_with_auth, TEST_AUTHORITY_HEX,
};
use crate::cli_harness::{run_taxis, run_taxis_ok, scratch_scoped_dir};
use crate::wave2_fixtures::cascade_to_card;

fn commit_strict_file(repo: &Path, rel_path: &str, body: &str, subject: &str, symbol: &str) {
    let full = repo.join(rel_path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("mkdir parent");
    }
    fs::write(&full, body).expect("write file");
    run_taxis_ok(repo, &["add", rel_path]);
    let msg = compliant_kernel_msg(subject, symbol);
    run_taxis_ok(repo, &["commit", "-m", &msg]);
}

#[test]
fn view_status_tree_explain_commits_layers_and_op_diff_end_to_end() {
    let tmp = scratch_scoped_dir("view-visibility", "strict-repo");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);
    cascade_to_card(repo, "k1");

    commit_strict_file(
        repo,
        "crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\n",
        "feat(alpha): add alpha manifest",
        "alpha",
    );
    commit_strict_file(
        repo,
        "crates/alpha/src/lib.rs",
        "/// Alpha core entry.\npub fn alpha_core() -> i32 {\n    let base = 40;\n    base + 2\n}\n",
        "feat(alpha): add alpha library source",
        "alpha_core",
    );
    commit_strict_file(
        repo,
        "docs/notes.md",
        "# Notes\nArchitecture documentation note.\n",
        "docs(notes): add architecture markdown notes",
        "notes.md",
    );

    // 1. `taxis --json view status` reports strict mode and latest operation id
    let status_out = run_taxis_ok(repo, &["--json", "view", "status"]);
    let status_json: serde_json::Value =
        serde_json::from_str(&status_out).expect("parse view status json");
    assert_eq!(status_json["ok"], true);
    assert_eq!(status_json["operation"], "view_status");
    assert_eq!(status_json["repo_mode"], "strict");
    assert!(status_json["latest_op_id"].as_str().is_some());

    // 2. `taxis --json view tree` with `--scope` + `--fileset` + `--hidden`
    let tree_out = run_taxis_ok(
        repo,
        &[
            "--json",
            "view",
            "tree",
            "--scope",
            "include:dir:crates/alpha",
            "--scope",
            "exclude:exact:crates/alpha/Cargo.toml",
            "--hidden",
        ],
    );
    let tree_json: serde_json::Value =
        serde_json::from_str(&tree_out).expect("parse view tree json");
    let entries = tree_json["entries"].as_array().expect("entries array");
    let visible_paths: Vec<&str> = entries
        .iter()
        .filter_map(|row| row["path"].as_str())
        .collect();
    assert_eq!(visible_paths, vec!["crates/alpha/src/lib.rs"]);
    let hidden_paths: Vec<&str> = tree_json["hidden_paths"]
        .as_array()
        .expect("hidden array")
        .iter()
        .filter_map(|val| val.as_str())
        .collect();
    assert!(hidden_paths.contains(&"crates/alpha/Cargo.toml"));
    assert!(hidden_paths.contains(&"docs/notes.md"));

    // 3. `taxis --json view explain` distinguishes `files:` non-recursive vs `excluded-by-rule`
    let exp_visible = run_taxis_ok(
        repo,
        &[
            "--json",
            "view",
            "explain",
            "crates/alpha/Cargo.toml",
            "--scope",
            "include:files:crates/alpha",
        ],
    );
    let exp_visible_json: serde_json::Value = serde_json::from_str(&exp_visible).expect("json");
    assert_eq!(exp_visible_json["visible"], true);
    assert_eq!(exp_visible_json["rule_verdict"], "visible");
    assert_eq!(exp_visible_json["matched_rule"], "files:crates/alpha");

    let exp_nested = run_taxis_ok(
        repo,
        &[
            "--json",
            "view",
            "explain",
            "crates/alpha/src/lib.rs",
            "--scope",
            "include:files:crates/alpha",
        ],
    );
    let exp_nested_json: serde_json::Value = serde_json::from_str(&exp_nested).expect("json");
    assert_eq!(exp_nested_json["visible"], false);
    assert_eq!(exp_nested_json["rule_verdict"], "outside-include");

    let exp_excluded = run_taxis_ok(
        repo,
        &[
            "--json",
            "view",
            "explain",
            "crates/alpha/src/lib.rs",
            "--scope",
            "include:dir:crates",
            "--scope",
            "exclude:dir:crates/alpha/src",
        ],
    );
    let exp_excl_json: serde_json::Value = serde_json::from_str(&exp_excluded).expect("json");
    assert_eq!(exp_excl_json["visible"], false);
    assert_eq!(exp_excl_json["rule_verdict"], "excluded-by-rule");

    // 4. `taxis --json view commits --revset ... --fileset ...` & `taxis log --fileset`
    let commits_out = run_taxis_ok(
        repo,
        &[
            "--json",
            "view",
            "commits",
            "--revset",
            "files(root:crates/alpha) ~ merges()",
            "--fileset",
            "ext:rs",
        ],
    );
    let commits_json: serde_json::Value =
        serde_json::from_str(&commits_out).expect("parse view commits json");
    let matched = commits_json["commits"].as_array().expect("commits array");
    assert_eq!(matched.len(), 1);
    assert!(matched[0]["subject"]
        .as_str()
        .unwrap_or("")
        .contains("add alpha library source"));

    let log_out = run_taxis_ok(repo, &["log", "--oneline", "--fileset", "ext:md"]);
    assert!(log_out.contains("add architecture markdown notes"));
    assert!(!log_out.contains("add alpha library source"));

    // 5. LayerFS-style `taxis view layers` over a live ephemeral VFS session
    run_taxis_ok(
        repo,
        &[
            "vfs",
            "write",
            "--session",
            "layer-test",
            "crates/alpha/src/extra.rs",
            "--content",
            "pub fn extra() -> i32 { 7 }\n",
        ],
    );
    run_taxis_ok(
        repo,
        &["vfs", "rm", "--session", "layer-test", "docs/notes.md"],
    );
    let layers_out = run_taxis_ok(
        repo,
        &["--json", "view", "layers", "--session", "layer-test"],
    );
    let layers_json: serde_json::Value =
        serde_json::from_str(&layers_out).expect("parse view layers json");
    let stack = layers_json["layers"].as_array().expect("layers array");
    assert_eq!(stack.len(), 1);
    assert_eq!(stack[0]["session"], "layer-test");
    assert_eq!(stack[0]["upsert_count"], 1);
    assert_eq!(stack[0]["delete_count"], 1);
    assert_eq!(
        layers_json["session_delta"]["added"][0],
        "crates/alpha/src/extra.rs"
    );
    assert_eq!(layers_json["session_delta"]["deleted"][0], "docs/notes.md");

    let layered_tree = run_taxis_ok(
        repo,
        &[
            "--json",
            "view",
            "tree",
            "--session",
            "layer-test",
            "--scope",
            "include:dir:crates/alpha",
        ],
    );
    let layered_json: serde_json::Value = serde_json::from_str(&layered_tree).expect("json");
    let layered_entries = layered_json["entries"].as_array().expect("entries");
    assert!(layered_entries
        .iter()
        .any(|row| row["path"] == "crates/alpha/src/extra.rs" && row["source"] == "overlay"));

    // 6. `taxis --json view op-diff` after a branch operation records snapshot diff
    let branch_ok = run_taxis_with_auth(
        repo,
        &["branch", "--cascade", "s1"],
        Some(TEST_AUTHORITY_HEX),
    );
    assert!(branch_ok.status.success());
    let op_diff_out = run_taxis_ok(repo, &["--json", "view", "op-diff"]);
    let op_diff_json: serde_json::Value =
        serde_json::from_str(&op_diff_out).expect("parse op-diff json");
    assert_eq!(op_diff_json["operation"], "view_op_diff");
    assert!(op_diff_json["branches_added"].as_object().is_some());

    // Normal mode still allows `taxis view status` cleanly
    let normal_tmp = scratch_scoped_dir("view-visibility", "normal-repo");
    let normal_repo = normal_tmp.path();
    let init_norm = run_taxis(normal_repo, &["init", "--dev", "--normal"]);
    assert!(init_norm.status.success());
    let norm_status = run_taxis_ok(normal_repo, &["--json", "view", "status"]);
    let norm_json: serde_json::Value = serde_json::from_str(&norm_status).expect("normal json");
    assert_eq!(norm_json["repo_mode"], "normal");
}
