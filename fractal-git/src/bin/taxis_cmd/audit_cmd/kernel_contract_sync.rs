//! Module: taxis_cmd::audit_cmd::kernel_contract_sync — Native Schema & Bounds SSOT Verifier
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_contract_sync.rs
//! Architecture Role: Validates `quality-evidence.schema.json` -> `quality_contracts.rs` DTO
//!   completeness and `contracts/diff-bounds-contract.json` -> `fg_gate::diff_bounds` constant
//!   alignment purely in Rust without external Node.js scripts.
//!
//! Domain Governance Rules: FGT-COR-001, FGT-GAT-001.

use std::path::Path;

use serde_json::Value;

#[path = "diff_bounds_contract_sync.rs"]
mod diff_bounds_contract_sync;

use self::diff_bounds_contract_sync::verify_diff_bounds_contract;

/// Result returned by native schema and differential-bounds contract verification.
#[derive(Debug, Clone)]
pub(super) struct ContractSyncReport {
    /// True when zero schema or constant drift violations exist.
    pub(super) passed: bool,
    /// Number of schema/contract files inspected.
    pub(super) schemas_checked: usize,
    /// Number of schema `$defs` types and numeric invariants verified.
    pub(super) types_verified: usize,
    /// Detailed drift violations.
    pub(super) violations: Vec<String>,
}

/// Runs pure-Rust verification of `quality-evidence.schema.json`, `quality_contracts.rs`, and
/// `contracts/diff-bounds-contract.json` against compiled Rust kernel constants.
pub(super) fn audit_contract_sync(project_root: &Path) -> ContractSyncReport {
    let mut violations = Vec::new();
    let mut schemas_checked = 0usize;
    let mut types_verified = 0usize;

    verify_quality_schema_sync(
        project_root,
        &mut schemas_checked,
        &mut types_verified,
        &mut violations,
    );
    verify_diff_bounds_contract(
        project_root,
        &mut schemas_checked,
        &mut types_verified,
        &mut violations,
    );

    ContractSyncReport {
        passed: violations.is_empty(),
        schemas_checked,
        types_verified,
        violations,
    }
}

fn verify_quality_schema_sync(
    project_root: &Path,
    schemas_checked: &mut usize,
    types_verified: &mut usize,
    violations: &mut Vec<String>,
) {
    let schema_path = project_root.join("quality-evidence.schema.json");
    let contracts_path = project_root.join("crates/fg-core/src/models/quality_contracts.rs");
    let Ok(schema_raw) = std::fs::read_to_string(&schema_path) else {
        violations.push(format!(
            "FGT-COR-001: Missing canonical schema '{}'",
            schema_path.display()
        ));
        return;
    };
    *schemas_checked += 1;
    let Ok(schema): Result<Value, _> = serde_json::from_str(&schema_raw) else {
        violations.push("FGT-COR-001: Invalid JSON in quality-evidence.schema.json".to_owned());
        return;
    };
    let Ok(rust_src) = std::fs::read_to_string(&contracts_path) else {
        violations.push(format!(
            "FGT-COR-001: Missing generated Rust contracts '{}'",
            contracts_path.display()
        ));
        return;
    };
    let Some(defs) = schema.get("$defs").and_then(Value::as_object) else {
        violations.push("FGT-COR-001: quality-evidence.schema.json missing $defs".to_owned());
        return;
    };

    for (def_name, shape) in defs {
        if !has_rust_type_decl(&rust_src, def_name) {
            push_missing_schema_type(violations, def_name);
            continue;
        }
        *types_verified += 1;
        if shape.get("type").and_then(Value::as_str) == Some("object")
            && shape.get("additionalProperties") != Some(&Value::Bool(false))
        {
            push_open_object_schema(violations, def_name);
        }
    }
    if !has_rust_type_decl(&rust_src, "QualityDocument") {
        violations.push(
            "FGT-COR-001: Root enum QualityDocument missing in quality_contracts.rs".to_owned(),
        );
    } else {
        *types_verified += 1;
    }
}

#[cold]
fn push_missing_schema_type(violations: &mut Vec<String>, def_name: &str) {
    violations.push(format!(
        "FGT-COR-001: Quality contract drift — type '{def_name}' missing from quality_contracts.rs"
    ));
}

#[cold]
fn push_open_object_schema(violations: &mut Vec<String>, def_name: &str) {
    violations.push(format!(
        "FGT-COR-001: Schema object '{def_name}' must enforce additionalProperties: false"
    ));
}

fn has_rust_type_decl(rust_src: &str, name: &str) -> bool {
    let patterns = [
        format!("pub struct {name} "),
        format!("pub struct {name}{{"),
        format!("pub enum {name} "),
        format!("pub enum {name}{{"),
        format!("pub type {name} "),
    ];
    patterns.iter().any(|p| rust_src.contains(p.as_str()))
}
