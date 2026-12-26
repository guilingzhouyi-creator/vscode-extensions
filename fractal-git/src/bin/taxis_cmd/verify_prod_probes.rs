//! Module: taxis_cmd::verify_prod_probes — Live Runtime & Kernel Logging Probes
//! File Path: src/bin/taxis_cmd/verify_prod_probes.rs
//! Architecture Role: Executes stripped binary process probes verifying release feature flags,
//!   fail-closed refusal of dev-ops commands, and end-to-end sandbox VCS + JSONL diagnostics.
//! Dependencies & Triggers: Invoked by `verify_prod::handle_verify_prod` under `--features dev-ops`.
//! Responsibilities: Spawn isolated child processes without modifying workspace state.
//! Exit Semantics & Design Rationale: RAII cleanup drops sandbox scratch dirs even on failed assertions.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static PROBE_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempSandboxGuard {
    root: PathBuf,
}

impl TempSandboxGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("{prefix}-{}-{seq}", std::process::id()));
        if root.exists() {
            let _ = fs::remove_dir_all(&root);
        }
        fs::create_dir_all(&root)
            .map_err(|err| format!("failed to create probe sandbox {}: {err}", root.display()))?;
        Ok(Self { root })
    }
}

impl Drop for TempSandboxGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub(super) fn find_pdb_or_debug_files(dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_pdb_or_debug_files(&path, out);
            continue;
        }
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if lower.ends_with(".pdb")
            || lower.ends_with(".dbg")
            || lower.ends_with(".dwp")
            || lower.ends_with(".dsym")
        {
            out.push(path.to_string_lossy().into_owned());
        }
    }
}

pub(super) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let first = needle[0];
    let mut offset = 0usize;
    let limit = haystack.len() - needle.len();
    while offset <= limit {
        let Some(pos) = haystack[offset..=limit].iter().position(|&b| b == first) else {
            return false;
        };
        let candidate = offset + pos;
        if &haystack[candidate..candidate + needle.len()] == needle {
            return true;
        }
        offset = candidate + 1;
    }
    false
}

fn check_version_marker(
    stdout: &str,
    label: &str,
    marker: &str,
    violations: &mut Vec<String>,
) -> bool {
    if stdout.contains(marker) {
        return true;
    }
    violations.push(format!(
        "VERIFY-05: {label} version output missing '{marker}'"
    ));
    false
}

fn check_forbidden_subcommand(
    bin_path: &Path,
    label: &str,
    forbidden_cmd: &[&str],
    violations: &mut Vec<String>,
) -> bool {
    match Command::new(bin_path).args(forbidden_cmd).output() {
        Ok(out) if !out.status.success() => true,
        Ok(_) => {
            violations.push(format!(
                "VERIFY-05: {label} unexpectedly accepted dev-ops command {:?}",
                forbidden_cmd
            ));
            false
        }
        Err(err) => {
            violations.push(format!(
                "VERIFY-05: failed spawning {label} {:?}: {err}",
                forbidden_cmd
            ));
            false
        }
    }
}

