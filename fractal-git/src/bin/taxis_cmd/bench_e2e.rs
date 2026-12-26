//! Module: taxis_cmd::bench_e2e — End-to-End Benchmark CLI Subcommand Dispatcher
//! File Path: src/bin/taxis_cmd/bench_e2e.rs
//! Architecture Role: Dispatches single-threaded E2E clone vs progressive projection benchmarks,
//!   persists JSON baselines, and validates monotonic performance ratchets.
//! Dependencies & Triggers: Dispatched by `taxis bench --e2e` or `taxis bench --level 4`.
//! Responsibilities: E2E benchmark execution, CLI argument parsing, baseline verification and persistence.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocations on fast paths
//! - `TB-REGRESSION`: Monotonic 15% tolerance performance ratchet with noise floor guards

use std::{
    env,
    path::{Path, PathBuf},
    time::Instant,
};

use fg_core::models::{BranchEnforcementTier, EnforcementTier, Oid};
use fg_index::{AttributeSet, IgnoreMatcher};
use fg_native::{LayoutMode, MutationOutcome, RepoDocument, RepoLayout};
use fractal_git::bench::e2e::create_bench_temp_dir;
use fractal_git::bench::{
    BenchmarkProfile, E2eBenchmarkOptions, E2eBenchmarkReport, TaxisBenchmarkSuite,
};
use fractal_git::constants::cli::CliTag;
use fractal_git::server::IpcMessage;
use fractal_git::IpcCodec;

use super::bench::resolve_baseline_file;
use super::common::{fail_fatal, fail_io, find_arg_value, print_json, CliContext};
use super::{
    daemon::DaemonHotSession, repo_view::RepoView, status_collect::collect_status_with_untracked,
};

/// Directory holding the frozen baselines, relative to the crate root.
const BASELINE_DIR: &str = "baselines";

/// Dispatches End-to-End single-threaded clone & progressive projection benchmark execution.
pub fn handle_e2e_bench(ctx: &CliContext) {
    let workload_path = find_arg_value(&ctx.args, &["-w", "--workload"]).map(PathBuf::from);
    let iterations = find_arg_value(&ctx.args, &["-i", "--iterations", "-m", "--multiplier"])
        .and_then(|val| val.parse::<usize>().ok())
        .unwrap_or(3)
        .max(1);
    let target_file = find_arg_value(&ctx.args, &["--target-file"])
        .unwrap_or("crates/core/src/lib.rs")
        .to_string();
    let scoped_path = find_arg_value(&ctx.args, &["--scope"])
        .unwrap_or("crates/core")
        .to_string();
    let native_only = ctx.args.iter().any(|arg| arg == "--native-only");
    let with_native = native_only
        || ctx
            .args
            .iter()
            .any(|a| a == "--native" || a == "--with-native");
    if native_only {
        let native = run_native_or_exit(iterations);
        return emit_output(ctx.json_mode, &native, &native.render_table());
    }

    let options = E2eBenchmarkOptions {
        workload_path,
        iterations,
        target_file,
        scoped_path,
        single_threaded: true,
    };
    let report = match TaxisBenchmarkSuite::run_e2e_suite(&options) {
        Ok(rep) => rep,
        Err(err) => fail_fatal(format!("E2E benchmark execution failed: {err}")),
    };
    if let Some(save_file) = find_arg_value(&ctx.args, &["--save-baseline"]).map(PathBuf::from) {
        save_e2e_baseline(&save_file, &report);
    }
    if let Some(verify_arg) = find_arg_value(&ctx.args, &["--verify-baseline"]).map(PathBuf::from) {
        verify_e2e_baseline(&verify_arg, &report);
    }

    if with_native {
        let native = run_native_or_exit(iterations);
        let combined = format!("{}{}", report.render_table(), native.render_table());
        emit_output(
            ctx.json_mode,
            &serde_json::json!({ "e2e": report, "native": native }),
            &combined,
        );
    } else {
        emit_output(ctx.json_mode, &report, &report.render_table());
    }
}

