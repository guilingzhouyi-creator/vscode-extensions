//! Integration Test Harness: Bidirectional SSOT Contract & Baseline Parity (`RCFG-RULE-DRIFT`)
//! File Path: tests/integration_ssot_drift.rs
//! Architecture Role: Replicates Maint's `ssot_drift.rs` contract lock across Rust constants,
//!   workspace rule catalog, diff-bounds JSON contracts, Cargo lints/profiles, and SLA baselines.
//!
//! Domain Governance Rules: FGT-COR-001, FGT-GAT-001, FGT-FAC-001.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::constants::{is_registered_fgt_rule, is_valid_benchmark_metric, ALL_FGT_RULES};
use fg_gate::diff_bounds::micro_envelope::{
    MAX_EXISTING_FILE_ADD_5D_ELOC, MAX_NEW_FILE_5D_ELOC, TARGET_TEST_NEW_FILE_5D_ELOC,
};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn workspace_root(fractal_root: &Path) -> PathBuf {
    fractal_root
        .parent()
        .expect("fractal-git must sit directly inside workspace root")
        .to_path_buf()
}

#[test]
fn ssot_fgt_rules_match_workspace_rule_catalog_1_to_1() {
    let fg_root = manifest_dir();
    let catalog_path = workspace_root(&fg_root).join("scripts/common/rule-catalog.json");
    let raw = fs::read_to_string(&catalog_path).expect("read workspace rule-catalog.json");
    let parsed: serde_json::Value =
        serde_json::from_str(&raw).expect("parse workspace rule-catalog.json");

    let catalog_rules: BTreeSet<String> = parsed["rules"]
        .as_array()
        .expect("rule-catalog.json must have rules array")
        .iter()
        .filter(|entry| {
            entry["project"].as_str() == Some("fractal-git")
                || entry["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("FGT-"))
        })
        .filter_map(|entry| entry["id"].as_str().map(str::to_string))
        .collect();

    let rust_rules: BTreeSet<String> = ALL_FGT_RULES.iter().map(|r| (*r).to_string()).collect();
    assert_eq!(
        rust_rules.len(),
        ALL_FGT_RULES.len(),
        "ALL_FGT_RULES must contain zero duplicate entries"
    );
    assert_eq!(
        rust_rules, catalog_rules,
        "Rust ALL_FGT_RULES drifted from scripts/common/rule-catalog.json"
    );

    for rule_id in &rust_rules {
        assert!(
            is_registered_fgt_rule(rule_id),
            "is_registered_fgt_rule({rule_id}) returned false"
        );
    }

    if let Some(count) = parsed["counts"]["fractalGit"].as_u64() {
        assert_eq!(
            count as usize,
            rust_rules.len(),
            "rule-catalog.json counts.fractalGit drifted from ALL_FGT_RULES"
        );
    }
}

#[test]
fn ssot_diff_bounds_contracts_align_across_crates_and_workspace() {
    let fg_root = manifest_dir();
    let local_path = fg_root.join("contracts/diff-bounds-contract.json");
    let root_path = workspace_root(&fg_root).join("scripts/common/diff-bounds-contract.json");

    let local_json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&local_path).expect("read local diff-bounds-contract.json"),
    )
    .expect("parse local diff-bounds-contract.json");
    let root_json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&root_path).expect("read workspace diff-bounds-contract.json"),
    )
    .expect("parse workspace diff-bounds-contract.json");

    assert_eq!(
        local_json["fileAddBands"], root_json["fileAddBands"],
        "fileAddBands drifted between fractal-git/contracts and workspace scripts/common"
    );
    assert_eq!(
        local_json["testFileAddBands"], root_json["testFileAddBands"],
        "testFileAddBands drifted between fractal-git/contracts and workspace scripts/common"
    );
    assert_eq!(
        local_json["fileAddBands"]["newFile"]["ceiling"].as_f64(),
        Some(MAX_NEW_FILE_5D_ELOC)
    );
    assert_eq!(
        local_json["fileAddBands"]["existingFile"]["ceiling"].as_f64(),
        Some(MAX_EXISTING_FILE_ADD_5D_ELOC)
    );
    assert_eq!(
        local_json["testFileAddBands"]["newFile"]["target"].as_f64(),
        Some(TARGET_TEST_NEW_FILE_5D_ELOC)
    );
}

#[test]
fn ssot_cargo_manifest_enforces_zero_panic_and_dual_binary_isolation() {
    let cargo_toml =
        fs::read_to_string(manifest_dir().join("Cargo.toml")).expect("read fractal-git/Cargo.toml");

    for required in [
        "unwrap_used = \"deny\"",
        "expect_used = \"deny\"",
        "panic = \"deny\"",
        "panic_in_result_fn = \"deny\"",
        "unsafe_op_in_unsafe_fn = \"deny\"",
        "name = \"taxis\"",
        "name = \"taxis-dev\"",
        "required-features = [\"dev-ops\"]",
        "debug = 0",
        "strip = \"symbols\"",
    ] {
        assert!(
            cargo_toml.contains(required),
            "Cargo.toml missing required production invariant: {required}"
        );
    }
}

#[test]
fn ssot_production_sla_baseline_keys_and_bounds_are_consistent() {
    let baseline_path = manifest_dir().join("baselines/production-sla-baseline.json");
    let raw = fs::read_to_string(&baseline_path)
        .expect("baselines/production-sla-baseline.json must exist");
    let doc: serde_json::Value =
        serde_json::from_str(&raw).expect("parse production-sla-baseline.json");

    assert_eq!(doc["schema"].as_str(), Some("taxis-production-sla-v1"));

    let binaries = doc["binaries"]
        .as_object()
        .expect("binaries map must exist");
    for required_bin in ["taxis-ast", "taxis-slim", "taxis"] {
        let entry = binaries
            .get(required_bin)
            .unwrap_or_else(|| panic!("binaries missing '{required_bin}'"));
        assert!(
            entry["maxBytes"].as_u64().unwrap_or(0) > 0,
            "{required_bin} maxBytes must be > 0"
        );
    }

    let micro = doc["microbenchmarks"]
        .as_object()
        .expect("microbenchmarks map must exist");
    assert!(
        !micro.is_empty(),
        "microbenchmarks must record calibrated SLA budgets"
    );
    for (metric, spec) in micro {
        assert!(
            is_valid_benchmark_metric(metric),
            "production-sla-baseline.json unknown microbenchmark key '{metric}'"
        );
        assert!(
            spec["maxUs"].as_f64().unwrap_or(0.0) > 0.0,
            "microbenchmark '{metric}' maxUs must be > 0"
        );
    }

    let cli = doc["sandboxCli"]
        .as_object()
        .expect("sandboxCli map must exist");
    for required_op in [
        "cli_version",
        "cli_help",
        "sandbox_init",
        "sandbox_status",
        "sandbox_add_commit",
        "sandbox_diff",
        "sandbox_log",
        "sandbox_diag",
    ] {
        let entry = cli
            .get(required_op)
            .unwrap_or_else(|| panic!("sandboxCli missing '{required_op}'"));
        assert!(
            entry["maxMs"].as_f64().unwrap_or(0.0) > 0.0,
            "sandboxCli '{required_op}' maxMs must be > 0"
        );
    }
}
