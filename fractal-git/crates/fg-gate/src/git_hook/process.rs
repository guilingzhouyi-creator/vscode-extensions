//! Module: fg-gate — Git Hook Subprocess Spawning & Stream Capture
//! File Path: crates/fg-gate/src/git_hook/process.rs
//! Architecture Role: Builds hook child commands, feeds optional stdin, enforces wall-clock
//!   timeouts, and captures tail-bounded stdout/stderr streams.
//! Dependencies & Triggers: Internal submodule of `fg-gate::git_hook`.
//! Responsibilities: Construct `Command` with forward-slash hook paths, poll subprocess completion
//!   with kill-on-timeout fallback, and truncate captured output streams.
//! Exit Semantics & Design Rationale: Timed-out processes are killed and reported as
//!   `SpawnOutcome::TimedOut` without blocking on inherited grandchild pipe descriptors.
//!
//! Domain Governance Rules: FGT-GAT-001 (hook contracts), FGT-COR-001.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{hook_argument_path, HOOK_POLL_INTERVAL};

/// Maximum number of characters retained from each captured hook output stream.
const OUTPUT_TAIL_LIMIT: usize = 4096;

/// Maximum raw bytes retained per stream in memory while draining pipes to EOF.
const MAX_STREAM_CAPTURE_BYTES: usize = 64 * 1024;

/// Captured result of one spawned interpreter attempt.
pub(super) enum SpawnOutcome {
    /// The hook finished and its streams were collected.
    Completed(std::process::Output),
    /// The wall-clock budget expired and the hook was terminated.
    TimedOut,
}

/// Builds the command that runs one hook file, optionally through a POSIX shell.
pub(super) fn build_command(shell: Option<&str>, hook_path: &Path) -> Command {
    match shell {
        Some(program) => {
            let mut command = Command::new(program);
            command.arg(hook_argument_path(hook_path));
            command
        }
        None => Command::new(hook_path),
    }
}

/// Drains a child pipe completely until EOF so the child never blocks on a full 64 KiB OS pipe,
/// retaining only the trailing [`MAX_STREAM_CAPTURE_BYTES`] window.
fn spawn_stream_reader<R: Read + Send + 'static>(mut reader: R) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut collected = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    collected.extend_from_slice(&buf[..n]);
                    if collected.len() > MAX_STREAM_CAPTURE_BYTES * 2 {
                        let keep_from = collected.len() - MAX_STREAM_CAPTURE_BYTES;
                        collected.drain(..keep_from);
                    }
                }
            }
        }
        if collected.len() > MAX_STREAM_CAPTURE_BYTES {
            let keep_from = collected.len() - MAX_STREAM_CAPTURE_BYTES;
            collected.drain(..keep_from);
        }
        collected
    })
}

/// Feeds optional stdin into the hook process and collects its captured output.
///
/// Stdout and stderr are drained concurrently on dedicated reader threads while polling
/// `try_wait()` so hooks emitting more than the OS pipe buffer never deadlock. A hook that
/// exceeds the budget is killed and reported without joining reader threads, because
/// grandchildren may keep inherited pipe descriptors open after their parent was terminated.
pub(super) fn capture_child_output(
    mut child: Child,
    stdin: Option<&str>,
    timeout: Duration,
) -> std::io::Result<SpawnOutcome> {
    let stdout_handle = child.stdout.take().map(spawn_stream_reader);
    let stderr_handle = child.stderr.take().map(spawn_stream_reader);

    let stdin_handle = if let Some(input) = stdin {
        child.stdin.take().map(|mut pipe| {
            let bytes = input.as_bytes().to_vec();
            std::thread::spawn(move || {
                let write_outcome = pipe.write_all(&bytes);
                drop(pipe);
                match write_outcome {
                    Ok(()) => Ok(()),
                    Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
                    Err(err) => Err(err),
                }
            })
        })
    } else {
        drop(child.stdin.take());
        None
    };

    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            if let Some(handle) = stdin_handle {
                if let Ok(Err(io_err)) = handle.join() {
                    return Err(io_err);
                }
            }
            let stdout = stdout_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            let stderr = stderr_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            return Ok(SpawnOutcome::Completed(std::process::Output {
                status,
                stdout,
                stderr,
            }));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(SpawnOutcome::TimedOut);
        }
        std::thread::sleep(HOOK_POLL_INTERVAL);
    }
}

/// Keeps only the trailing portion of one captured hook stream.
pub(super) fn capture_tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_end();
    let character_count = trimmed.chars().count();
    if character_count <= OUTPUT_TAIL_LIMIT {
        return trimmed.to_string();
    }
    trimmed
        .chars()
        .skip(character_count - OUTPUT_TAIL_LIMIT)
        .collect()
}
