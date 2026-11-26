//! Module: taxis_cmd::custom_hook_exec — Constrained Subprocess Execution & SM3 Seals
//! File Path: src/bin/taxis_cmd/custom_hook_exec.rs
//! Architecture Role: Implements fail-closed JSON verdict interpretation, safe path/flag validation,
//!   SM3 pinning verification, and cryptographic anti-mutation sealing over protected `.taxis`
//!   artifacts, delegating process isolation and stdio redirection to `custom_hook_proc`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-GAT-001`: Kernel-controlled hook security boundary
//! - `FGT-SAF-001`: Isolated process tree cleanup on timeout

use std::fs::{self, File};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use fg_core::crypto::sm3_hash;
use fg_core::models::ct_eq_bytes;
use fg_gate::HookVerdict;
use fg_storage::log_gc::{ANOMALY_TRACE_SUBDIR, ANOMALY_WINDOWS_FILE};

#[path = "custom_hook_proc.rs"]
mod proc_guard;

pub(crate) use proc_guard::run_constrained_subprocess;

const FORBIDDEN_SHELL_FLAGS: &[&str] = &[
    "-c",
    "-e",
    "/c",
    "/k",
    "-command",
    "-encodedcommand",
    "-enc",
];
const FORBIDDEN_SHELL_PREFIXES: &[&str] = &["/c:", "/k:", "-command=", "-encodedcommand="];

/// Captured outcome of one constrained custom hook subprocess invocation.
pub(crate) struct SubprocessOutcome {
    pub(crate) exit_code: i32,
    pub(crate) timed_out: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Cryptographic SM3 anti-mutation seal over protected `.taxis` vault, container, HEAD, and anomalies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContainerSeal {
    container_fingerprint: Option<(u64, [u8; 32], [u8; 32])>,
    vault_sm3: Option<[u8; 32]>,
    seal_sm3: Option<[u8; 32]>,
    head_sm3: Option<[u8; 32]>,
    anomaly_windows_sm3: Option<[u8; 32]>,
    anomaly_file_count: usize,
}

/// Interprets hook JSON output fail-closed: non-zero exit codes NEVER produce Pass/Warn/Skip.
pub(crate) fn interpret_hook_output(hook_id: &str, outcome: &SubprocessOutcome) -> HookVerdict {
    let trimmed = outcome.stdout.trim();
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(verdict_str) = parsed.get("verdict").and_then(serde_json::Value::as_str) {
            let reason = parsed
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            return map_json_verdict(hook_id, (verdict_str, outcome.exit_code), reason);
        }
    }
    if outcome.exit_code == 0 {
        return HookVerdict::Pass;
    }
    let detail = if !outcome.stderr.trim().is_empty() {
        outcome.stderr.trim()
    } else if !trimmed.is_empty() {
        trimmed
    } else {
        "non-zero exit status"
    };
    HookVerdict::Block {
        reason: format!(
            "custom hook '{hook_id}' exited with code {}: {detail}",
            outcome.exit_code
        ),
    }
}

/// Resolves a safe hook executable path, rejecting `.taxis` components and `:` in bare names.
pub(crate) fn resolve_safe_program(work_root: &Path, program: &str) -> Result<PathBuf, String> {
    let trimmed = program.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(format!(
            "FGT-SEC-HOOK-PATH: program '{program}' is empty or contains NUL"
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        resolve_safe_pin_path(work_root, trimmed)
    } else if trimmed.contains(':')
        || trimmed.eq_ignore_ascii_case(".taxis")
        || trimmed.contains("..")
    {
        Err(format!(
            "FGT-SEC-HOOK-PATH: bare program '{program}' violates path safety boundary"
        ))
    } else {
        Ok(PathBuf::from(trimmed))
    }
}

/// Resolves an explicit repo-relative path under `work_root`, rejecting `.taxis` components.
pub(crate) fn resolve_safe_pin_path(work_root: &Path, rel_input: &str) -> Result<PathBuf, String> {
    let trimmed = rel_input.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || has_taxis_component(trimmed) {
        return Err(format!(
            "FGT-SEC-HOOK-PATH: path '{rel_input}' violates .taxis/path safety"
        ));
    }
    let rel = trimmed.trim_start_matches("./").trim_start_matches(".\\");
    fg_core::safe_join(work_root, rel)
        .map_err(|err| format!("FGT-SEC-HOOK-PATH: path '{rel_input}' escapes root: {err}"))
}

/// Detects inline shell execution flags (`-c`, `-e`, `/c`, `/k`, `-command`, `-encodedcommand`).
pub(crate) fn has_forbidden_inline_shell_flag(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let t = arg.trim();
        FORBIDDEN_SHELL_FLAGS
            .iter()
            .any(|f| t.eq_ignore_ascii_case(f))
            || FORBIDDEN_SHELL_PREFIXES
                .iter()
                .any(|p| starts_with_ignore_ascii_case(t, p))
    })
}

