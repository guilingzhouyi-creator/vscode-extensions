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

use self::kernel_quality_report::{execute_quality_report_mode, QualityReportInputs};
use super::kernel_boundary::{audit_zero_alloc_boundary, BoundaryAuditReport};
use super::kernel_bridge_audit::{audit_gate_bridge, BridgeAuditReport};
use super::kernel_contract_sync::{audit_contract_sync, ContractSyncReport};
use super::kernel_git_parity::{audit_git_object_parity, GitParityReport};
use super::kernel_topology::{audit_crate_topology, TopologyAuditReport};

/// Dispatches `taxis audit kernel [--topology] [--boundary] [--git-parity] [--require-git] [--contract-check] [--bridge] [--quality-report] [--fast]`.
pub(super) fn handle_audit_kernel(ctx: &CliContext) {
    let run_topology = ctx.args.iter().any(|arg| arg == "--topology");
    let run_boundary = ctx.args.iter().any(|arg| arg == "--boundary");
    let run_git_parity = ctx.args.iter().any(|arg| arg == "--git-parity");
    let require_git = ctx.args.iter().any(|arg| arg == "--require-git");
    let run_contract = ctx.args.iter().any(|arg| arg == "--contract-check");
    let run_bridge = ctx.args.iter().any(|arg| arg == "--bridge");
    let run_quality = ctx.args.iter().any(|arg| arg == "--quality-report");
    let fast_mode = ctx.args.iter().any(|arg| arg == "--fast");
    let perf_preverified = ctx.args.iter().any(|arg| arg == "--perf-preverified");
    let cargo_summary_path = find_arg_value(&ctx.args, &["--cargo-test-summary"]);
    let archetype = find_arg_value(&ctx.args, &["--archetype"]).unwrap_or("default");
    let scale_mode = find_arg_value(&ctx.args, &["--scale-mode"]).unwrap_or("file-weighted");

    let any_explicit = run_topology
        || run_boundary
        || run_git_parity
        || require_git
        || run_contract
        || run_bridge
        || run_quality;
    let (want_topology, want_boundary, want_git_parity, want_contract, want_bridge, want_quality) =
        if !any_explicit {
            (true, true, false, false, false, false)
        } else {
            (
                run_topology || run_quality,
                run_boundary || run_quality,
                run_git_parity || require_git,
                run_contract,
                run_bridge,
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
    let git_parity = if want_git_parity {
        audit_git_object_parity(require_git)
    } else {
        GitParityReport {
            passed: true,
            vectors_checked: 0,
            git_differential_executed: false,
            git_version: None,
            violations: Vec::new(),
        }
    };
    let contract_sync = if want_contract {
        audit_contract_sync(&project_root)
    } else {
        ContractSyncReport {
            passed: true,
            schemas_checked: 0,
            types_verified: 0,
            violations: Vec::new(),
        }
    };
    let gate_bridge = if want_bridge {
        audit_gate_bridge()
    } else {
        BridgeAuditReport {
            passed: true,
            duration_ms: 0.0,
            checks_run: 0,
            violations: Vec::new(),
        }
    };

    if want_quality {
        execute_quality_report_mode(
            ctx,
            &QualityReportInputs {
                project_root: &project_root,
                topology: &topology,
                boundary: &boundary,
                git_parity: want_git_parity.then_some(&git_parity),
                contract_sync: want_contract.then_some(&contract_sync),
                gate_bridge: want_bridge.then_some(&gate_bridge),
                cargo_summary_path,
                fast_mode,
                perf_preverified,
                archetype,
                scale_mode,
            },
        );
        return;
    }

    let overall_pass = topology.passed
        && boundary.passed
        && git_parity.passed
        && contract_sync.passed
        && gate_bridge.passed;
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
            "git_parity": {
                "executed": want_git_parity,
                "passed": git_parity.passed,
                "vectors_checked": git_parity.vectors_checked,
                "git_differential_executed": git_parity.git_differential_executed,
                "git_version": git_parity.git_version,
                "violations": git_parity.violations,
            },
            "contract_sync": {
                "executed": want_contract,
                "passed": contract_sync.passed,
                "schemas_checked": contract_sync.schemas_checked,
                "types_verified": contract_sync.types_verified,
                "violations": contract_sync.violations,
            },
            "gate_bridge": {
                "executed": want_bridge,
                "passed": gate_bridge.passed,
                "duration_ms": gate_bridge.duration_ms,
                "checks_run": gate_bridge.checks_run,
                "violations": gate_bridge.violations,
            },
        }));
    } else {
        if want_topology {
            print_topology_summary(&topology);
        }
        if want_boundary {
            print_boundary_summary(&boundary);
        }
        if want_git_parity {
            print_git_parity_summary(&git_parity);
        }
        if want_contract {
            print_contract_summary(&contract_sync);
        }
        if want_bridge {
            print_bridge_summary(&gate_bridge);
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

fn print_git_parity_summary(report: &GitParityReport) {
    println!(
        "=== [FGT-OBJ-001] Native Git Object Parity Audit (vectors={}, differential={}, git={}) ===",
        report.vectors_checked,
        report.git_differential_executed,
        report.git_version.as_deref().unwrap_or("unavailable")
    );
    if report.passed {
        println!("PASS: Every blob, tree, commit, and tag parity vector matched canonical Git.");
    } else {
        for violation in &report.violations {
            eprintln!("  - {violation}");
        }
    }
}

fn print_contract_summary(report: &ContractSyncReport) {
    println!(
        "=== [FGT-COR-001] Native Schema & Bounds Contract Audit (schemas={}, verified={}) ===",
        report.schemas_checked, report.types_verified
    );
    if report.passed {
        println!(
            "PASS: quality-evidence schema and diff-bounds contract match Rust types & constants."
        );
    } else {
        for violation in &report.violations {
            eprintln!("  - {violation}");
        }
    }
}

fn print_bridge_summary(report: &BridgeAuditReport) {
    println!(
        "=== [FGT-BRG-001] Native Pre-Review Gate Bridge Audit (checks={}, elapsed={:.2}ms) ===",
        report.checks_run, report.duration_ms
    );
    if report.passed {
        println!(
            "PASS: Gate bridge verifier, rule closure, and latency budget passed in pure Rust."
        );
    } else {
        for violation in &report.violations {
            eprintln!("  - {violation}");
        }
    }
}
