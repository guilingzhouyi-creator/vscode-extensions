//! Module: taxis_cmd::verify_prod — Stripped Production Binary Verifier
//! File Path: src/bin/taxis_cmd/verify_prod.rs
//! Architecture Role: Implements `taxis-dev verify-prod`, verifying that stripped release
//!   production artifacts (`taxis-ast`, `taxis-slim`, `taxis`) carry zero debug/PDB artifacts,
//!   zero dev/test/self-audit code leaks, stay within byte ceilings, and preserve strict logging.
//! Dependencies & Triggers: Compiled exclusively under `--features dev-ops` inside `taxis-dev`.
//! Responsibilities: Audit PE32+/ELF64 headers, symbol leaks, size baselines, and live probes.
//! Exit Semantics & Design Rationale: Fails closed on any stripped-release regression or leak.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::pe_audit::verify_stripped_binary_bytes;
use fractal_git::constants::cli::CliTag;
use serde::Serialize;

use super::common::{find_arg_value, print_json, reject, CliContext, EXIT_REJECTED};
use super::verify_prod_probes::{
    contains_bytes, find_pdb_or_debug_files, verify_runtime_cli_isolation,
    verify_sandbox_diagnostics_probe,
};

const FORBIDDEN_DEV_MARKERS: &[&str] = &[
    "TaxisBenchmarkSuite",
    "generate_monorepo_trees",
    "audit_git_object_parity",
    "handle_verify_prod",
    "handle_bench_gate",
    "kernel_self_audit",
    "build_pack_delta_fixture",
    "verify_probe",
    "supervisor@internal",
];

#[derive(Serialize)]
struct VerifiedArtifactReport {
    name: String,
    path: String,
    bytes: u64,
    max_bytes: Option<u64>,
    header_clean: bool,
    zero_dev_leaks: bool,
    runtime_isolated: bool,
    diagnostics_verified: bool,
}

#[derive(Serialize)]
struct VerifyProdReport {
    engine: &'static str,
    operation: &'static str,
    ok: bool,
    dist_dir: String,
    pdb_files_found: Vec<String>,
    artifacts: Vec<VerifiedArtifactReport>,
    violations: Vec<String>,
}

fn expected_production_binary_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["taxis-ast.exe", "taxis-slim.exe", "taxis.exe"]
    } else {
        &["taxis-ast", "taxis-slim", "taxis"]
    }
}

fn load_binary_max_bytes(path: &Path) -> Result<BTreeMap<String, u64>, String> {
    let raw = fs::read_to_string(path)
        .map_err(|err| format!("failed to read baseline {}: {err}", path.display()))?;
    let json: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|err| format!("invalid baseline JSON {}: {err}", path.display()))?;
    let mut map = BTreeMap::new();
    let Some(bins) = json.get("binaries").and_then(serde_json::Value::as_object) else {
        return Err(format!(
            "baseline {} missing 'binaries' map",
            path.display()
        ));
    };
    for (name, spec) in bins {
        if let Some(max_b) = spec.get("maxBytes").and_then(serde_json::Value::as_u64) {
            map.insert(name.clone(), max_b);
        }
    }
    Ok(map)
}

struct VerifyArtifactSpec<'a> {
    dist_dir: &'a Path,
    name: &'a str,
    max_bytes_map: &'a BTreeMap<String, u64>,
    skip_sandbox: bool,
}

fn verify_single_artifact(
    spec: &VerifyArtifactSpec<'_>,
    violations: &mut Vec<String>,
) -> Option<VerifiedArtifactReport> {
    let bin_path = spec.dist_dir.join(spec.name);
    if !bin_path.is_file() {
        return None;
    }
    let Ok(bytes) = fs::read(&bin_path) else {
        violations.push(format!("VERIFY-02: failed reading {}", bin_path.display()));
        return None;
    };
    let actual_bytes = bytes.len() as u64;
    let header_clean = match verify_stripped_binary_bytes(&bytes, spec.name) {
        Ok(_) => true,
        Err(err) => {
            violations.push(format!("VERIFY-02: {err}"));
            false
        }
    };
    let leaked: Vec<&str> = FORBIDDEN_DEV_MARKERS
        .iter()
        .copied()
        .filter(|marker| contains_bytes(&bytes, marker.as_bytes()))
        .collect();
    let zero_dev_leaks = leaked.is_empty();
    if !zero_dev_leaks {
        violations.push(format!(
            "VERIFY-03: {} leaked dev/test markers: {}",
            spec.name,
            leaked.join(", ")
        ));
    }

    let stem = spec.name.trim_end_matches(".exe");
    let max_bytes = spec
        .max_bytes_map
        .get(spec.name)
        .or_else(|| spec.max_bytes_map.get(stem))
        .copied();
    if let Some(ceiling) = max_bytes {
        if actual_bytes > ceiling {
            violations.push(format!(
                "VERIFY-04: {} size {} bytes exceeds maxBytes {} bytes",
                spec.name, actual_bytes, ceiling
            ));
        }
    }

    let runtime_isolated = verify_runtime_cli_isolation(&bin_path, spec.name, violations);
    let diagnostics_verified = if spec.skip_sandbox {
        true
    } else {
        verify_sandbox_diagnostics_probe(&bin_path, spec.name, violations)
    };

    Some(VerifiedArtifactReport {
        name: spec.name.to_string(),
        path: bin_path.to_string_lossy().into_owned(),
        bytes: actual_bytes,
        max_bytes,
        header_clean,
        zero_dev_leaks,
        runtime_isolated,
        diagnostics_verified,
    })
}

