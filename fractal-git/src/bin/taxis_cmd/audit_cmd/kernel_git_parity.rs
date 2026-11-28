//! Module: taxis_cmd::audit_cmd::kernel_git_parity — Native Git Plumbing Object Parity
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity.rs
//! Architecture Role: Pure-Rust Git object framing, canonical tree sorting, and SHA-1 parity
//!   verifier (`FGT-OBJ-001`, `FGT-ALG-001`) executing deterministic golden vectors plus live
//!   differential comparison against system `git` inside a RAII-guarded scratch bare repository.
//!
//! Domain Governance Rules: FGT-OBJ-001, FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

#[path = "kernel_git_parity_commits.rs"]
mod kernel_git_parity_commits;
#[path = "kernel_git_parity_golden.rs"]
mod kernel_git_parity_golden;
#[path = "kernel_git_parity_live.rs"]
mod kernel_git_parity_live;
#[path = "kernel_git_parity_tags.rs"]
mod kernel_git_parity_tags;
#[path = "kernel_git_parity_tree_fixtures.rs"]
mod kernel_git_parity_tree_fixtures;
#[path = "kernel_git_parity_trees.rs"]
mod kernel_git_parity_trees;
#[cfg(test)]
#[path = "tests/kernel_git_parity.rs"]
mod tests;

use std::fmt::Arguments;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use fg_core::models::FileMode;
use fg_object::GitTreeEntry;

use self::kernel_git_parity_commits::CommitSpec;
use self::kernel_git_parity_golden::verify_golden_vectors;
use self::kernel_git_parity_live::run_live_git_differential;

static SCRATCH_REPO_SEQ: AtomicU64 = AtomicU64::new(0);

/// Result of running native Git plumbing object parity verification.
#[derive(Debug, Clone)]
pub(super) struct GitParityReport {
    /// True when all golden vectors and required differential checks passed.
    pub(super) passed: bool,
    /// Total number of object parity vectors evaluated.
    pub(super) vectors_checked: usize,
    /// True when live differential comparison against system `git` executed.
    pub(super) git_differential_executed: bool,
    /// Detected `git --version` banner when available.
    pub(super) git_version: Option<String>,
    /// Collected parity divergence diagnostics (`FGT-OBJ-001`).
    pub(super) violations: Vec<String>,
}

/// RAII-guarded temporary bare Git repository used during live differential parity execution.
pub(super) struct ScratchBareRepo {
    path: PathBuf,
}

