//! Integration Test: Recursive Multi-Repo Topology Tree (`taxis topology tree`)
//! File Path: tests/rust/test_topology_tree.rs

use crate::cli_harness::scratch_scoped_dir;
use std::fs;
use std::process::Command;

#[test]
fn topology_tree_discovers_nested_taxis_git_and_project_nodes() {
    let dir = scratch_scoped_dir("topology-tree", "multi-repo-container");

    // 1. Create a nested Taxis repo
    let app_taxis = dir.path().join("services/engine");
    fs::create_dir_all(&app_taxis).expect("mkdir engine");
    let init_taxis = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(&app_taxis)
        .args(["init", "--dev"])
        .output()
        .expect("init taxis");
    assert!(init_taxis.status.success());
    fs::write(app_taxis.join("dirty.rs"), "pub fn d() {}\n").expect("write dirty");

    // 2. Create a nested plain Git-marker dir (`.git/HEAD`) and an untracked Cargo project
    let web_git = dir.path().join("apps/webgames");
    fs::create_dir_all(web_git.join(".git")).expect("mkdir .git");
    fs::write(web_git.join(".git/HEAD"), "ref: refs/heads/main\n").expect("write HEAD");

    let bare_proj = dir.path().join("libs/helper");
    fs::create_dir_all(&bare_proj).expect("mkdir helper");
    fs::write(
        bare_proj.join("Cargo.toml"),
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\n",
    )
    .expect("write Cargo.toml");

    // 3. Noisy target/ directory should be skipped cleanly
    let noisy = app_taxis.join("target/debug");
    fs::create_dir_all(noisy.join(".git")).expect("mkdir noisy");
    fs::write(noisy.join(".git/HEAD"), "ref: refs/heads/noise\n").expect("write noisy");

    // Run `taxis topology tree --root <container> --json`
    let topo = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args([
            "--json",
            "topology",
            "tree",
            "--root",
            dir.path().to_str().expect("utf8 root"),
            "--depth",
            "4",
        ])
        .output()
        .expect("run topology tree");
    assert!(topo.status.success(), "{:?}", topo);
    let json: serde_json::Value = serde_json::from_slice(&topo.stdout).expect("topology tree JSON");
    assert_eq!(json["ok"], true);
    assert_eq!(json["taxis_repos"], 1);
    assert_eq!(json["git_repos"], 1);
    assert_eq!(json["total_nodes"], 3);

    let nodes = json["nodes"].as_array().expect("nodes array");
    let engine = nodes
        .iter()
        .find(|n| n["path"] == "services/engine")
        .expect("engine node");
    assert_eq!(engine["engine"], "taxis");
    assert_eq!(engine["dirty_files"], 1);
}
