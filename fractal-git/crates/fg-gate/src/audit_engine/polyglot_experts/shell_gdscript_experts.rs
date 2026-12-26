//! Module: fg-gate — Shell & GDScript Snapshot Experts
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/shell_gdscript_experts.rs
//! Architecture Role: Pure-Rust masked analyzers for PowerShell/Bash headers/destructive ops and
//!   dispatcher for GDScript expert (`gdscript_expert`).
//! Dependencies & Triggers: Emits `PS-ERROR-001`, `SH-INIT-001`, `GUARD-DESTR-001`.
//! Responsibilities: Enforce workspace shell contracts deterministically without invoking shells.

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{record_finding, AuditSeverity, SourceLanguage};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};

use super::{empty_polyglot_analysis, PolyglotAstAnalysis};

pub(super) fn analyze_shell_slice(
    rel_path: &str,
    source: &str,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    let owned_masked;
    let masked = match pre_masked {
        Some(existing) => existing,
        None => {
            owned_masked = mask_source(source, SourceLanguage::Shell);
            &owned_masked
        }
    };
    let mut analysis = empty_polyglot_analysis();
    let is_ps1 = rel_path.ends_with(".ps1") || rel_path.ends_with(".psm1");
    let mut has_error_action = false;
    let mut has_strict_bash = false;
    let mut idx = 0usize;
    while idx < masked.lines {
        if !masked.is_blank_or_comment(idx) {
            let m_line = masked.masked_line(idx);
            if m_line.contains("ErrorActionPreference") {
                has_error_action = true;
            }
            if m_line.contains("set -euo pipefail") {
                has_strict_bash = true;
            }
            if m_line.trim_start().starts_with("function ") || m_line.contains("() {") {
                analysis.exported_symbols += 1;
                analysis.function_complexities.push(1.0);
            }
        }
        idx += 1;
    }

    if is_ps1 && !has_error_action {
        record_finding(
            &mut analysis.findings,
            "PS-ERROR-001",
            "shell-safety",
            AuditSeverity::Warning,
            rel_path,
            1,
            String::from("PowerShell script missing $ErrorActionPreference = 'Stop'"),
        )?;
    }
    if rel_path.ends_with(".sh") && !has_strict_bash {
        record_finding(
            &mut analysis.findings,
            "SH-INIT-001",
            "shell-lint",
            AuditSeverity::Warning,
            rel_path,
            1,
            String::from("POSIX/Bash script missing strict `set -euo pipefail` header"),
        )?;
    }
    for hit in super::shell_taint::scan_destructive_taint(rel_path, source) {
        push_taint_finding(&mut analysis.findings, rel_path, hit)?;
    }
    Ok(analysis)
}

fn push_taint_finding(
    findings: &mut Vec<crate::audit_engine::rule_registry::AuditFinding>,
    rel_path: &str,
    hit: (usize, &'static str, &'static str),
) -> FractalResult<()> {
    let (line_num, rule_id, message) = hit;
    let analyzer = if rule_id == "GUARD-VAR-001" {
        "shell-safety"
    } else {
        "security"
    };
    record_finding(
        findings,
        rule_id,
        analyzer,
        AuditSeverity::Error,
        rel_path,
        line_num,
        String::from(message),
    )
}
