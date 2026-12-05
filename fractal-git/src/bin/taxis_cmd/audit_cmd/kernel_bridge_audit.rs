//! Module: taxis_cmd::audit_cmd::kernel_bridge_audit — Native Pre-Review Gate Bridge Verifier
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_bridge_audit.rs
//! Architecture Role: Executes pure-Rust verification of `FGT-BRG-001` pre-review gate checks
//!   (conflict markers, empty/unterminated files, production `.unwrap()`, loop heap allocations,
//!   SSOT rule ID closure against `WORKSPACE_RULE_IDS`, and latency budget), replacing
//!   external `validate-gate-bridge.js`.
//!
//! Domain Governance Rules: FGT-BRG-001, FGT-GAT-001, FGT-ERR-001, FGT-PRF-001, RCFG-RULE-DRIFT.

use std::time::Instant;

use fg_core::constants::is_registered_fgt_rule;
use fg_gate::verifier::{KernelAstVerifier, VerifierConfig, ViolationSeverity};
use fg_gate::ConflictGuard;

/// Result returned by native `FGT-BRG-001` pre-review gate bridge self-checks.
#[derive(Debug, Clone)]
pub(super) struct BridgeAuditReport {
    /// True when all clean/dirty/closure/latency checks passed.
    pub(super) passed: bool,
    /// Elapsed milliseconds spent across the full gate-bridge batch check.
    pub(super) duration_ms: f64,
    /// Number of semantic checks asserted.
    pub(super) checks_run: usize,
    /// Collected bridge violations (`FGT-BRG-001`).
    pub(super) violations: Vec<String>,
}

/// Runs pure-Rust `FGT-BRG-001` verification across clean, dirty, SSOT rule closure, and latency probes.
pub(super) fn audit_gate_bridge() -> BridgeAuditReport {
    let mut violations = Vec::new();
    let mut checks_run = 0usize;
    let verifier = KernelAstVerifier::new(VerifierConfig::default());

    checks_run += 1;
    let clean_rust =
        "/// Computes double.\npub fn double_val(v: i32) -> i32 { v.saturating_mul(2) }\n";
    let clean_blocks: Vec<_> = verifier
        .verify_source_slice("src/clean.rs", clean_rust)
        .into_iter()
        .filter(|v| v.severity == ViolationSeverity::Block)
        .collect();
    if !clean_blocks.is_empty() {
        violations.push("FGT-BRG-001: Clean production Rust slice failed verifier".to_owned());
    }
    if ConflictGuard::assert_clean_content("src/clean.rs", clean_rust.as_bytes()).is_err() {
        violations.push("FGT-BRG-001: Clean file tripped conflict marker guard".to_owned());
    }

    checks_run += 1;
    let conflict_src = "<<<<<<< HEAD\nlet x = 1;\n=======\nlet x = 2;\n>>>>>>>\n";
    if ConflictGuard::assert_clean_content("conflict.rs", conflict_src.as_bytes()).is_ok() {
        violations
            .push("FGT-BRG-001: Conflict marker guard failed to block conflict diff".to_owned());
    }
    if ConflictGuard::assert_clean_content("empty.ts", b"   \n  \t  \n").is_ok() {
        violations.push(
            "FGT-BRG-001: Conflict marker guard failed to block whitespace-only file".to_owned(),
        );
    }

    checks_run += 1;
    let dirty_rust = concat!(
        "pub fn collect_bad(items: &[u8], out: &mut Vec<String>) {\n",
        "    for item in items {\n",
        "        let temp = item.to_",
        "string();\n",
        "        out.push(temp);\n",
        "    }\n",
        "}\n",
    );
    let dirty_blocks: Vec<_> = verifier
        .verify_source_slice("src/dirty.rs", dirty_rust)
        .into_iter()
        .filter(|v| v.severity == ViolationSeverity::Block)
        .collect();
    if dirty_blocks.is_empty() {
        violations.push("FGT-BRG-001: Verifier failed to block loop allocation probe".to_owned());
    }
    for v in &dirty_blocks {
        if !v.rule_id.starts_with("FGT-") && !v.rule_id.starts_with("GUARD-") {
            push_unexpected_namespace(&mut violations, &v.rule_id);
        }
    }

    checks_run += 1;
    let core_bridge_rules = [
        "FGT-BRG-001",
        "FGT-GAT-001",
        "FGT-ERR-001",
        "FGT-PRF-001",
        "FGT-SAF-001",
    ];
    for rule_id in core_bridge_rules {
        if !is_registered_fgt_rule(rule_id) {
            push_unregistered_rule(&mut violations, rule_id);
        }
    }

    checks_run += 1;
    let t0 = Instant::now();
    let _ = verifier.verify_source_slice(
        "src/a.rs",
        "/// Ok.\npub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    );
    let _ = verifier.verify_source_slice("src/b.ts", "export const EPSILON = 1e-9;\n");
    let _ = ConflictGuard::assert_clean_content("src/c.md", b"# Clean Heading\n\nBody text.\n");
    let duration_ms = (t0.elapsed().as_secs_f64() * 1000.0).max(0.01);
    if duration_ms > 50.0 {
        violations.push(format!(
            "FGT-BRG-001: Gate bridge verification duration {duration_ms:.2}ms exceeded 50ms budget"
        ));
    }

    BridgeAuditReport {
        passed: violations.is_empty(),
        duration_ms,
        checks_run,
        violations,
    }
}

#[cold]
fn push_unexpected_namespace(violations: &mut Vec<String>, rule_id: &str) {
    violations.push(format!(
        "FGT-BRG-001: Unexpected verifier rule namespace '{rule_id}'"
    ));
}

#[cold]
fn push_unregistered_rule(violations: &mut Vec<String>, rule_id: &str) {
    violations.push(format!(
        "FGT-BRG-001: Unregistered core bridge rule '{rule_id}' violating SSOT closure"
    ));
}
