//! Integration Test: Incremental Build Impact (`changed --deps`) & Measured Gate (`verify --exec`)
//! File Path: tests/rust/test_build_changed_and_verify_exec.rs

use crate::cli_harness::{provision_dev_repo, scratch_scoped_dir};
use std::fs;
use std::process::Command;

const TEST_SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn changed_resolves_downstream_crates_and_verify_exec_handles_pass_and_quarantine() {
    let dir = scratch_scoped_dir("build-changed-exec", "crates-and-verify");
    provision_dev_repo(dir.path());

    // Build a synthetic 2-crate Cargo workspace where crate-app depends on crate-core
    fs::create_dir_all(dir.path().join("crates/crate-core/src")).expect("mkdir core");
    fs::create_dir_all(dir.path().join("crates/crate-app/src")).expect("mkdir app");
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/crate-core\", \"crates/crate-app\"]\n",
    )
    .expect("write root toml");
    fs::write(
        dir.path().join("crates/crate-core/Cargo.toml"),
        "[package]\nname = \"crate-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("write core toml");
    fs::write(
        dir.path().join("crates/crate-core/src/lib.rs"),
        "pub fn core_val() -> i32 { 1 }\n",
    )
    .expect("write core lib");
    fs::write(
        dir.path().join("crates/crate-app/Cargo.toml"),
        "[package]\nname = \"crate-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ncrate-core = { path = \"../crate-core\" }\n",
    )
    .expect("write app toml");
    fs::write(
        dir.path().join("crates/crate-app/src/lib.rs"),
        "pub fn app_val() -> i32 { 2 }\n",
    )
    .expect("write app lib");

    // 1. Stage & commit baseline, then modify ONLY `crate-core` to verify transitive `--deps` closure
    let add_base = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["add", "--all"])
        .output()
        .expect("add baseline");
    assert!(add_base.status.success());

    let auth_out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .env("TAXIS_AUTHORITY_SECRET", TEST_SECRET)
        .args(["--json", "authority", "issue", "--subject", "Supervisor"])
        .output()
        .expect("issue authority token");
    assert!(auth_out.status.success(), "{:?}", auth_out);
    let auth_json: serde_json::Value =
        serde_json::from_slice(&auth_out.stdout).expect("authority JSON");
    let token = auth_json["token"].as_str().expect("token string");

    let commit_base = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .env("TAXIS_AUTHORITY_SECRET", TEST_SECRET)
        .args([
            "commit",
            "--target",
            "refs/heads/main",
            "--human",
            "Supervisor",
            "--token",
            token,
            "--bypass-message-guard",
            "--reason",
            "two-crate workspace baseline fixture",
            "-m",
            "feat(crates): seed crate-core and crate-app",
        ])
        .output()
        .expect("commit baseline");
    assert!(
        commit_base.status.success(),
        "{}",
        String::from_utf8_lossy(&commit_base.stderr)
    );

    fs::write(
        dir.path().join("crates/crate-core/src/lib.rs"),
        "pub fn core_val() -> i32 { 42 }\n",
    )
    .expect("edit core_val");

    let chg = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["--json", "changed", "--deps"])
        .output()
        .expect("run changed");
    assert!(chg.status.success(), "{:?}", chg);
    let chg_json: serde_json::Value = serde_json::from_slice(&chg.stdout).expect("changed JSON");
    assert_eq!(chg_json["ok"], true);
    assert_eq!(
        chg_json["directly_touched_crates"],
        serde_json::json!(["crate-core"])
    );
    let affected = chg_json["affected_crates"]
        .as_array()
        .expect("affected_crates");
    let names: Vec<&str> = affected.iter().filter_map(|v| v.as_str()).collect();
    assert!(names.contains(&"crate-core"));
    assert!(names.contains(&"crate-app"));

    // 2. Stage updated core & test `taxis verify --exec` PASS writes measured receipt
    let add = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .args(["add", "crates/crate-core/src/lib.rs"])
        .output()
        .expect("add updated core");
    assert!(add.status.success());

    let pass_cmd = if cfg!(windows) {
        "cmd /c echo build_ok"
    } else {
        "echo build_ok"
    };
    let vex_ok = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .env("TAXIS_AUTHORITY_SECRET", TEST_SECRET)
        .args(["--json", "verify", "--exec", pass_cmd])
        .output()
        .expect("verify --exec pass");
    assert!(vex_ok.status.success(), "{:?}", vex_ok);
    let ok_json: serde_json::Value =
        serde_json::from_slice(&vex_ok.stdout).expect("verify exec pass JSON");
    assert_eq!(ok_json["ok"], true);
    assert_eq!(ok_json["measured"], true);

    let receipt_bytes = fs::read(dir.path().join(".taxis/verify-receipt.json"))
        .expect("measured verify-receipt.json written");
    let receipt_json: serde_json::Value =
        serde_json::from_slice(&receipt_bytes).expect("parse receipt");
    assert_eq!(receipt_json["execution_mode"], "measured");
    assert_eq!(receipt_json["all_gates_passed"], true);

    // 3. Introduce dirty file & run failing command with `--quarantine-on-fail`
    fs::write(
        dir.path().join("crates/crate-core/src/lib.rs"),
        "pub fn broken_edit() { }\n",
    )
    .expect("modify core");
    let fail_cmd = if cfg!(windows) {
        "cmd /c exit 2"
    } else {
        "exit 2"
    };
    let vex_fail = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(dir.path())
        .env("TAXIS_AUTHORITY_SECRET", TEST_SECRET)
        .args([
            "--json",
            "verify",
            "--exec",
            fail_cmd,
            "--quarantine-on-fail",
        ])
        .output()
        .expect("verify --exec fail");
    assert_eq!(vex_fail.status.code(), Some(1));
    let fail_json: serde_json::Value =
        serde_json::from_slice(&vex_fail.stdout).expect("verify exec fail JSON");
    assert_eq!(fail_json["ok"], false);
    assert!(!fail_json["quarantined_ids"]
        .as_array()
        .expect("quarantined_ids")
        .is_empty());

    // Verify workspace file was cleanly restored to baseline index contents
    let restored = fs::read_to_string(dir.path().join("crates/crate-core/src/lib.rs"))
        .expect("read restored file");
    assert!(restored.contains("core_val"));
}
