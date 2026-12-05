//! Module: taxis_cmd::audit_cmd::kernel_quality_report — Audit Report Assembly & Sealing
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_quality_report.rs
//! Architecture Role: Combines topology, boundary, Cargo test summary, and native Rust/TS AST
//!   evaluation into atomic `reports/audit-latest.json` output.

use std::path::Path;

use fg_core::fs_atomic::write_file_atomic;
use fractal_git::constants::cli::CliTag;
use serde_json::{json, Value};

use crate::taxis_cmd::common::{print_json, reject, CliContext, EXIT_REJECTED};

use super::super::kernel_boundary::BoundaryAuditReport;
use super::super::kernel_bridge_audit::BridgeAuditReport;
use super::super::kernel_contract_sync::ContractSyncReport;
use super::super::kernel_git_parity::GitParityReport;
use super::super::kernel_topology::TopologyAuditReport;
use super::kernel_ast_quality::evaluate_native_ast_quality;
use super::kernel_cargo_summary::{
    compute_jeffreys_metrics, load_precomputed_cargo_summary, run_native_cargo_check_or_test,
};

pub(super) struct QualityReportInputs<'a> {
    pub(super) project_root: &'a Path,
    pub(super) topology: &'a TopologyAuditReport,
    pub(super) boundary: &'a BoundaryAuditReport,
    pub(super) git_parity: Option<&'a GitParityReport>,
    pub(super) contract_sync: Option<&'a ContractSyncReport>,
    pub(super) gate_bridge: Option<&'a BridgeAuditReport>,
    pub(super) cargo_summary_path: Option<&'a str>,
    pub(super) fast_mode: bool,
    pub(super) perf_preverified: bool,
    pub(super) archetype: &'a str,
    pub(super) scale_mode: &'a str,
}