fn emit_output<T: serde::Serialize>(json_mode: bool, value: &T, table: &str) {
    if json_mode {
        print_json(value);
    } else {
        print!("{table}");
    }
}

fn run_native_or_exit(iterations: usize) -> NativeE2eScenarioReport {
    run_native_e2e_scenarios(iterations)
        .unwrap_or_else(|err| fail_fatal(format!("Native E2E benchmark failed: {err}")))
}

/// Measured latency summary for one native TAXC/CLI/IPC scenario.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct NativeScenarioMetric {
    /// Stable scenario identifier.
    pub scenario: String,
    /// Measured iteration count.
    pub iterations: usize,
    /// Total elapsed microseconds.
    pub total_us: u64,
    /// Mean latency per iteration in nanoseconds.
    pub avg_ns: u64,
    /// Domain check outcome verified by the scenario.
    pub verified: bool,
}

/// Aggregated report covering TAXC container, CLI hot-path, and daemon IPC E2E scenarios.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct NativeE2eScenarioReport {
    /// Active build profile label (`debug` or `release`).
    pub profile: String,
    /// Individual scenario measurements.
    pub scenarios: Vec<NativeScenarioMetric>,
}

impl NativeE2eScenarioReport {
    /// Renders a human-readable summary table for terminal output.
    #[must_use]
    pub fn render_table(&self) -> String {
        use std::fmt::Write as _;

        let mut out = format!("\nNative E2E ({})\n", self.profile);
        for s in &self.scenarios {
            let _ = writeln!(
                out,
                "  {:<42} iters={:<4} total={}us avg={}ns ok={}",
                s.scenario, s.iterations, s.total_us, s.avg_ns, s.verified
            );
        }
        out
    }
}

/// Runs native TAXC container, CLI hot-path, and Daemon IPC E2E benchmark scenarios.
///
/// # Errors
/// Returns a descriptive error string if fixture setup, container mutation, CLI lookup, or IPC fails.
pub fn run_native_e2e_scenarios(iterations: usize) -> Result<NativeE2eScenarioReport, String> {
    let rounds = iterations.max(1);
    let root = create_bench_temp_dir("taxis_e2e_native").map_err(|e| e.to_string())?;
    let outcome = run_native_e2e_in_dir(&root, rounds).map_err(|e| e.to_string());
    let _ = std::fs::remove_dir_all(&root);
    outcome
}

