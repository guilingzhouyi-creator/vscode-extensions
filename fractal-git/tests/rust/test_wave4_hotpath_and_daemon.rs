//! Integration Test: Wave 4B CLI Hot-Path, Stat Cache, Force Checkout & Guarded Daemon
//! File Path: tests/rust/test_wave4_hotpath_and_daemon.rs
//! Architecture Role: Validates targeted `add`, sub-second stat detection, `checkout --force`
//!   dirty recovery, cached `RepoView` commit/status correctness, `--log-level=off` zero-log
//!   suppression, and daemon Condvar shutdown + guarded `exec_commit`.
//! Dependencies & Triggers: Mounted in `tests/integration_cli.rs`.

use std::fs::{self, FileTimes};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use fractal_git::server::{IpcDaemonReceipt, IpcMessage, IpcStageEntry};
use fractal_git::IpcCodec;

use crate::cli_harness::{compliant_msg, run_taxis, run_taxis_ok, test_temp_dir};

fn write_commit(repo: &Path, rel: &str, body: &str, summary: &str) -> String {
    let full = repo.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("mkdir parent");
    }
    fs::write(&full, body).expect("write file");
    run_taxis_ok(repo, &["add", rel]);
    run_taxis_ok(repo, &["commit", "-m", &compliant_msg(summary, rel)]);
    run_taxis_ok(repo, &["rev-parse", "HEAD"])
}

