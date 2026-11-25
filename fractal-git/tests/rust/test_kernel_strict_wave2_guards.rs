//! Integration Tests: Wave 2 Hardening (Part B) — Path Jails, TOCTOU & Static Gates
//! File Path: tests/rust/test_kernel_strict_wave2_guards.rs
//! Architecture Role: Regression suite verifying H1–H4 fixes across `read-tree -u` path jails,
//!   daemon ODB commit validation, >2 MiB padding & TOCTOU elimination, and TKCV/taint/oxc gates.

use std::fs;

use fractal_git::server::{IpcMessage, IpcStageEntry};

use crate::branch_test_fixtures::{
    compliant_kernel_msg, init_strict_repo_with_main_seed, run_taxis_with_auth, TEST_AUTHORITY_HEX,
};
use crate::cli_harness::{run_taxis, run_taxis_ok, test_temp_dir};
use crate::wave2_fixtures::{
    cascade_to_card, send_test_ipc, spawn_test_daemon, synthetic_secret_line,
    write_raw_tree_with_traversal,
};

#[test]
fn h1_read_tree_rejects_traversal_and_daemon_audits_odb_staged_commit() {
    let parent_tmp = test_temp_dir("w2_h1_parent_");
    let repo = parent_tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("mkdir repo");
    run_taxis_ok(&repo, &["init", "--dev"]);
    fs::write(repo.join("seed.txt"), "seed\n").expect("write seed");
    let blob_hex = run_taxis_ok(&repo, &["hash-object", "-w", "seed.txt"]);
    let evil_tree = write_raw_tree_with_traversal(&repo, &blob_hex, "../escape_out.txt");

    let read_res = run_taxis(&repo, &["read-tree", "-u", &evil_tree]);
    assert!(
        !read_res.status.success(),
        "read-tree -u must fail closed on ../escape_out.txt"
    );
    assert!(
        !parent_tmp.path().join("escape_out.txt").exists(),
        "path traversal wrote outside worktree"
    );

    let d_tmp = test_temp_dir("w2_h1_daemon_");
    let d_repo = d_tmp.path();
    init_strict_repo_with_main_seed(d_repo);
    cascade_to_card(d_repo, "k1");
    let _daemon = spawn_test_daemon(d_repo);

    let leak_body = format!(
        "/// Leak.\npub const DAEMON_TOK: &str = \"{}\";\npub fn daemon_fn() -> i32 {{ 1 }}\n",
        synthetic_secret_line()
    );
    let staged = send_test_ipc(
        d_repo,
        &IpcMessage::Stage {
            entries: vec![IpcStageEntry {
                path: "src/daemon_leak.rs".to_owned(),
                mode: "100644".to_owned(),
                content: Some(leak_body.clone()),
                oid: None,
            }],
        },
    );
    assert!(staged.ok, "daemon stage should succeed");

    let msg_ok = compliant_kernel_msg(
        "feat(core): attempt empty-entry commit after stage",
        "daemon_fn",
    );
    let empty_commit = send_test_ipc(
        d_repo,
        &IpcMessage::Commit {
            target_ref: "HEAD".to_owned(),
            parent_oids: Vec::new(),
            entries: Vec::new(),
            message: msg_ok,
            author_name: "agent-alpha".to_owned(),
            author_email: "alpha@taxis.local".to_owned(),
            timestamp_sec: Some(1_790_000_000),
            tz_offset: Some("+0000".to_owned()),
        },
    );
    assert!(
        !empty_commit.ok,
        "daemon Commit with empty inline entries must inspect staged ODB blobs"
    );
    assert!(
        empty_commit.detail.contains("HC-SECRET"),
        "expected HC-SECRET rejection, got: {}",
        empty_commit.detail
    );

    let blob_path = d_tmp.path().join("tmp_leak.rs");
    fs::write(&blob_path, &leak_body).expect("write temp blob");
    let oid_only_hex = run_taxis_ok(d_repo, &["hash-object", "-w", &blob_path.to_string_lossy()]);
    let oid_msg = compliant_kernel_msg("feat(core): attempt oid-only commit", "daemon_fn");
    let oid_commit = send_test_ipc(
        d_repo,
        &IpcMessage::Commit {
            target_ref: "HEAD".to_owned(),
            parent_oids: Vec::new(),
            entries: vec![IpcStageEntry {
                path: "src/oid_leak.rs".to_owned(),
                mode: "100644".to_owned(),
                content: None,
                oid: Some(oid_only_hex),
            }],
            message: oid_msg,
            author_name: "agent-alpha".to_owned(),
            author_email: "alpha@taxis.local".to_owned(),
            timestamp_sec: Some(1_790_000_000),
            tz_offset: Some("+0000".to_owned()),
        },
    );
    assert!(
        !oid_commit.ok,
        "daemon Commit with oid-only entry must still audit ODB payload"
    );
    assert!(
        oid_commit.detail.contains("HC-SECRET"),
        "expected HC-SECRET rejection for oid-only entry, got: {}",
        oid_commit.detail
    );
}