/// Dispatches `taxis-dev verify-prod [--dist-dir <dir>] [--baseline <file>] [--skip-sandbox] [--allow-missing-baseline]`.
pub(crate) fn handle_verify_prod(ctx: &CliContext) {
    let project_root = find_arg_value(&ctx.args, &["--project-root"])
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dist_dir = find_arg_value(&ctx.args, &["--dist-dir"])
        .map(PathBuf::from)
        .unwrap_or_else(|| project_root.join("target/dist"));
    let baseline_path = find_arg_value(&ctx.args, &["--baseline"])
        .map(PathBuf::from)
        .unwrap_or_else(|| project_root.join("baselines/production-sla-baseline.json"));
    let skip_sandbox = ctx.args.iter().any(|arg| arg == "--skip-sandbox");
    let allow_missing_baseline = ctx.args.iter().any(|arg| arg == "--allow-missing-baseline");

    let mut violations = Vec::new();
    if !dist_dir.is_dir() {
        reject(
            CliTag::ERROR,
            format!("dist directory does not exist: {}", dist_dir.display()),
        );
    }

    let max_bytes_map = if baseline_path.is_file() {
        match load_binary_max_bytes(&baseline_path) {
            Ok(map) => map,
            Err(err) => reject(CliTag::ERROR, err),
        }
    } else if allow_missing_baseline {
        BTreeMap::new()
    } else {
        violations.push(format!(
            "VERIFY-04: baseline missing at {} (pass --allow-missing-baseline only for bootstrap)",
            baseline_path.display()
        ));
        BTreeMap::new()
    };

    let mut pdb_files_found = Vec::new();
    find_pdb_or_debug_files(&dist_dir, &mut pdb_files_found);
    if !pdb_files_found.is_empty() {
        violations.push(format!(
            "VERIFY-01: debug symbol files found under dist: {}",
            pdb_files_found.join(", ")
        ));
    }

    let mut artifacts = Vec::new();
    for name in expected_production_binary_names() {
        let spec = VerifyArtifactSpec {
            dist_dir: &dist_dir,
            name,
            max_bytes_map: &max_bytes_map,
            skip_sandbox,
        };
        if let Some(report) = verify_single_artifact(&spec, &mut violations) {
            artifacts.push(report);
        }
    }

    if artifacts.is_empty() {
        violations.push(format!(
            "VERIFY-00: no production binaries found in {}",
            dist_dir.display()
        ));
    }

    let ok = violations.is_empty();
    let report = VerifyProdReport {
        engine: "taxis-dev",
        operation: "verify-prod",
        ok,
        dist_dir: dist_dir.to_string_lossy().into_owned(),
        pdb_files_found,
        artifacts,
        violations,
    };

    if ctx.json_mode {
        print_json(&report);
    } else {
        println!(
            "verify-prod: {} ({} artifact(s), {} violation(s))",
            if report.ok { "PASS" } else { "BLOCK" },
            report.artifacts.len(),
            report.violations.len()
        );
        for item in &report.artifacts {
            println!(
                "  - {} ({} bytes, clean={}, zero_leaks={}, isolated={}, diag={})",
                item.name,
                item.bytes,
                item.header_clean,
                item.zero_dev_leaks,
                item.runtime_isolated,
                item.diagnostics_verified
            );
        }
        for issue in &report.violations {
            eprintln!("  ! {issue}");
        }
    }

    if !ok {
        std::process::exit(EXIT_REJECTED);
    }
}