fn spawn_daemon(repo: &Path) -> Child {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(repo)
        .args(["daemon", "start", "--json", "--max-lifetime-ms", "30000"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn taxis daemon");
    let stdout = child.stdout.take().expect("stdout");
    let mut reader = BufReader::new(stdout);
    let mut buf = String::new();
    for _ in 0..32 {
        let mut line = String::new();
        if reader.read_line(&mut line).expect("read discovery") == 0 {
            break;
        }
        buf.push_str(&line);
        if buf.trim_end().ends_with('}') && serde_json::from_str::<serde_json::Value>(&buf).is_ok()
        {
            break;
        }
    }
    let meta: serde_json::Value = serde_json::from_str(&buf).expect("daemon discovery json");
    assert!(meta["endpoint"].as_str().is_some());
    child
}

fn send_auth_ipc(repo: &Path, msg: &IpcMessage) -> IpcDaemonReceipt {
    let meta_raw = fs::read(repo.join(".taxis/daemon.json")).expect("read daemon.json");
    let meta: serde_json::Value = serde_json::from_slice(&meta_raw).expect("parse daemon.json");
    let transport = meta["transport"].as_str().expect("transport");
    let endpoint = meta["endpoint"].as_str().expect("endpoint");
    let token = meta["token_hex"].as_str().expect("token").to_owned();
    let auth = IpcCodec::encode(&IpcMessage::HelloAuth { token }).expect("encode auth");
    let req = IpcCodec::encode(msg).expect("encode req");
    let mut buf = Vec::new();
    if transport == "tcp" {
        let mut s = TcpStream::connect(endpoint).expect("connect tcp");
        s.write_all(&auth).expect("write auth");
        s.write_all(&req).expect("write req");
        s.flush().expect("flush");
        let _ = s.shutdown(std::net::Shutdown::Write);
        s.read_to_end(&mut buf).expect("read resp");
    } else {
        #[cfg(unix)]
        {
            let mut s = std::os::unix::net::UnixStream::connect(endpoint).expect("connect uds");
            s.write_all(&auth).expect("write auth");
            s.write_all(&req).expect("write req");
            s.flush().expect("flush");
            let _ = s.shutdown(std::net::Shutdown::Write);
            s.read_to_end(&mut buf).expect("read resp");
        }
    }
    let (decoded, _) = IpcCodec::decode(&buf)
        .expect("decode")
        .expect("complete frame");
    match decoded {
        IpcMessage::DaemonReceipt { receipt } => receipt,
        other => panic!("unexpected IPC reply: {other:?}"),
    }
}

#[test]
fn wave4_targeted_add_ignores_unrelated_dirs_and_respects_scoped_rules() {
    let tmp = test_temp_dir("w4_add_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);

    fs::write(repo.join(".gitignore"), "huge_ignored/\n").expect("root gitignore");
    fs::create_dir_all(repo.join("huge_ignored/nested")).expect("mkdir ignored");
    fs::write(repo.join("huge_ignored/nested/junk.txt"), "junk").expect("junk");
    fs::write(
        repo.join("huge_ignored/nested/.gitattributes"),
        "* eol=crlf\n",
    )
    .expect("ignored attrs");

    fs::create_dir_all(repo.join("pkg/sub")).expect("mkdir pkg");
    fs::write(repo.join("pkg/.gitignore"), "*.skip\n").expect("pkg gitignore");
    fs::write(repo.join("pkg/.gitattributes"), "*.txt text eol=lf\n").expect("pkg attrs");
    fs::write(repo.join("pkg/sub/note.txt"), "alpha\r\nbeta\r\n").expect("note.txt");
    fs::write(repo.join("pkg/sub/secret.skip"), "skip").expect("secret.skip");

    run_taxis_ok(repo, &["add", "pkg/sub/note.txt"]);
    let skip_add = run_taxis(repo, &["add", "pkg/sub/secret.skip"]);
    assert!(!skip_add.status.success(), "scoped .gitignore must block");

    let oid = run_taxis_ok(repo, &["rev-parse", ":pkg/sub/note.txt"]);
    let blob = run_taxis_ok(repo, &["cat-file", "-p", &oid]);
    assert!(!blob.contains('\r'), "pkg/.gitattributes eol=lf expected");
    assert_eq!(
        run_taxis_ok(repo, &["ls-files"])
            .lines()
            .collect::<Vec<_>>(),
        vec!["pkg/sub/note.txt"]
    );
}

#[test]
fn wave4_subsecond_status_and_coarse_timestamps_behave_accurately() {
    let tmp = test_temp_dir("w4_subsec_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);

    let target = repo.join("pulse.txt");
    fs::write(&target, b"aaaa\n").expect("write v1");
    run_taxis_ok(repo, &["add", "pulse.txt"]);
    run_taxis_ok(
        repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(core): record initial pulse state", "pulse.txt"),
        ],
    );

    // Same-second, same-byte-length overwrite must be detected via nanosecond/racy checks.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&target, b"bbbb\n").expect("write v2");
    let st = run_taxis_ok(repo, &["status", "--porcelain"]);
    assert!(
        st.contains("M pulse.txt"),
        "sub-second same-size edit missed: {st}"
    );

    // Coarse whole-second timestamp older than repo.txc must remain clean without false misses.
    let coarse_path = repo.join("coarse.txt");
    fs::write(&coarse_path, b"coarse\n").expect("write coarse");
    let f = fs::OpenOptions::new()
        .write(true)
        .open(&coarse_path)
        .expect("open");
    let coarse_ts = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    f.set_times(FileTimes::new().set_modified(coarse_ts))
        .expect("set coarse");
    drop(f);
    run_taxis_ok(repo, &["add", "pulse.txt", "coarse.txt"]);
    run_taxis_ok(
        repo,
        &[
            "commit",
            "-m",
            &compliant_msg("feat(core): track coarse file timestamp", "coarse.txt"),
        ],
    );
    let clean = run_taxis_ok(repo, &["status", "--porcelain"]);
    assert!(clean.trim().is_empty(), "expected clean tree, got: {clean}");
}

#[test]
fn wave4_checkout_force_resets_carried_dirty_files_and_index() {
    let tmp = test_temp_dir("w4_force_co_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);
    write_commit(
        repo,
        "shared.txt",
        "base\n",
        "feat(core): add shared baseline",
    );
    run_taxis_ok(repo, &["switch", "-c", "side"]);
    write_commit(
        repo,
        "only_side.txt",
        "side-only\n",
        "feat(core): add side branch file",
    );
    run_taxis_ok(repo, &["switch", "main"]);

    fs::write(repo.join("shared.txt"), "dirty-staged\n").expect("stage dirty");
    run_taxis_ok(repo, &["add", "shared.txt"]);
    fs::write(repo.join("shared.txt"), "dirty-worktree\n").expect("wt dirty");
    fs::write(repo.join("only_side.txt"), "untracked-collide\n").expect("collide");
    fs::write(repo.join("keep.txt"), "keep-untracked\n").expect("keep");

    assert!(!run_taxis(repo, &["checkout", "side"]).status.success());

    run_taxis_ok(repo, &["checkout", "--force", "side"]);
    assert_eq!(
        fs::read_to_string(repo.join("shared.txt")).expect("read shared"),
        "base\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join("only_side.txt")).expect("read side"),
        "side-only\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join("keep.txt")).expect("read keep"),
        "keep-untracked\n"
    );
    assert_eq!(
        run_taxis_ok(repo, &["status", "--porcelain"]).trim(),
        "?? keep.txt"
    );

    fs::write(repo.join("shared.txt"), "dirty-same-branch\n").expect("dirty head");
    run_taxis_ok(repo, &["add", "shared.txt"]);
    run_taxis_ok(repo, &["checkout", "--force", "HEAD"]);
    assert_eq!(
        fs::read_to_string(repo.join("shared.txt")).expect("read shared head"),
        "base\n"
    );
}

#[test]
fn wave4_cached_repoview_commit_deletion_and_log_level_off_zero_log() {
    let tmp = test_temp_dir("w4_log_off_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);

    // `--log-level=off` must not create or write `.taxis/diagnostics/taxis.jsonl`.
    let log_file = repo.join(".taxis/diagnostics/taxis.jsonl");
    let off_ok = run_taxis(repo, &["--log-level=off", "status"]);
    assert!(off_ok.status.success());
    assert!(!log_file.exists(), "off must not create taxis.jsonl");

    let off_fail = run_taxis(repo, &["--log-level=off", "commit", "-m", "short"]);
    assert!(!off_fail.status.success());
    assert!(!log_file.exists(), "off must not log failed commit");

    let env_off = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(repo)
        .env("TAXIS_LOG_LEVEL", "off")
        .args(["status"])
        .output()
        .expect("run env off");
    assert!(env_off.status.success());
    assert!(!log_file.exists(), "TAXIS_LOG_LEVEL=off must suppress log");

    // `--verbose` passes through to subcommands without elevating to debug diagnostics.
    write_commit(repo, "a.txt", "one\n", "feat(core): add initial file a");
    write_commit(repo, "b.txt", "two\n", "feat(core): add tracked file b");
    let br_verbose = run_taxis(repo, &["branch", "--verbose"]);
    assert!(br_verbose.status.success());
    let br_err = String::from_utf8_lossy(&br_verbose.stderr);
    assert!(
        !br_err.contains("taxis[debug]"),
        "unexpected debug: {br_err}"
    );

    // Pure deletion commit and cached RepoView status/branch reads.
    run_taxis_ok(repo, &["rm", "b.txt"]);
    run_taxis_ok(
        repo,
        &[
            "commit",
            "-m",
            &compliant_msg("chore(core): remove obsolete file b", "b.txt"),
        ],
    );
    assert_eq!(
        run_taxis_ok(repo, &["ls-files"])
            .lines()
            .collect::<Vec<_>>(),
        vec!["a.txt"]
    );
    assert!(run_taxis_ok(repo, &["status", "--porcelain"])
        .trim()
        .is_empty());
}

#[test]
fn wave4_daemon_condvar_shutdown_and_guarded_exec_commit() {
    let tmp = test_temp_dir("w4_daemon_");
    let repo = tmp.path();
    run_taxis_ok(repo, &["init", "--dev"]);
    fs::create_dir_all(repo.join("protected")).expect("mkdir protected");
    let mut daemon = spawn_daemon(repo);

    run_taxis_ok(
        repo,
        &[
            "blackboard",
            "claim",
            "--agent",
            "agent-alpha",
            "--file",
            "protected/owned.rs",
        ],
    );

    let msg_ok = compliant_msg(
        "feat(core): execute guarded ipc commit",
        "protected/owned.rs",
    );
    let rejected_lease = send_auth_ipc(
        repo,
        &IpcMessage::Commit {
            target_ref: "refs/heads/main".to_owned(),
            parent_oids: Vec::new(),
            entries: vec![IpcStageEntry {
                path: "protected/owned.rs".to_owned(),
                mode: "100644".to_owned(),
                content: Some("pub fn x() -> u32 { 1 }\n".to_owned()),
                oid: None,
            }],
            message: msg_ok.clone(),
            author_name: "agent-beta".to_owned(),
            author_email: "beta@taxis.local".to_owned(),
            timestamp_sec: Some(1_790_000_000),
            tz_offset: Some("+0000".to_owned()),
        },
    );
    assert!(!rejected_lease.ok, "blackboard lease collision must reject");

    let rejected_traversal = send_auth_ipc(
        repo,
        &IpcMessage::Commit {
            target_ref: "refs/heads/main".to_owned(),
            parent_oids: Vec::new(),
            entries: vec![IpcStageEntry {
                path: "../escape.rs".to_owned(),
                mode: "100644".to_owned(),
                content: Some("bad\n".to_owned()),
                oid: None,
            }],
            message: msg_ok.clone(),
            author_name: "agent-alpha".to_owned(),
            author_email: "alpha@taxis.local".to_owned(),
            timestamp_sec: Some(1_790_000_000),
            tz_offset: Some("+0000".to_owned()),
        },
    );
    assert!(!rejected_traversal.ok, "path traversal must reject");

    let accepted = send_auth_ipc(
        repo,
        &IpcMessage::Commit {
            target_ref: "refs/heads/main".to_owned(),
            parent_oids: Vec::new(),
            entries: vec![IpcStageEntry {
                path: "protected/owned.rs".to_owned(),
                mode: "100644".to_owned(),
                content: Some("pub fn ok() -> u32 { 42 }\n".to_owned()),
                oid: None,
            }],
            message: msg_ok,
            author_name: "agent-alpha".to_owned(),
            author_email: "alpha@taxis.local".to_owned(),
            timestamp_sec: Some(1_790_000_000),
            tz_offset: Some("+0000".to_owned()),
        },
    );
    assert!(
        accepted.ok,
        "authorized lease owner must commit: {accepted:?}"
    );
    assert!(accepted.commit_oid.is_some());

    let stop_started = Instant::now();
    run_taxis_ok(repo, &["daemon", "stop"]);
    let status = daemon.wait().expect("wait daemon");
    assert!(status.success(), "daemon must exit cleanly");
    assert!(
        stop_started.elapsed() < Duration::from_secs(3),
        "Condvar shutdown took {:?}",
        stop_started.elapsed()
    );
}
