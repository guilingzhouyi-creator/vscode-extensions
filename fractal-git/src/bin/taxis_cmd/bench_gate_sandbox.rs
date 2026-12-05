//! Module: taxis_cmd::bench_gate_sandbox — Isolated Sandbox CLI Latency Probes
//! File Path: src/bin/taxis_cmd/bench_gate_sandbox.rs
//! Architecture Role: Measures cold-start and end-to-end command execution latency against the
//!   stripped production binary inside a self-cleaning scratch repository (`Layer 3: sandboxCli`).
//! Dependencies & Triggers: Called by `bench_gate::handle_bench_gate` (`dev-ops` only).
//! Responsibilities: Provision isolated repo fixtures and collect median/p95 CLI timings.
//! Exit Semantics & Design Rationale: Uses `TAXIS_NO_DAEMON=1` and RAII scratch dirs for parity.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use super::bench_gate_stats::{summarize_samples, TimingSummary};

static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(1);

struct GateSandboxGuard {
    root: PathBuf,
}

impl GateSandboxGuard {
    fn new() -> Result<Self, String> {
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("taxis-bench-gate-{}-{seq}", std::process::id()));
        if root.exists() {
            let _ = fs::remove_dir_all(&root);
        }
        fs::create_dir_all(&root).map_err(|err| format!("mkdir {}: {err}", root.display()))?;
        Ok(Self { root })
    }
}

impl Drop for GateSandboxGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn timed_cli(bin: &Path, cwd: &Path, args: &[&str]) -> Result<f64, String> {
    let start = Instant::now();
    let out = Command::new(bin)
        .current_dir(cwd)
        .args(args)
        .env("TAXIS_NO_DAEMON", "1")
        .env("GIT_AUTHOR_NAME", "Taxis Bench")
        .env("GIT_AUTHOR_EMAIL", "bench@taxis.local")
        .env("GIT_COMMITTER_NAME", "Taxis Bench")
        .env("GIT_COMMITTER_EMAIL", "bench@taxis.local")
        .output()
        .map_err(|err| format!("spawn {} {:?}: {err}", bin.display(), args))?;
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    if !out.status.success() {
        return Err(format!(
            "{} {:?} exited with {:?}: {}",
            bin.display(),
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(elapsed_ms)
}

fn measure_cli_op<F: FnMut() -> Result<f64, String>>(
    warmup: usize,
    iterations: usize,
    mut op: F,
) -> Result<TimingSummary, String> {
    for _ in 0..warmup {
        let _ = op()?;
    }
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        samples.push(op()?);
    }
    Ok(summarize_samples(&samples))
}

const BENCH_COMMIT_MSG: &str = "chore(main.rs): update bench gate fixture snapshot\n\n[Why]\n- Benchmark commit and diff round-trip in isolated sandbox.\n\n[Verification]\n- Automated sandbox benchmark probe.\n";

pub(super) fn expected_binary_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["taxis-ast.exe", "taxis-slim.exe", "taxis.exe"]
    } else {
        &["taxis-ast", "taxis-slim", "taxis"]
    }
}

