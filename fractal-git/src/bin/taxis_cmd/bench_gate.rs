//! Module: taxis_cmd::bench_gate — 3-Layer Production SLA Gate
//! File Path: src/bin/taxis_cmd/bench_gate.rs
//! Architecture Role: Implements `taxis-dev bench-gate` checking (1) stripped binary byte budgets,
//!   (2) in-process kernel microbenchmarks, and (3) isolated sandbox CLI cold-start & E2E timing.
//! Dependencies & Triggers: Compiled exclusively under `--features dev-ops` inside `taxis-dev`.
//! Responsibilities: Enforce Maint-style anti-flake p50+floor+ceiling ratchets across layers.
//! Exit Semantics & Design Rationale: Fails closed on regressions or unbaselined metrics unless
//!   `--record` is explicitly requested (which updates `baseline*` without widening `max*`).

use std::fs;
use std::path::PathBuf;

use fractal_git::bench::TaxisBenchmarkSuite;
use fractal_git::constants::cli::CliTag;
use fractal_git::BenchmarkLevel;
use serde::Serialize;

use super::bench_gate_sandbox::{
    expected_binary_names, measure_sandbox_cli_suite, resolve_cli_probe_binary,
};
use super::bench_gate_stats::{
    apply_float_budget_entry, evaluate_binary_budget, load_baseline_doc, save_baseline_doc,
    summarize_samples, BinaryBudget, CliBudget, FloatMeasurement, MicroBudget, SlaBaselineDoc,
};
use super::common::{find_arg_value, print_json, reject, CliContext, EXIT_REJECTED};

#[derive(Serialize)]
struct BinaryMeasurement {
    name: String,
    bytes: u64,
    passed: bool,
}

#[derive(Serialize)]
struct BenchGateReport {
    engine: &'static str,
    operation: &'static str,
    ok: bool,
    recorded: bool,
    profile: &'static str,
    binaries: Vec<BinaryMeasurement>,
    microbenchmarks: Vec<FloatMeasurement>,
    sandbox_cli: Vec<FloatMeasurement>,
    violations: Vec<String>,
}

fn audit_binary_budget_item(
    dist_dir: &std::path::Path,
    name: &str,
    record_mode: bool,
    doc: &mut SlaBaselineDoc,
    violations: &mut Vec<String>,
) -> Option<BinaryMeasurement> {
    let path = dist_dir.join(name);
    let actual = fs::metadata(&path).ok()?.len();
    let stem = name.trim_end_matches(".exe");
    let mut passed = true;
    if record_mode {
        let entry = doc
            .binaries
            .entry(stem.to_string())
            .or_insert(BinaryBudget {
                baseline_bytes: actual,
                max_bytes: actual.saturating_add((actual / 10).max(524_288)),
            });
        entry.baseline_bytes = actual;
        if entry.max_bytes == 0 {
            entry.max_bytes = actual.saturating_add((actual / 10).max(524_288));
        }
    } else if let Some(&budget) = doc.binaries.get(stem).or_else(|| doc.binaries.get(name)) {
        if let Some(msg) = evaluate_binary_budget(name, actual, budget, &doc.tolerance) {
            violations.push(msg);
            passed = false;
        }
    } else {
        violations.push(format!("{name}: unbaselined binary artifact"));
        passed = false;
    }
    Some(BinaryMeasurement {
        name: name.to_string(),
        bytes: actual,
        passed,
    })
}