pub(super) fn execute_quality_report_mode(ctx: &CliContext, req: &QualityReportInputs<'_>) {
    let mut violations = Vec::new();
    let warnings: Vec<String> = Vec::new();
    violations.extend(req.topology.violations.iter().cloned());
    violations.extend(req.boundary.violations.iter().cloned());
    if let Some(parity) = req.git_parity {
        violations.extend(parity.violations.iter().cloned());
    }
    if let Some(contract) = req.contract_sync {
        violations.extend(contract.violations.iter().cloned());
    }
    if let Some(bridge) = req.gate_bridge {
        violations.extend(bridge.violations.iter().cloned());
    }

    let cargo_summary = load_precomputed_cargo_summary(req.cargo_summary_path)
        .unwrap_or_else(|| run_native_cargo_check_or_test(req.project_root, req.fast_mode));
    if !cargo_summary.is_clean {
        violations.push(format!(
            "Cargo workspace verification failed (passed={}, failed={})",
            cargo_summary.passed_tests, cargo_summary.failed_tests
        ));
    }

    let ast = evaluate_native_ast_quality(ctx, req.project_root, req.archetype, req.scale_mode);
    if !ast.available {
        violations.push(
            ast.failure_reason
                .clone()
                .unwrap_or_else(|| "Native AST scanner unavailable (Fail-Closed)".to_owned()),
        );
    } else {
        if ast.anti_gaming_passed == Some(false) {
            violations.push("Native AST anti-gaming conjunction rejected candidate".to_owned());
        }
        if ast.error_count > 0 || ast.blocked {
            violations.push(format!(
                "Native AST audit reported {} blocking error finding(s) (blocked={})",
                ast.error_count, ast.blocked
            ));
        }
    }

    let static_total = 2usize
        + usize::from(req.git_parity.is_some())
        + usize::from(req.contract_sync.is_some())
        + usize::from(req.gate_bridge.is_some());
    let static_pass = usize::from(req.topology.passed)
        + usize::from(req.boundary.passed)
        + req.git_parity.map_or(0, |p| usize::from(p.passed))
        + req.contract_sync.map_or(0, |c| usize::from(c.passed))
        + req.gate_bridge.map_or(0, |b| usize::from(b.passed));
    let ast_pass = usize::from(
        ast.available
            && ast.anti_gaming_passed != Some(false)
            && ast.error_count == 0
            && !ast.blocked,
    );
    let total_checks = static_total + cargo_summary.total_tests + 1;
    let pass_checks = static_pass + cargo_summary.passed_tests + ast_pass;
    let overall_pass = violations.is_empty() && cargo_summary.is_clean;

    let (posterior_mean, credible_score, fallback_ci) =
        compute_jeffreys_metrics(pass_checks, total_checks.max(1));
    let final_composite = ast.composite_score.unwrap_or(15.0);
    let final_ci = ast.credible_lower_bound.unwrap_or(fallback_ci);
    let gate_score = if overall_pass {
        (final_composite * 100.0).round() / 100.0
    } else {
        let ratio = pass_checks as f64 / total_checks.max(1) as f64;
        ((final_composite * ratio * 0.5) * 100.0).round() / 100.0
    };

    let reports_dir = req.project_root.join("reports");
    let report_path = reports_dir.join("audit-latest.json");
    let generated_at = chrono::Utc::now().to_rfc3339();
    let payload = json!({
        "schema": "fractal-git-audit-report/v1",
        "project": "fractal-git",
        "generatedAt": generated_at,
        "engine": "taxis-native-kernel",
        "status": if overall_pass { "PASS" } else { "BLOCK" },
        "summary": {
            "checks": total_checks,
            "astScanAvailable": ast.available,
            "byStatus": {
                "PASS": pass_checks,
                "BLOCK": total_checks.saturating_sub(pass_checks),
            },
            "bySeverity": {
                "warning": warnings.len(),
                "error": violations.len(),
            },
            "astIssues": if ast.available { ast.ast_issues.clone() } else { Value::Null },
            "sqaleMinutes": ast.sqale_minutes,
            "gateScore": gate_score,
            "compositeScore": final_composite,
            "caiIndex": ast.cai_index,
            "bayesianConfidence": {
                "prior": "Jeffreys Beta(0.5, 0.5)",
                "posteriorMean": posterior_mean,
                "credibleScore": credible_score,
                "lowerBound": final_ci,
            },
        },
        "tenDimensions": ast.ten_dimensions,
        "uncertainty": ast.uncertainty,
        "adrq": ast.adrq,
        "tailRisk": ast.tail_risk,
        "driftReport": ast.drift_report,
        "elasticDebtBudget": ast.elastic_debt,
        "qualityEnvelope": {
            "composite_score": final_composite,
            "cai_score": ast.cai_index,
            "cyclomatic_complexity_delta": Value::Null,
            "eloc_delta": Value::Null,
            "credible_interval_lower": final_ci,
            "anti_gaming_passed": ast.anti_gaming_passed,
            "summary_report": format!(
                "Native Kernel Quality Gate: {pass_checks}/{total_checks} checks green, Composite={final_composite:.2}, CAI={}, source={}",
                ast.cai_index.map_or_else(|| "N/A".to_owned(), |v| format!("{v:.2}%")),
                cargo_summary.source,
            ),
        },
        "taxisVerification": {
            "tkcvInvariantsClean": static_pass == static_total,
            "ikceSuitePassed": cargo_summary.is_clean,
            "perfPreverified": req.perf_preverified,
            "gitParityPassed": req.git_parity.map(|p| p.passed),
            "contractSyncPassed": req.contract_sync.map(|c| c.passed),
            "gateBridgePassed": req.gate_bridge.map(|b| b.passed),
            "bayesianCreditScore": credible_score,
            "bayesianCiLower": final_ci,
            "auditRecordByteCeiling": 350,
        },
        "topology": {
            "passed": req.topology.passed,
            "crates_checked": req.topology.crates_checked,
        },
        "boundary": {
            "passed": req.boundary.passed,
            "files_scanned": req.boundary.files_scanned,
        },
        "violations": violations,
        "warnings": warnings,
    });

    if let Err(dir_err) = std::fs::create_dir_all(&reports_dir) {
        reject(
            CliTag::ERROR,
            format!(
                "create reports directory '{}': {dir_err}",
                reports_dir.display()
            ),
        );
    }
    let formatted = format!(
        "{}\n",
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
    );
    if let Err(write_err) = write_file_atomic(&report_path, formatted.as_bytes(), false) {
        reject(
            CliTag::ERROR,
            format!("write '{}': {write_err}", report_path.display()),
        );
    }

    if ctx.json_mode {
        print_json(&payload);
    } else {
        println!(
            "[fractal-git native audit] Status={}, Checks={pass_checks}/{total_checks}, Composite={final_composite:.2}, Report={}",
            if overall_pass { "PASS" } else { "BLOCK" },
            report_path.display()
        );
        for v in &violations {
            eprintln!("  [BLOCK] {v}");
        }
    }

    if !overall_pass {
        std::process::exit(EXIT_REJECTED);
    }
}
