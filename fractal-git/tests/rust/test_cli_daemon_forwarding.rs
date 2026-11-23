//! Integration Test: Transparent CLI-to-Daemon Hot-Session Forwarding & Stale Fallback
//! File Path: tests/rust/test_cli_daemon_forwarding.rs

use crate::cli_harness::{provision_dev_repo, scratch_scoped_dir};
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn spawn_daemon_until_ready(repo: &std::path::Path) -> Child {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(repo)
        .args(["daemon", "start", "--json", "--max-lifetime-ms", "30000"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn taxis daemon");

    let stdout = child.stdout.take().expect("daemon piped stdout");
    let mut reader = BufReader::new(stdout);
    let mut first_line = String::new();
    // Wait until persistent daemon prints its JSON discovery payload (first line or closing brace)
    for _ in 0..32 {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read daemon startup");
        if n == 0 {
            break;
        }
        first_line.push_str(&line);
        if first_line.trim_end().ends_with('}')
            && serde_json::from_str::<serde_json::Value>(&first_line).is_ok()
        {
            break;
        }
    }
    let meta: serde_json::Value =
        serde_json::from_str(&first_line).expect("daemon emitted discovery JSON");
    assert!(meta["endpoint"].as_str().is_some());
    child
}

#[test]
fn cli_forwards_to_live_daemon_and_falls_back_on_stale_meta() {
    let dir = scratch_scoped_dir("cli-daemon-fwd", "hot-and-stale");
    provision_dev_repo(dir.path());
    fs::create_dir_all(dir.path().join("fractal-git")).expect("mkdir fractal-git");

    let mut daemon = spawn_daemon_until_ready(dir.path());
    std::thread::sleep(Duration::from_millis(80));

    // 1. Add forwards to daemon hot session
    fs::write(
        dir.path().join("fractal-git/app.rs"),
        "pub fn main_ok() {}\n",
    )
    .expect("write app.rs");
    let add_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "add", "fractal-git/app.rs"])
        .output()
        .expect("run add");
    assert!(add_out.status.success(), "add failed: {:?}", add_out);
    let add_json: serde_json::Value =
        serde_json::from_slice(&add_out.stdout).expect("add json output");
    assert_eq!(add_json["daemon_forwarded"], true);
    assert_eq!(add_json["tracked_count"], 1);

    // 2. Commit forwards to daemon hot session with warm cache_hit
    let commit_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args([
            "--json",
            "commit",
            "-m",
            "feat(fractal-git): daemon fast path\n\n[Project]\nfractal-git\n\n[Why]\nTest daemon hot session.\n\n[Added]\n- fractal-git/app.rs (main_ok)\n\n[Changed]\n- fractal-git/app.rs\n\n[Verification]\nVerified main_ok in fractal-git/app.rs via cargo test.",
        ])
        .output()
        .expect("run commit");
    assert!(
        commit_out.status.success(),
        "commit failed: {:?} stdout={}",
        commit_out.status,
        String::from_utf8_lossy(&commit_out.stdout)
    );
    let commit_json: serde_json::Value =
        serde_json::from_slice(&commit_out.stdout).expect("commit json");
    assert_eq!(commit_json["daemon_forwarded"], true);
    assert!(
        commit_json["cache_generation"].as_u64().unwrap_or(0) >= 2,
        "expected warm daemon generation >= 2, got {}",
        commit_json
    );

    // 3. Cached ls-files reads directly from warm DaemonHotSession
    let ls_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "ls-files"])
        .output()
        .expect("run ls-files");
    assert!(ls_out.status.success());
    let ls_json: serde_json::Value = serde_json::from_slice(&ls_out.stdout).expect("ls-files json");
    assert_eq!(ls_json["daemon_forwarded"], true);
    assert!(ls_json["cache_hit"].is_boolean());
    assert!(ls_json["cache_generation"].as_u64().unwrap_or(0) >= 2);
    assert_eq!(ls_json["files"], serde_json::json!(["fractal-git/app.rs"]));

    // 4. Hard-kill daemon leaving stale daemon.json, verify transparent fallback
    let _ = daemon.kill();
    let _ = daemon.wait();

    fs::write(
        dir.path().join("fractal-git/fallback.rs"),
        "pub fn ok() {}\n",
    )
    .expect("write fallback.rs");
    let fb_add = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "add", "fractal-git/fallback.rs"])
        .output()
        .expect("run fallback add");
    assert!(fb_add.status.success(), "fallback add failed: {:?}", fb_add);
    let fb_json: serde_json::Value =
        serde_json::from_slice(&fb_add.stdout).expect("fallback add json");
    assert_eq!(fb_json["ok"], true);
    assert!(fb_json.get("daemon_forwarded").is_none());
    assert_eq!(fb_json["tracked_count"], 2);
}