fn run_native_e2e_in_dir(
    root: &Path,
    rounds: usize,
) -> Result<NativeE2eScenarioReport, Box<dyn std::error::Error>> {
    let doc = RepoDocument::for_new_repository(LayoutMode::Dev)?;
    let (tf, bf) = (EnforcementTier::Native, BranchEnforcementTier::Native);
    let created = RepoLayout::dev(root).initialize_with_policy(&doc, tf, bf, false)?;
    std::fs::write(root.join(".gitignore"), "*.log\n")?;
    std::fs::write(root.join(".gitattributes"), "*.rs text\n")?;
    std::fs::write(root.join("lib.rs"), "pub fn ready() -> bool { true }\n")?;
    let sample_oid = Oid::from_bytes([0xab; 20]);
    let t_taxc = Instant::now();
    for idx in 0..rounds {
        RepoDocument::mutate_sections_atomic(&created.container_path, |txn| {
            txn.wkfl_mut()?.cherry_pick_head = if idx % 2 == 0 { Some(sample_oid) } else { None };
            Ok(MutationOutcome::Commit(()))
        })?;
    }
    let before = std::fs::read(&created.container_path)?;
    let mut unchanged_ok = true;
    for _ in 0..rounds {
        unchanged_ok &= RepoDocument::mutate_sections_atomic(&created.container_path, |_| {
            Ok(MutationOutcome::Unchanged(42usize))
        })? == 42;
    }
    let taxc_ok = unchanged_ok && before == std::fs::read(&created.container_path)?;
    let taxc_elapsed = t_taxc.elapsed();

    let cli_ctx = CliContext {
        git_dir: created.repo_dir.clone(),
        json_mode: false,
        args: Vec::new(),
    };
    let scoped = ["lib.rs", "ignored.log"];
    let t_cli = Instant::now();
    let mut cli_ok = true;
    for _ in 0..rounds {
        let view = RepoView::open(&cli_ctx)?;
        let entries = collect_status_with_untracked(&view, false)?;
        let ig = IgnoreMatcher::load_for_paths(&created.repo_dir, root, scoped.iter().copied())?;
        let at = AttributeSet::load_for_paths(&created.repo_dir, root, scoped.iter().copied())?;
        cli_ok &= entries.is_empty()
            && ig.is_ignored(scoped[1], false)
            && at.lookup(scoped[0], "text").as_deref() == Some("set");
    }
    let cli_elapsed = t_cli.elapsed();

    let mut session = DaemonHotSession::open(&created.repo_dir);
    let ipc_msgs: [IpcMessage; 4] = serde_json::from_str(
        r#"[{"type":"Ping","payload":{"timestamp_ms":1}},{"type":"Stage","payload":{"entries":[{"path":"src/lib.rs","mode":"100644","content":"pub fn ready() -> bool { true }\n"}]}},{"type":"Status","payload":{"scope_prefix":"src"}},{"type":"Commit","payload":{"target_ref":"refs/heads/main","message":"feat(core): native e2e daemon commit\n\nVerify native IPC commit round-trip.","author_name":"bench","author_email":"bench@taxis.local"}}]"#,
    )?;
    let t_ipc = Instant::now();
    let mut ipc_ok = true;
    for _ in 0..rounds {
        let enc = IpcCodec::encode(&ipc_msgs[1])?;
        let dec = IpcCodec::decode(&enc)?;
        let (r1, r2, r3) = (
            session.execute(&ipc_msgs[0]),
            session.execute(&ipc_msgs[1]),
            session.execute(&ipc_msgs[2]),
        );
        ipc_ok &= dec.is_some() && r1.ok && r2.ok && r3.ok && r3.entry_count == 1;
    }
    let r_commit = session.execute(&ipc_msgs[3]);
    let ipc_elapsed = t_ipc.elapsed();
    ipc_ok &= r_commit.ok && r_commit.commit_oid.is_some();

    let metric = |s: &str, d: std::time::Duration, verified| NativeScenarioMetric {
        scenario: s.into(),
        iterations: rounds,
        total_us: d.as_micros() as u64,
        avg_ns: (d.as_nanos() as u64)
            .checked_div(rounds as u64)
            .unwrap_or(0),
        verified,
    };
    let scenarios = vec![
        metric("taxc_wkfl_roundtrip_zero_write", taxc_elapsed, taxc_ok),
        metric("cli_hotpath_repoview_status_targeted", cli_elapsed, cli_ok),
        metric("daemon_ipc_codec_stage_status_commit", ipc_elapsed, ipc_ok),
    ];
    Ok(NativeE2eScenarioReport {
        profile: BenchmarkProfile::current().as_str().into(),
        scenarios,
    })
}

/// Saves current E2E benchmark metrics JSON into the designated target file.
pub fn save_e2e_baseline(save_file: &Path, report: &E2eBenchmarkReport) {
    let resolved_save = if save_file.is_absolute() || save_file.exists() {
        save_file.to_path_buf()
    } else if let Ok(cwd) = env::current_dir() {
        let fg_path = cwd.join("fractal-git").join(save_file);
        if fg_path.exists() || fg_path.parent().is_some_and(|p| p.is_dir()) {
            fg_path
        } else {
            save_file.to_path_buf()
        }
    } else {
        save_file.to_path_buf()
    };

    if let Some(parent) = resolved_save.parent() {
        if let Err(create_err) = std::fs::create_dir_all(parent) {
            fail_io(
                format!("create baseline directory '{}'", parent.display()),
                create_err,
            );
        }
    }
    let mut json = match serde_json::to_string_pretty(report) {
        Ok(serialized) => serialized,
        Err(json_err) => fail_io("serialize e2e benchmark baseline", json_err),
    };
    if !json.ends_with('\n') {
        json.push('\n');
    }
    if let Err(write_err) = std::fs::write(&resolved_save, json) {
        fail_io(
            format!("save e2e baseline to '{}'", resolved_save.display()),
            write_err,
        );
    }
    println!(
        "Saved '{}' profile E2E benchmark baseline to {}",
        report.profile.as_str(),
        resolved_save.display()
    );
}