#[test]
fn h2_strict_blocks_oversize_source_padding_and_toctou_disk_shrink() {
    let tmp = test_temp_dir("w2_h2_size_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);
    cascade_to_card(repo, "k1");

    let mut huge = "// padding comment line for bypass attempt\n".repeat(52_000);
    huge.push_str(&format!(
        "/// Fn.\npub const PAD_TOK: &str = \"{}\";\npub fn pad_oversize() -> i32 {{\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n    c\n}}\n",
        synthetic_secret_line()
    ));
    assert!(huge.len() > 2 * 1024 * 1024);
    let ext_tmp = test_temp_dir("w2_h2_ext_");
    let huge_disk = ext_tmp.path().join("huge.rs");
    fs::write(&huge_disk, huge).expect("write ext huge");
    let huge_oid = run_taxis_ok(repo, &["hash-object", "-w", &huge_disk.to_string_lossy()]);
    run_taxis_ok(
        repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{huge_oid},src/oversize.rs"),
        ],
    );
    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(
        repo.join("src/oversize.rs"),
        "/// Small clean worktree stub.\npub fn pad_oversize() -> i32 {\n    let a = 1;\n    let b = 2;\n    a + b\n}\n",
    )
    .expect("write clean decoy stub");
    let msg1 = compliant_kernel_msg(
        "feat(core): attempt oversize padded source commit",
        "pad_oversize",
    );
    let res1 = run_taxis(repo, &["commit", "-m", &msg1]);
    let stderr1 = String::from_utf8_lossy(&res1.stderr);
    assert!(
        !res1.status.success(),
        "oversize >2MiB auditable source under Strict must fail closed"
    );
    assert!(
        stderr1.contains("hook inspection limit") || stderr1.contains("FGT-POL-001"),
        "expected hook inspection limit rejection, got: {stderr1}"
    );
    run_taxis_ok(repo, &["rm", "--cached", "src/oversize.rs"]);
    let _ = fs::remove_file(repo.join("src/oversize.rs"));

    let bin_tmp = test_temp_dir("w2_h2_bin_");
    let bin_file = bin_tmp.path().join("nul_payload.bin");
    fs::write(&bin_file, b"\0\0\0\0forged_binary_content").expect("write nul payload");
    let bin_oid = run_taxis_ok(repo, &["hash-object", "-w", &bin_file.to_string_lossy()]);
    run_taxis_ok(
        repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{bin_oid},src/forged_toctou.rs"),
        ],
    );
    fs::write(
        repo.join("src/forged_toctou.rs"),
        "/// Clean disk decoy.\npub fn forged_decoy() -> i32 { 1 }\n",
    )
    .expect("write clean decoy");
    let msg2 = compliant_kernel_msg(
        "feat(core): attempt TOCTOU clean decoy commit",
        "forged_decoy",
    );
    let res2 = run_taxis(repo, &["commit", "-m", &msg2]);
    let stderr2 = String::from_utf8_lossy(&res2.stderr);
    assert!(
        !res2.status.success(),
        "Strict commit must inspect binary ODB blob rather than clean worktree decoy"
    );
    assert!(
        stderr2.contains("FGT-TOP")
            || stderr2.contains("FGT-POL")
            || stderr2.contains("binary=true"),
        "expected binary/taxonomy ODB rejection, got: {stderr2}"
    );
}