/// Verifies the constant-time SM3 digest of a pinned hook target file.
pub(crate) fn verify_pinned_sm3(target: &Path, expected: &[u8; 32]) -> Result<(), String> {
    let bytes = fs::read(target).map_err(|err| {
        format!(
            "FGT-SEC-HOOK-TAMPER: unable to read pinned target '{}': {err}",
            target.display()
        )
    })?;
    if !ct_eq_bytes(&sm3_hash(&bytes), expected) {
        return Err(format!(
            "FGT-SEC-HOOK-TAMPER: SM3 digest mismatch for pinned target '{}' (tampering detected)",
            target.display()
        ));
    }
    Ok(())
}

/// Captures a cryptographic SM3 seal over protected repository state before/after hook execution.
pub(crate) fn capture_container_seal(git_dir: &Path) -> ContainerSeal {
    let common_dir = fg_topology::PolicyVaultStore::resolve_common_repo_dir(git_dir);
    let anom_dir = git_dir.join(ANOMALY_TRACE_SUBDIR);
    ContainerSeal {
        container_fingerprint: file_head_tail_sm3(&fg_native::container_path(&common_dir)),
        vault_sm3: file_sm3(&fg_topology::PolicyVaultStore::vault_path(&common_dir)),
        seal_sm3: file_sm3(&fg_topology::PolicyVaultStore::seal_path(&common_dir)),
        head_sm3: file_sm3(&git_dir.join("HEAD")),
        anomaly_windows_sm3: file_sm3(&anom_dir.join(ANOMALY_WINDOWS_FILE)),
        anomaly_file_count: count_anomaly_files(&anom_dir),
    }
}

fn map_json_verdict(hook_id: &str, status: (&str, i32), reason: String) -> HookVerdict {
    let (verdict_str, exit_code) = status;
    match verdict_str.to_ascii_lowercase().as_str() {
        "pass" if exit_code == 0 => HookVerdict::Pass,
        "warn" if exit_code == 0 => HookVerdict::Warn { message: reason },
        "skip" if exit_code == 0 => HookVerdict::Skip { reason },
        "pass" | "warn" | "skip" => HookVerdict::Block {
            reason: format!(
                "custom hook '{hook_id}' reported '{verdict_str}' with exit code {exit_code}"
            ),
        },
        "block" => HookVerdict::Block {
            reason: if reason.is_empty() {
                format!("custom hook '{hook_id}' returned block verdict")
            } else {
                reason
            },
        },
        _ => HookVerdict::Block {
            reason: format!("custom hook '{hook_id}' emitted unknown verdict '{verdict_str}'"),
        },
    }
}

fn has_taxis_component(raw: &str) -> bool {
    raw.split(['/', '\\'])
        .any(|segment| segment.eq_ignore_ascii_case(".taxis"))
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn file_sm3(path: &Path) -> Option<[u8; 32]> {
    fs::read(path).ok().map(|bytes| sm3_hash(&bytes))
}

fn file_head_tail_sm3(path: &Path) -> Option<(u64, [u8; 32], [u8; 32])> {
    let mut file = File::open(path).ok()?;
    let total_len = file.metadata().ok()?.len();
    let window = usize::try_from(total_len.min(4096)).unwrap_or(4096);
    let (mut head_buf, mut tail_buf) = ([0u8; 4096], [0u8; 4096]);
    file.read_exact(&mut head_buf[..window]).ok()?;
    file.seek(SeekFrom::Start(total_len.saturating_sub(4096)))
        .ok()?;
    file.read_exact(&mut tail_buf[..window]).ok()?;
    Some((
        total_len,
        sm3_hash(&head_buf[..window]),
        sm3_hash(&tail_buf[..window]),
    ))
}

fn count_anomaly_files(anom_dir: &Path) -> usize {
    fs::read_dir(anom_dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with("anom-"))
            })
            .count()
    })
}