fn run_sandbox_repo_cmd(
    bin_path: &Path,
    repo: &Path,
    args: &[&str],
    label: &str,
    violations: &mut Vec<String>,
) -> bool {
    let out = Command::new(bin_path)
        .current_dir(repo)
        .args(args)
        .env("TAXIS_NO_DAEMON", "1")
        .env("GIT_AUTHOR_NAME", "Taxis Verify")
        .env("GIT_AUTHOR_EMAIL", "verify@taxis.local")
        .env("GIT_COMMITTER_NAME", "Taxis Verify")
        .env("GIT_COMMITTER_EMAIL", "verify@taxis.local")
        .output();
    match out {
        Ok(ref output) if output.status.success() => true,
        Ok(output) => {
            violations.push(format!(
                "VERIFY-06: {label} {:?} failed in sandbox: {}",
                args,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
            false
        }
        Err(err) => {
            violations.push(format!("VERIFY-06: {label} {:?} spawn failed: {err}", args));
            false
        }
    }
}

fn check_diag_json_line(line: &str, label: &str, violations: &mut Vec<String>) -> Result<bool, ()> {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(line) else {
        violations.push(format!(
            "VERIFY-06: {label} emitted invalid JSONL diagnostic line"
        ));
        return Err(());
    };
    Ok(
        parsed["level"].as_str() == Some("DEBUG")
            && parsed["subcommand"].as_str() == Some("status"),
    )
}

pub(super) fn verify_runtime_cli_isolation(
    bin_path: &Path,
    label: &str,
    violations: &mut Vec<String>,
) -> bool {
    let mut passed = true;
    match Command::new(bin_path).arg("version").output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for required in [
                "profile=release",
                "bench=false",
                "dev_ops=false",
                "testing=false",
            ] {
                if !check_version_marker(&stdout, label, required, violations) {
                    passed = false;
                }
            }
        }
        Ok(out) => {
            violations.push(format!(
                "VERIFY-05: {label} version exited with {:?}",
                out.status.code()
            ));
            passed = false;
        }
        Err(err) => {
            violations.push(format!("VERIFY-05: failed spawning {label} version: {err}"));
            return false;
        }
    }

    for forbidden_cmd in [
        &["bench", "--level", "1"][..],
        &["verify-prod"][..],
        &["bench-gate"][..],
        &["audit", "kernel", "--topology"][..],
    ] {
        if !check_forbidden_subcommand(bin_path, label, forbidden_cmd, violations) {
            passed = false;
        }
    }
    passed
}

pub(super) fn verify_sandbox_diagnostics_probe(
    bin_path: &Path,
    label: &str,
    violations: &mut Vec<String>,
) -> bool {
    let sandbox = match TempSandboxGuard::create("taxis-verify-prod") {
        Ok(guard) => guard,
        Err(err) => {
            violations.push(format!("VERIFY-06: {err}"));
            return false;
        }
    };
    let repo = sandbox.root.join("repo");
    if let Err(err) = fs::create_dir_all(&repo) {
        violations.push(format!("VERIFY-06: mkdir repo failed: {err}"));
        return false;
    }

    let init_out = Command::new(bin_path)
        .current_dir(&repo)
        .args(["init", "--dev"])
        .env("TAXIS_NO_DAEMON", "1")
        .output();
    if !init_out.as_ref().is_ok_and(|o| o.status.success()) {
        violations.push(format!("VERIFY-06: {label} `init --dev` failed in sandbox"));
        return false;
    }

    if let Err(err) = fs::write(repo.join("sample.txt"), "hello taxis kernel logging\n") {
        violations.push(format!("VERIFY-06: write sample.txt failed: {err}"));
        return false;
    }

    for args in [
        &["add", "sample.txt"][..],
        &[
            "commit",
            "-m",
            "chore(sample.txt): record sandbox diagnostics probe\n\n[Why]\n- Verify commit path in stripped production binary.\n\n[Verification]\n- Executed in isolated sandbox probe.\n",
        ][..],
    ] {
        if !run_sandbox_repo_cmd(bin_path, &repo, args, label, violations) {
            return false;
        }
    }

    let diag_file = sandbox.root.join("kernel-diag.jsonl");
    let status_out = Command::new(bin_path)
        .current_dir(&repo)
        .arg("--log-level")
        .arg("debug")
        .arg("--log-file")
        .arg(&diag_file)
        .arg("status")
        .env("TAXIS_NO_DAEMON", "1")
        .output();
    if !status_out.as_ref().is_ok_and(|o| o.status.success()) {
        violations.push(format!(
            "VERIFY-06: {label} `status` with diagnostics failed"
        ));
        return false;
    }

    let Ok(diag_content) = fs::read_to_string(&diag_file) else {
        violations.push(format!(
            "VERIFY-06: {label} did not emit JSONL diagnostics at {}",
            diag_file.display()
        ));
        return false;
    };
    let mut found_status_debug = false;
    for line in diag_content.lines().filter(|l| !l.trim().is_empty()) {
        match check_diag_json_line(line, label, violations) {
            Ok(true) => found_status_debug = true,
            Ok(false) => {}
            Err(()) => return false,
        }
    }
    if !found_status_debug {
        violations.push(format!(
            "VERIFY-06: {label} JSONL diagnostics missing DEBUG record for 'status'"
        ));
        return false;
    }
    true
}
