//! Module: taxis_cmd::custom_hook_proc — Constrained Subprocess Spawn & Isolation
//! File Path: src/bin/taxis_cmd/custom_hook_proc.rs
//! Architecture Role: Handles scratch directory lifecycle, stdio file redirection, constrained
//!   environment setup, process tree isolation (`ProcessTreeGuard`), bounded timeout polling, and
//!   output capture for `custom_hook_exec`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-GAT-001`: Kernel-controlled hook security boundary
//! - `FGT-SAF-001`: Isolated process tree cleanup on timeout

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fg_core::models::is_forbidden_env_key;

use super::super::verify_exec_job::ProcessTreeGuard;
use super::SubprocessOutcome;

#[cfg(windows)]
const SAFE_BASE_ENV_KEYS: &[&str] = &[
    "PATH",
    "SYSTEMROOT",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
];
#[cfg(not(windows))]
const SAFE_BASE_ENV_KEYS: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"];

static HOOK_SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

/// Spawns one constrained hook with file-backed stdin, isolated process tree, and bounded outputs.
pub(crate) fn run_constrained_subprocess(
    prog_and_args: (&Path, &[String]),
    env_and_input: (&Path, &[String], &[u8]),
    limits: (Duration, usize),
) -> Result<SubprocessOutcome, String> {
    let (program, args) = prog_and_args;
    let (work_root, allowed_env_keys, stdin_bytes) = env_and_input;
    let (timeout, max_output_bytes) = limits;
    let scratch = create_unique_scratch_dir()?;
    let (stdin_file, out_file, err_file, out_path, err_path) =
        prepare_stdio_files(&scratch, stdin_bytes).inspect_err(|_| {
            let _ = fs::remove_dir_all(&scratch);
        })?;

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(work_root)
        .env_clear()
        .stdin(Stdio::from(stdin_file))
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file))
        .env("TAXIS_HOOK_CONSTRAINED", "1");
    for key in SAFE_BASE_ENV_KEYS {
        if let Ok(val) = std::env::var(key) {
            cmd.env(key, val);
        }
    }
    for key in allowed_env_keys {
        if !is_forbidden_env_key(key) {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }
    }

    let mut guard = ProcessTreeGuard::prepare(&mut cmd);
    let mut child = cmd.spawn().map_err(|err| {
        let _ = fs::remove_dir_all(&scratch);
        format!("spawn '{}': {err}", program.display())
    })?;
    guard.attach(&child);
    let (exit_code, timed_out) = wait_child_bounded(&mut child, &guard, timeout);
    #[cfg(windows)]
    drop(guard);
    #[cfg(not(windows))]
    let _ = guard;

    let stdout = read_bounded_utf8(&out_path, max_output_bytes);
    let stderr = read_bounded_utf8(&err_path, max_output_bytes);
    let _ = fs::remove_dir_all(&scratch);
    Ok(SubprocessOutcome {
        exit_code,
        timed_out,
        stdout,
        stderr,
    })
}

/// Polls `child` up to `timeout` and terminates the entire isolated process tree on budget overrun.
pub(crate) fn wait_child_bounded(
    child: &mut Child,
    guard: &ProcessTreeGuard,
    timeout: Duration,
) -> (i32, bool) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (status.code().unwrap_or(1), false),
            Ok(None) if Instant::now() >= deadline => {
                guard.terminate(child);
                let _ = child.wait();
                return (124, true);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => return (1, false),
        }
    }
}

fn create_unique_scratch_dir() -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = HOOK_SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
    let scratch =
        std::env::temp_dir().join(format!("taxis-hook-{}-{nanos}-{seq}", std::process::id()));
    fs::create_dir(&scratch).map_err(|err| format!("create hook scratch dir: {err}"))?;
    Ok(scratch)
}

fn prepare_stdio_files(
    scratch: &Path,
    stdin_bytes: &[u8],
) -> Result<(File, File, File, PathBuf, PathBuf), String> {
    let stdin_path = scratch.join("stdin.json");
    fs::write(&stdin_path, stdin_bytes).map_err(|err| format!("write hook stdin: {err}"))?;
    let stdin_file = File::open(&stdin_path).map_err(|err| format!("open hook stdin: {err}"))?;
    let (out_path, err_path) = (scratch.join("stdout.log"), scratch.join("stderr.log"));
    let out_file =
        File::create(&out_path).map_err(|err| format!("create stdout capture: {err}"))?;
    let err_file =
        File::create(&err_path).map_err(|err| format!("create stderr capture: {err}"))?;
    Ok((stdin_file, out_file, err_file, out_path, err_path))
}

fn read_bounded_utf8(path: &Path, max_bytes: usize) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::with_capacity(max_bytes.min(8192));
    let _ = file.take(max_bytes as u64).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}