/// Resolves E2E baseline file path with fallback to workspace root paths.
pub fn resolve_e2e_baseline_file(verify_arg: &Path) -> Option<PathBuf> {
    let verify_str = verify_arg.to_string_lossy().to_string();
    let trimmed = verify_str
        .trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
        .to_string();

    if trimmed.eq_ignore_ascii_case("auto") {
        let current = BenchmarkProfile::current();
        let candidate = PathBuf::from(BASELINE_DIR)
            .join(format!("taxis-e2e.{}.baseline.json", current.as_str()));
        if candidate.exists() {
            return Some(candidate);
        }
        if let Ok(cwd) = env::current_dir() {
            let direct = cwd
                .join(BASELINE_DIR)
                .join(format!("taxis-e2e.{}.baseline.json", current.as_str()));
            if direct.exists() {
                return Some(direct);
            }
            let fg_dir = cwd
                .join("fractal-git")
                .join(BASELINE_DIR)
                .join(format!("taxis-e2e.{}.baseline.json", current.as_str()));
            if fg_dir.exists() {
                return Some(fg_dir);
            }
        }
    }

    resolve_baseline_file(verify_arg)
}

/// Verifies E2E benchmark metrics against baseline within the hardware tolerance allowance.
pub fn verify_e2e_baseline(verify_arg: &Path, report: &E2eBenchmarkReport) {
    let resolved = resolve_e2e_baseline_file(verify_arg);
    let Some(path) = resolved else {
        eprintln!(
            "TB-REGRESSION: E2E baseline file '{}' could not be found",
            verify_arg.display()
        );
        std::process::exit(1);
    };

    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => fail_io(format!("read e2e baseline '{}'", path.display()), e),
    };
    let baseline: E2eBenchmarkReport = match serde_json::from_str(&content) {
        Ok(b) => b,
        Err(e) => fail_io(format!("parse e2e baseline '{}'", path.display()), e),
    };

    let verdict = report.compare_with_baseline(&baseline, report.profile.tolerance_pct());
    if verdict.passed {
        println!(
            "TB-REGRESSION: E2E Performance ratchet passed (within {:.0}% tolerance for '{}' profile).",
            report.profile.tolerance_pct(),
            report.profile.as_str()
        );
        for imp in &verdict.improvements {
            println!("  {} {}", CliTag::OPTIMIZED, imp);
        }
        return;
    }

    if let Some(detail) = &verdict.profile_mismatch {
        eprintln!("TB-REGRESSION: E2E baseline profile mismatch — {detail}");
    }
    if !verdict.regressions.is_empty() {
        eprintln!(
            "TB-REGRESSION: E2E benchmark regressed beyond {:.0}% tolerance!",
            report.profile.tolerance_pct()
        );
        for reg in &verdict.regressions {
            eprintln!("  {} {}", CliTag::FAIL, reg);
        }
    }
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_run_native_e2e_scenarios_verifies_all_three_tracks() {
        let report = run_native_e2e_scenarios(2).expect("native e2e scenarios succeed");
        assert_eq!(report.scenarios.len(), 3);
        for item in &report.scenarios {
            assert!(item.iterations == 2 && item.verified, "failed: {item:?}");
        }
        assert!(report
            .render_table()
            .contains("taxc_wkfl_roundtrip_zero_write"));
    }
}