/// Dispatches `taxis-dev bench-gate [--project-root <dir>] [--dist-dir <dir>] [--baseline <file>]`.
pub(crate) fn handle_bench_gate(ctx: &CliContext) {
    let project_root = find_arg_value(&ctx.args, &["--project-root"])
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dist_dir = find_arg_value(&ctx.args, &["--dist-dir"])
        .map(PathBuf::from)
        .unwrap_or_else(|| project_root.join("target/dist"));
    let baseline_path = find_arg_value(&ctx.args, &["--baseline"])
        .map(PathBuf::from)
        .unwrap_or_else(|| project_root.join("baselines/production-sla-baseline.json"));
    let iterations = find_arg_value(&ctx.args, &["--iterations"])
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(5);
    let warmup = find_arg_value(&ctx.args, &["--warmup"])
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    let sandbox_only = ctx.args.iter().any(|a| a == "--sandbox-only");
    let skip_micro = sandbox_only || ctx.args.iter().any(|a| a == "--skip-micro");
    let skip_binaries = sandbox_only || ctx.args.iter().any(|a| a == "--skip-binaries");
    let record_mode = ctx.args.iter().any(|a| a == "--record");
    let strict_mode = ctx.args.iter().any(|a| a == "--strict");

    if strict_mode && cfg!(debug_assertions) {
        reject(
            CliTag::ERROR,
            "bench-gate --strict requires release profile (not debug build)",
        );
    }

    let mut doc = if baseline_path.is_file() {
        load_baseline_doc(&baseline_path).unwrap_or_else(|err| reject(CliTag::ERROR, err))
    } else if record_mode {
        SlaBaselineDoc::default()
    } else {
        reject(
            CliTag::ERROR,
            format!("SLA baseline missing: {}", baseline_path.display()),
        )
    };

    let mut violations = Vec::new();
    let mut binary_results = Vec::new();
    if !skip_binaries {
        for name in expected_binary_names() {
            if let Some(meas) =
                audit_binary_budget_item(&dist_dir, name, record_mode, &mut doc, &mut violations)
            {
                binary_results.push(meas);
            }
        }
        if binary_results.is_empty() {
            violations.push(format!(
                "no dist binaries found under {}",
                dist_dir.display()
            ));
        }
    }

    let mut micro_results = Vec::new();
    if !skip_micro {
        let mut by_metric: std::collections::BTreeMap<String, Vec<f64>> =
            std::collections::BTreeMap::new();
        for round in 0..iterations.clamp(1, 3) {
            let suite = TaxisBenchmarkSuite::run_suite(BenchmarkLevel::All, 1);
            for metric in suite.metrics {
                by_metric
                    .entry(metric.name)
                    .or_default()
                    .push(metric.avg_latency_ns as f64 / 1000.0);
            }
            let _ = round;
        }
        for (name, samples) in by_metric {
            let summary = summarize_samples(&samples);
            let mut pair = doc
                .microbenchmarks
                .get(&name)
                .map(|b| (b.baseline_us, b.max_us));
            let meas = apply_float_budget_entry(
                name.clone(),
                "us",
                summary,
                record_mode,
                &mut pair,
                2.0,
                250.0,
                doc.tolerance.micro_regression_pct,
                doc.tolerance.micro_min_delta_us,
                &mut violations,
            );
            if let Some((baseline_us, max_us)) = pair {
                doc.microbenchmarks.insert(
                    name,
                    MicroBudget {
                        baseline_us,
                        max_us,
                    },
                );
            }
            micro_results.push(meas);
        }
    }

    let mut cli_results = Vec::new();
    if let Some(cli_bin) = resolve_cli_probe_binary(&dist_dir) {
        let sandbox_cases =
            measure_sandbox_cli_suite(&cli_bin, warmup, iterations, &mut violations);
        for (name, summary) in sandbox_cases {
            let mut pair = doc
                .sandbox_cli
                .get(&name)
                .map(|b| (b.baseline_ms, b.max_ms));
            let meas = apply_float_budget_entry(
                name.clone(),
                "ms",
                summary,
                record_mode,
                &mut pair,
                2.5,
                80.0,
                doc.tolerance.cli_regression_pct,
                doc.tolerance.cli_min_delta_ms,
                &mut violations,
            );
            if let Some((baseline_ms, max_ms)) = pair {
                doc.sandbox_cli.insert(
                    name,
                    CliBudget {
                        baseline_ms,
                        max_ms,
                    },
                );
            }
            cli_results.push(meas);
        }
    } else {
        violations.push(format!(
            "no production binary found in {} for sandbox CLI benchmark",
            dist_dir.display()
        ));
    }

    if record_mode {
        doc.updated_at_utc = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        if let Err(err) = save_baseline_doc(&baseline_path, &doc) {
            reject(CliTag::ERROR, err);
        }
    }

    let ok = violations.is_empty();
    let report = BenchGateReport {
        engine: "taxis-dev",
        operation: "bench-gate",
        ok,
        recorded: record_mode,
        profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        binaries: binary_results,
        microbenchmarks: micro_results,
        sandbox_cli: cli_results,
        violations,
    };

    if ctx.json_mode {
        print_json(&report);
    } else {
        println!(
            "bench-gate ({}): {} — binaries={}, micro={}, sandbox_cli={}, violations={}",
            report.profile,
            if report.ok { "PASS" } else { "BLOCK" },
            report.binaries.len(),
            report.microbenchmarks.len(),
            report.sandbox_cli.len(),
            report.violations.len()
        );
        for issue in &report.violations {
            eprintln!("  ! {issue}");
        }
    }

    if !ok {
        std::process::exit(EXIT_REJECTED);
    }
}