pub(super) fn resolve_cli_probe_binary(dist_dir: &Path) -> Option<PathBuf> {
    for name in expected_binary_names() {
        let candidate = dist_dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn push_sandbox_outcome(
    name: &str,
    res: Result<TimingSummary, String>,
    sandbox_cases: &mut Vec<(String, TimingSummary)>,
    violations: &mut Vec<String>,
) {
    match res {
        Ok(summary) => sandbox_cases.push((name.to_string(), summary)),
        Err(err) => violations.push(format!("{name}: {err}")),
    }
}

pub(super) fn measure_sandbox_cli_suite(
    cli_bin: &Path,
    warmup: usize,
    iterations: usize,
    violations: &mut Vec<String>,
) -> Vec<(String, TimingSummary)> {
    let mut sandbox_cases = Vec::new();
    let guard = match GateSandboxGuard::new() {
        Ok(guard) => guard,
        Err(err) => {
            violations.push(err);
            return sandbox_cases;
        }
    };
    let seed_repo = guard.root.join("seed_repo");
    if let Err(err) = fs::create_dir_all(&seed_repo) {
        violations.push(format!("mkdir sandbox repo: {err}"));
        return sandbox_cases;
    }
    if let Err(err) = timed_cli(cli_bin, &seed_repo, &["init", "--dev"])
        .and_then(|_| {
            fs::write(seed_repo.join("main.rs"), "pub fn tick() -> u64 { 0 }\n")
                .map_err(|e| e.to_string())
        })
        .and_then(|_| timed_cli(cli_bin, &seed_repo, &["add", "main.rs"]))
        .and_then(|_| timed_cli(cli_bin, &seed_repo, &["commit", "-m", BENCH_COMMIT_MSG]))
        .and_then(|_| {
            fs::write(seed_repo.join("main.rs"), "pub fn tick() -> u64 { 1 }\n")
                .map_err(|e| e.to_string())
        })
        .and_then(|_| timed_cli(cli_bin, &seed_repo, &["add", "main.rs"]))
        .and_then(|_| timed_cli(cli_bin, &seed_repo, &["commit", "-m", BENCH_COMMIT_MSG]))
    {
        violations.push(format!("sandbox setup failed: {err}"));
        return sandbox_cases;
    }

    let mut commit_counter = 1u64;
    let mut init_counter = 0u64;
    let specs: Vec<(&str, Result<TimingSummary, String>)> = vec![
        (
            "cli_version",
            measure_cli_op(warmup, iterations, || {
                timed_cli(cli_bin, &seed_repo, &["version"])
            }),
        ),
        (
            "cli_help",
            measure_cli_op(warmup, iterations, || {
                timed_cli(cli_bin, &seed_repo, &["help"])
            }),
        ),
        (
            "sandbox_init",
            measure_cli_op(warmup, iterations, || {
                init_counter += 1;
                let sub = guard.root.join(format!("init_{init_counter}"));
                fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
                timed_cli(cli_bin, &sub, &["init", "--dev"])
            }),
        ),
        (
            "sandbox_status",
            measure_cli_op(warmup, iterations, || {
                timed_cli(cli_bin, &seed_repo, &["status"])
            }),
        ),
        (
            "sandbox_add_commit",
            measure_cli_op(warmup, iterations, || {
                commit_counter += 1;
                fs::write(
                    seed_repo.join("main.rs"),
                    format!("pub fn tick() -> u64 {{ {commit_counter} }}\n"),
                )
                .map_err(|e| e.to_string())?;
                let t1 = timed_cli(cli_bin, &seed_repo, &["add", "main.rs"])?;
                let t2 = timed_cli(cli_bin, &seed_repo, &["commit", "-m", BENCH_COMMIT_MSG])?;
                Ok(t1 + t2)
            }),
        ),
        (
            "sandbox_diff",
            measure_cli_op(warmup, iterations, || {
                timed_cli(
                    cli_bin,
                    &seed_repo,
                    &[
                        "diff",
                        "refs/fractal/cell/cell-default/main~1",
                        "refs/fractal/cell/cell-default/main",
                    ],
                )
            }),
        ),
        (
            "sandbox_log",
            measure_cli_op(warmup, iterations, || {
                timed_cli(
                    cli_bin,
                    &seed_repo,
                    &["log", "-n", "5", "refs/fractal/cell/cell-default/main"],
                )
            }),
        ),
        (
            "sandbox_diag",
            measure_cli_op(warmup, iterations, || {
                let diag = guard.root.join("diag.jsonl");
                let dstr = diag.to_string_lossy().into_owned();
                timed_cli(
                    cli_bin,
                    &seed_repo,
                    &["--log-level", "debug", "--log-file", &dstr, "status"],
                )
            }),
        ),
    ];
    for (name, res) in specs {
        push_sandbox_outcome(name, res, &mut sandbox_cases, violations);
    }
    sandbox_cases
}