#[test]
fn h3_h4_kernel_audits_cfg_not_test_brace_env_secret_bin_rm_ts_syntax_and_utf8_jsdoc() {
    let tmp = test_temp_dir("w2_h3_h4_");
    let repo = tmp.path();
    init_strict_repo_with_main_seed(repo);
    cascade_to_card(repo, "k1");
    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::create_dir_all(repo.join("scripts")).expect("mkdir scripts");
    fs::create_dir_all(repo.join("config")).expect("mkdir config");

    let cases: [(&str, String, &str, &str, &str); 4] = [
        (
            "src/cfg_prod_guard.rs",
            "/// Guarded.\n#[cfg(not(test))]\npub fn sneaky() -> usize {\n    let mut n = 0usize;\n    for _ in 0..2 {\n        let buf: Vec<u8> = Vec::new();\n        n += buf.len();\n    }\n    n\n}\n".to_owned(),
            "feat(core): test cfg(not(test)) loop alloc",
            "sneaky",
            "FGT-PRF-001",
        ),
        (
            "src/brace_poison.rs",
            "/// Guarded.\npub fn brace_escape() -> usize {\n    let mut n = 0usize;\n    for _ in 0..2 {\n        let _s = \"}\";\n        let buf: Vec<u8> = Vec::new();\n        n += buf.len();\n    }\n    n\n}\n".to_owned(),
            "feat(core): test brace in string literal inside loop",
            "brace_escape",
            "FGT-PRF-001",
        ),
        (
            "config/settings.json",
            format!("{{\n  \"apiToken\": \"{}\",\n  \"a\": 1,\n  \"b\": 2\n}}\n", synthetic_secret_line()),
            "feat(core): test config json secret detection",
            "apiToken",
            "HC-SECRET",
        ),
        (
            "scripts/clean.sh",
            "#!/bin/sh\nTARGET_DIR=$HOME\necho clean\n/bin/rm -rf $TARGET_DIR\n".to_owned(),
            "feat(core): test /bin/rm destructive shell taint",
            "clean.sh",
            "GUARD-DESTR-001",
        ),
    ];

    for (rel, content, subj, sym, expected_err) in cases {
        let full = repo.join(rel);
        fs::write(&full, content).expect("write test case");
        run_taxis_ok(repo, &["add", rel]);
        let msg = compliant_kernel_msg(subj, sym);
        let res = run_taxis(repo, &["commit", "-m", &msg]);
        let stdout = String::from_utf8_lossy(&res.stdout);
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            !res.status.success(),
            "expected strict kernel audit rejection for {rel}, got stdout={stdout} stderr={stderr}"
        );
        assert!(
            stderr.contains(expected_err) || stdout.contains(expected_err),
            "expected '{expected_err}' for {rel}, got stdout={stdout} stderr={stderr}"
        );
        run_taxis_ok(repo, &["rm", "--cached", rel]);
        let _ = fs::remove_file(&full);
    }

    fs::write(
        repo.join("src/utf8_doc.ts"),
        "/** 中文文档注释 🚀 */\nexport function greet(x: number): number {\n  const a = x + 1;\n  const b = a * 2;\n  const c = b - 1;\n  return c;\n}\n",
    )
    .expect("write utf8 ts");
    run_taxis_ok(repo, &["add", "src/utf8_doc.ts"]);
    let ok_msg = compliant_kernel_msg("feat(core): add multibyte utf8 jsdoc ts helper", "greet");
    let ok_res = run_taxis(repo, &["commit", "-m", &ok_msg]);
    assert!(
        ok_res.status.success(),
        "valid TS with multibyte UTF-8 JSDoc should pass: {}\n{}",
        String::from_utf8_lossy(&ok_res.stdout),
        String::from_utf8_lossy(&ok_res.stderr)
    );

    fs::write(
        repo.join("src/bad_syntax.ts"),
        "/** Invalid syntax. */\nexport const a = 1;\nexport const b = 2;\nexport function broken( {\n",
    )
    .expect("write bad ts");
    run_taxis_ok(repo, &["add", "src/bad_syntax.ts"]);
    let bad_msg = compliant_kernel_msg(
        "feat(core): add malformed ts to verify audit run fails closed",
        "broken",
    );
    let _ = run_taxis_ok(repo, &["commit", "-m", &bad_msg]);
    let target_ref = run_taxis_ok(repo, &["symbolic-ref", "HEAD"]);
    let audit_res = run_taxis_with_auth(
        repo,
        &["--json", "audit", "run", "--ref", &target_ref],
        Some(TEST_AUTHORITY_HEX),
    );
    let audit_out = String::from_utf8_lossy(&audit_res.stdout);
    let audit_err = String::from_utf8_lossy(&audit_res.stderr);
    assert!(
        !audit_res.status.success() || audit_out.contains("blocked"),
        "audit run must fail closed on TS syntax error, got stdout={audit_out} stderr={audit_err}"
    );
}
