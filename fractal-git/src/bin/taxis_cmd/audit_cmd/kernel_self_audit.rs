//! Module: taxis_cmd::audit_cmd::kernel_self_audit — Native Kernel Self-Audit Orchestrator
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_self_audit.rs
//! Architecture Role: Pure-Rust native dispatcher for `taxis audit kernel` (`--topology`,
//!   `--boundary`, `--quality-report`, `--cargo-test-summary`, `--fast`), replacing all Node.js
//!   kernel audit scripts with zero Node runtime dependency.
//!
//! Domain Governance Rules: FGT-DEP-001, FGT-PRF-001, FGT-GAT-001, FGT-COR-001.

#[path = "kernel_ast_quality.rs"]
mod kernel_ast_quality;
#[path = "kernel_cargo_summary.rs"]
mod kernel_cargo_summary;
#[path = "kernel_quality_report.rs"]
mod kernel_quality_report;

use std::path::PathBuf;

use fractal_git::constants::cli::CliTag;
use serde_json::json;

use crate::taxis_cmd::common::{find_arg_value, print_json, reject, CliContext, EXIT_REJECTED};

use self::kernel_quality_report::execute_quality_report_mode;
use super::kernel_boundary::{audit_zero_alloc_boundary, BoundaryAuditReport};
use super::kernel_topology::{audit_crate_topology, TopologyAuditReport};

/// Dispatches `taxis audit kernel [--topology] [--boundary] [--quality-report] [--fast]`.
pub(super) fn handle_audit_kernel(ctx: &CliContext) {
    let run_topology = ctx.args.iter().any(|arg| arg == "--topology");
    let run_boundary = ctx.args.iter().any(|arg| arg == "--boundary");
    let run_quality = ctx.args.iter().any(|arg| arg == "--quality-report");
    let fast_mode = ctx.args.iter().any(|arg| arg == "--fast");
    let _perf_preverified = ctx.args.iter().any(|arg| arg == "--perf-preverified");
    let cargo_summary_path = find_arg_value(&ctx.args, &["--cargo-test-summary"]);

    let (want_topology, want_boundary, want_quality) =
        if !run_topology && !run_boundary && !run_quality {
            (true, true, false)
        } else {
            (
                run_topology || run_quality,
                run_boundary || run_quality,
                run_quality,
            )
        };

    let project_root = resolve_kernel_project_root(ctx);
    let topology = if want_topology {
        audit_crate_topology(&project_root)
    } else {
        TopologyAuditReport {
            passed: true,
            crates_checked: 0,
            violations: Vec::new(),
        }
    };
    let boundary = if want_boundary {
        audit_zero_alloc_boundary(&project_root)
    } else {
        BoundaryAuditReport {
            passed: true,
            files_scanned: 0,
            violations: Vec::new(),
        }
    };

    if want_quality {
        execute_quality_report_mode(
            ctx,
            &project_root,
            &topology,
            &boundary,
            cargo_summary_path,
            fast_mode,
        );
        return;
    }

    let overall_pass = topology.passed && boundary.passed;
    if ctx.json_mode {
        print_json(&json!({
            "engine": "taxis",
            "operation": "audit_kernel",
            "project_root": project_root.to_string_lossy(),
            "passed": overall_pass,
            "topology": {
                "executed": want_topology,
                "passed": topology.passed,
                "crates_checked": topology.crates_checked,
                "violations": topology.violations,
            },
            "boundary": {
                "executed": want_boundary,
                "passed": boundary.passed,
                "files_scanned": boundary.files_scanned,
                "violations": boundary.violations,
            },
        }));
    } else {
        if want_topology {
            print_topology_summary(&topology);
        }
        if want_boundary {
            print_boundary_summary(&boundary);
        }
    }

    if !overall_pass {
        std::process::exit(EXIT_REJECTED);
    }
}

fn resolve_kernel_project_root(ctx: &CliContext) -> PathBuf {
    if let Some(explicit) = find_arg_value(&ctx.args, &["--project-root"]) {
        let candidate = PathBuf::from(explicit);
        if candidate.join("Cargo.toml").is_file() {
            return candidate;
        }
        reject(
            CliTag::ERROR,
            format!(
                "--project-root '{}' missing Cargo.toml",
                candidate.display()
            ),
        );
    }
    let work_root = crate::taxis_cmd::repo_view::resolve_work_root(&ctx.git_dir);
    for candidate in [
        work_root.clone(),
        work_root.join("fractal-git"),
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("fractal-git"),
    ] {
        if candidate.join("Cargo.toml").is_file()
            && candidate.join("crates/fg-core/Cargo.toml").is_file()
        {
            return candidate;
        }
    }
    work_root
}

fn print_topology_summary(report: &TopologyAuditReport) {
    println!(
        "=== [FGT-DEP-001] Kernel Workspace Topology Audit (crates={}) ===",
        report.crates_checked
    );
    if report.passed {
        println!("PASS: Subsystems unidirectional DAG layering is compliant.");
    } else {
        for violation in &report.violations {
            eprintln!("  - {violation}");
        }
    }
}

fn print_boundary_summary(report: &BoundaryAuditReport) {
    println!(
        "=== [FGT-PRF-001 & FGT-SAF-001] Native Rust Boundary Scanner (files={}) ===",
        report.files_scanned
    );
    if report.passed {
        println!(
            "PASS: All kernel subsystems satisfy zero-alloc, safety, doc, and naming contracts."
        );
    } else {
        for violation in &report.violations {
            eprintln!("  - {violation}");
        }
    }
}