impl ScratchBareRepo {
    /// Initializes an empty bare scratch repository with `git_bin` and returns its cleanup guard.
    pub(super) fn create(git_bin: &str) -> Result<Self, String> {
        let seq = SCRATCH_REPO_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("taxis-git-parity-{}-{seq}", std::process::id()));
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("create scratch parity repo '{}': {err}", dir.display()))?;
        let guard = Self { path: dir };
        let output = Command::new(git_bin)
            .args(["init", "--quiet", "--bare"])
            .arg(&guard.path)
            .output()
            .map_err(|err| format!("spawn '{git_bin} init --bare': {err}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("'{git_bin} init --bare' failed: {stderr}"));
        }
        Ok(guard)
    }

    /// Returns the filesystem path of the scratch bare `.git` directory.
    pub(super) fn git_dir(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchBareRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Formats a parity violation using a caller-owned reusable scratch buffer without loop `format!`.
pub(super) fn push_parity_violation(
    violations: &mut Vec<String>,
    scratch: &mut String,
    args: Arguments<'_>,
) {
    scratch.clear();
    let _ = std::fmt::Write::write_fmt(scratch, args);
    violations.push(scratch.to_owned());
}

/// Runs deterministic golden-vector checks and optional/required live `git` differential parity.
pub(super) fn audit_git_object_parity(require_git: bool) -> GitParityReport {
    let mut violations = Vec::new();
    let vectors_checked = verify_golden_vectors(&mut violations);
    finish_git_differential(require_git, "git", vectors_checked, violations)
}

/// Completes parity evaluation against `git_bin` after golden vector verification.
pub(super) fn finish_git_differential(
    require_git: bool,
    git_bin: &str,
    mut vectors_checked: usize,
    mut violations: Vec<String>,
) -> GitParityReport {
    let git_version = probe_git_version(git_bin);
    let Some(version_str) = git_version else {
        if require_git {
            violations.push(
                "FGT-OBJ-001: --require-git requested but system git binary is unavailable"
                    .to_owned(),
            );
        }
        return GitParityReport {
            passed: violations.is_empty(),
            vectors_checked,
            git_differential_executed: false,
            git_version: None,
            violations,
        };
    };

    let diff_count = run_live_git_differential(git_bin, &mut violations);
    vectors_checked += diff_count;

    GitParityReport {
        passed: violations.is_empty(),
        vectors_checked,
        git_differential_executed: true,
        git_version: Some(version_str),
        violations,
    }
}

fn probe_git_version(git_bin: &str) -> Option<String> {
    let output = Command::new(git_bin).arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Invokes `git` with explicit stdin bytes and environment overrides against `git_dir`.
pub(super) fn run_git_stdin(
    git_bin: &str,
    git_dir: &Path,
    args: &[&str],
    stdin_bytes: &[u8],
    extra_env: &[(&str, &str)],
) -> Result<String, String> {
    let mut cmd = Command::new(git_bin);
    cmd.arg("--git-dir")
        .arg(git_dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for &(key, val) in extra_env {
        cmd.env(key, val);
    }
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("spawn {git_bin}: {err}"))?;
    if let Some(mut stdin_pipe) = child.stdin.take() {
        stdin_pipe
            .write_all(stdin_bytes)
            .map_err(|err| format!("write stdin to {git_bin}: {err}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("wait {git_bin}: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {:?} exited non-zero: {stderr}", args));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Hashes and stores a blob payload inside `git_dir` using `git hash-object -w --stdin`.
pub(super) fn git_hash_object_blob(
    git_bin: &str,
    git_dir: &Path,
    payload: &[u8],
) -> Result<String, String> {
    run_git_stdin(
        git_bin,
        git_dir,
        &["hash-object", "-w", "--stdin"],
        payload,
        &[],
    )
}

/// Builds a canonical Git tree inside `git_dir` using `git mktree`.
pub(super) fn git_mktree(
    git_bin: &str,
    git_dir: &Path,
    entries: &[GitTreeEntry],
) -> Result<String, String> {
    let mut input = String::new();
    for entry in entries {
        let kind_label = if entry.mode.is_tree() {
            "tree"
        } else if entry.mode == FileMode::Gitlink {
            "commit"
        } else {
            "blob"
        };
        input.push_str(entry.mode.as_octal_str());
        input.push(' ');
        input.push_str(kind_label);
        input.push(' ');
        input.push_str(&entry.oid_hex());
        input.push('\t');
        input.push_str(&entry.name);
        input.push('\n');
    }
    run_git_stdin(git_bin, git_dir, &["mktree"], input.as_bytes(), &[])
}

/// Reads canonical raw entry names from `git ls-tree` with `core.quotepath=false`.
pub(super) fn git_ls_tree_names(
    git_bin: &str,
    git_dir: &Path,
    tree_hex: &str,
) -> Result<Vec<String>, String> {
    let output = Command::new(git_bin)
        .arg("--git-dir")
        .arg(git_dir)
        .args(["-c", "core.quotepath=false", "ls-tree", tree_hex])
        .output()
        .map_err(|err| format!("spawn git ls-tree: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut names = Vec::new();
    for line in text.lines() {
        if let Some((_, name)) = line.split_once('\t') {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

/// Creates a canonical commit inside `git_dir` using `git commit-tree`.
fn git_commit_tree(git_bin: &str, git_dir: &Path, spec: &CommitSpec<'_>) -> Result<String, String> {
    let mut args = Vec::with_capacity(2 + spec.parents.len() * 2);
    args.push("commit-tree");
    args.push(spec.tree_hex);
    for parent in spec.parents {
        args.push("-p");
        args.push(parent);
    }
    let author_date = format!("{} {}", spec.author.timestamp_sec, spec.author.tz_offset);
    let committer_date = format!(
        "{} {}",
        spec.committer.timestamp_sec, spec.committer.tz_offset
    );
    let env_vars = [
        ("GIT_AUTHOR_NAME", spec.author.name.as_str()),
        ("GIT_AUTHOR_EMAIL", spec.author.email.as_str()),
        ("GIT_AUTHOR_DATE", author_date.as_str()),
        ("GIT_COMMITTER_NAME", spec.committer.name.as_str()),
        ("GIT_COMMITTER_EMAIL", spec.committer.email.as_str()),
        ("GIT_COMMITTER_DATE", committer_date.as_str()),
    ];
    run_git_stdin(git_bin, git_dir, &args, spec.message.as_bytes(), &env_vars)
}

/// Writes an annotated tag object inside `git_dir` using `git mktag`.
pub(super) fn git_mktag(git_bin: &str, git_dir: &Path, payload: &[u8]) -> Result<String, String> {
    run_git_stdin(git_bin, git_dir, &["mktag"], payload, &[])
}
