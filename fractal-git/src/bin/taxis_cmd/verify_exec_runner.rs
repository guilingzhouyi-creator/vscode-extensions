//! Module: taxis_cmd::verify_exec_runner — Process Execution & Measured Receipt Writer
//! File Path: src/bin/taxis_cmd/verify_exec_runner.rs
//! Architecture Role: Executes verified build/test shell commands under temporary log capture
//!   with bounded wall-clock timeout and emits measured signed `taxis-verify-receipt-v1` payloads.
//! Dependencies & Triggers: Invoked exclusively by `super::verify_exec`.
//! Responsibilities: Spawn child shell cleanly, enforce timeout cancellation, tail logs, and
//!   persist atomic signed verification receipts.
//! Exit Semantics & Design Rationale: Isolates subprocess I/O from failure quarantine logic.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::fs::{self, File};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fg_core::models::AuditRecord;

use super::common::CliContext;
use super::verify::VERIFY_RECEIPT_FILENAME;
use super::verify_exec_job::ProcessTreeGuard;

const TAIL_CHAR_LIMIT: usize = 3000;

pub(super) struct ExecOutcome {
    pub(super) exit_code: i32,
    pub(super) timed_out: bool,
    pub(super) duration_ms: u64,
    pub(super) output_tail: String,
}

pub(super) fn run_shell_command_with_logs(
    work_root: &Path,
    cmd_str: &str,
    timeout: Duration,
) -> ExecOutcome {
    let log_dir = std::env::temp_dir().join(format!(
        "taxis-exec-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = fs::create_dir_all(&log_dir);
    let out_path = log_dir.join("combined.log");
    let started = Instant::now();

    let Ok(out_file) = File::create(&out_path) else {
        return ExecOutcome {
            exit_code: 1,
            timed_out: false,
            duration_ms: 0,
            output_tail: "failed to create execution log file".to_owned(),
        };
    };
    let Ok(err_file) = out_file.try_clone() else {
        let _ = fs::remove_dir_all(&log_dir);
        return ExecOutcome {
            exit_code: 1,
            timed_out: false,
            duration_ms: 0,
            output_tail: "failed to clone execution log handle".to_owned(),
        };
    };

    let (mut child, guard) = match spawn_shell(work_root, cmd_str, out_file, err_file) {
        Ok(spawned) => spawned,
        Err(err) => {
            let _ = fs::remove_dir_all(&log_dir);
            return ExecOutcome {
                exit_code: 1,
                timed_out: false,
                duration_ms: 0,
                output_tail: format!("spawn command failed: {err}"),
            };
        }
    };

    let (exit_code, timed_out) = wait_with_timeout(&mut child, &guard, timeout);
    #[cfg(windows)]
    drop(guard);
    #[cfg(not(windows))]
    let _ = guard;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let raw = fs::read_to_string(&out_path).unwrap_or_default();
    let _ = fs::remove_dir_all(&log_dir);

    ExecOutcome {
        exit_code,
        timed_out,
        duration_ms,
        output_tail: tail_chars(&raw, TAIL_CHAR_LIMIT),
    }
}

fn spawn_shell(
    work_root: &Path,
    cmd_str: &str,
    stdout_f: File,
    stderr_f: File,
) -> std::io::Result<(Child, ProcessTreeGuard)> {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/s", "/c", cmd_str]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", cmd_str]);
        c
    };
    cmd.current_dir(work_root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_f))
        .stderr(Stdio::from(stderr_f));
    let mut guard = ProcessTreeGuard::prepare(&mut cmd);
    let child = cmd.spawn()?;
    guard.attach(&child);
    Ok((child, guard))
}

fn wait_with_timeout(
    child: &mut Child,
    guard: &ProcessTreeGuard,
    timeout: Duration,
) -> (i32, bool) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (status.code().unwrap_or(1), false),
            Ok(None) => {
                if Instant::now() >= deadline {
                    guard.terminate(child);
                    let _ = child.wait();
                    return (124, true);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => return (1, false),
        }
    }
}

fn tail_chars(text: &str, limit: usize) -> String {
    let total = text.chars().count();
    if total <= limit {
        return text.trim().to_owned();
    }
    let skip = total - limit;
    text.chars()
        .skip(skip)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn write_measured_receipt(
    ctx: &CliContext,
    cmd_str: &str,
    duration_ms: u64,
    digest: &str,
    record: &AuditRecord,
) {
    let payload = serde_json::json!({
        "schema": "taxis-verify-receipt-v1",
        "execution_mode": "measured",
        "all_gates_passed": true,
        "command": cmd_str,
        "duration_ms": duration_ms,
        "mutation_trials": 1,
        "composite_score": 100.0,
        "receipt_digest": digest,
        "signature": record.sig,
        "audit_record": record,
    });
    let Ok(bytes) = serde_json::to_vec_pretty(&payload) else {
        return;
    };
    let dests = [
        ctx.git_dir.join(VERIFY_RECEIPT_FILENAME),
        super::repo_view::resolve_work_root(&ctx.git_dir)
            .join(".taxis")
            .join(VERIFY_RECEIPT_FILENAME),
    ];
    for dest in dests {
        if let Some(parent) = dest.parent() {
            if parent.is_dir() {
                let _ = fg_core::write_file_atomic(&dest, &bytes, true);
            }
        }
    }
}
