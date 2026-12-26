//! Module: fg-gate — Cross-Language Trampoline & Jump-Call Chain Analyzer
//! File Path: crates/fg-gate/src/audit_engine/trampoline.rs
//! Architecture Role: Evaluates pass-through wrapper candidates emitted by Rust, TS/JS, Go,
//!   Python, and GDScript experts, separating legitimate trait implementations and single-hop
//!   `pub` facade delegates from ELOC-gaming jump chains.
//! Dependencies & Triggers: Delegates graph traversal and finding emission to `trampoline_graph`.
//! Responsibilities: Compute `trampoline_count`, `trampoline_lines`, `max_chain_depth`, and
//!   escalate multi-hop or dense pass-through wrappers to `Error` findings.
//! Exit Semantics & Design Rationale: Zero false positives on Rust trait impls and single-hop
//!   cross-module `pub` delegates unless they participate in a multi-hop jump chain (`depth >= 2`).

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{is_test_or_fixture_path, AuditFinding, AuditSeverity};

use super::trampoline_graph::{
    build_intra_file_edges, compute_chain_depths, emit_trampoline_findings, mark_deep_chain_nodes,
};

#[cfg(test)]
#[path = "trampoline_tests.rs"]
mod tests;

/// Maximum physical line span for an isolated single-hop `HYG-WRAP-001` wrapper.
pub const MAX_ISOLATED_WRAPPER_LINES: usize = 4;
/// Trampoline wrapper count threshold that escalates `HYG-WRAP-001` to `Error` + `GOV-GAM-001`.
pub const ESCALATE_WRAPPER_COUNT: usize = 3;
/// Minimum trampoline wrapper count paired with density ratio > 12% for escalation.
pub const DENSE_WRAPPER_COUNT: usize = 2;
/// Maximum allowed trampoline-to-code ratio when `count >= 2` before escalation.
pub const MAX_TRAMPOLINE_RATIO: f64 = 0.12;

/// Candidate single-statement pass-through forwarding function detected in a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrampolineCandidate {
    /// Name of the wrapper function or method.
    pub fn_name: String,
    /// Qualified or unqualified callee target called by this wrapper.
    pub callee_name: String,
    /// 1-based starting line number of the wrapper definition.
    pub line: usize,
    /// Physical line span of the wrapper definition.
    pub line_span: usize,
    /// Whether the wrapper has public or exported visibility.
    pub is_public: bool,
    /// Whether this wrapper is a Rust trait impl or legitimate single-hop facade adapter.
    pub is_trait_or_adapter: bool,
}

/// Summary metrics produced by intra-file trampoline and jump-chain analysis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrampolineAnalysis {
    /// Number of active (non-exempt) trampoline wrappers detected in the file.
    pub trampoline_count: usize,
    /// Total physical lines spanned by active trampoline wrappers.
    pub trampoline_lines: usize,
    /// Maximum intra-file jump-call chain depth (`A -> B -> C` yields depth >= 2).
    pub max_chain_depth: usize,
}

/// Evaluates `candidates` for intra-file jump chains and isolated pass-through wrappers.
///
/// `total_code_lines` is the file's non-blank, non-comment line count before trampoline subtraction
/// (i.e. `eloc + trampoline_lines`).
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if SSOT rule registration fails.
pub fn analyze_trampolines(
    rel_path: &str,
    candidates: &[TrampolineCandidate],
    total_code_lines: usize,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<TrampolineAnalysis> {
    if candidates.is_empty() || is_test_or_fixture_path(rel_path) {
        return Ok(TrampolineAnalysis::default());
    }

    let len = candidates.len();
    let edges = build_intra_file_edges(candidates);
    let depths = compute_chain_depths(&edges);
    let in_deep_chain = mark_deep_chain_nodes(&edges, &depths);

    let mut active = vec![false; len];
    let mut trampoline_count = 0usize;
    let mut trampoline_lines = 0usize;
    let mut max_chain_depth = 0usize;

    let mut idx = 0usize;
    while idx < len {
        let is_active = in_deep_chain[idx]
            || (!candidates[idx].is_trait_or_adapter
                && candidates[idx].line_span <= MAX_ISOLATED_WRAPPER_LINES);
        if is_active {
            active[idx] = true;
            trampoline_count += 1;
            trampoline_lines += candidates[idx].line_span;
            if depths[idx] > max_chain_depth {
                max_chain_depth = depths[idx];
            }
        }
        idx += 1;
    }

    if trampoline_count == 0 {
        return Ok(TrampolineAnalysis::default());
    }

    let denom = total_code_lines.max(trampoline_lines).max(1) as f64;
    let ratio = (trampoline_lines as f64) / denom;
    let gaming_triggered = max_chain_depth >= 2
        || trampoline_count >= ESCALATE_WRAPPER_COUNT
        || (trampoline_count >= DENSE_WRAPPER_COUNT && ratio > MAX_TRAMPOLINE_RATIO);
    let isolated_severity = if gaming_triggered {
        AuditSeverity::Error
    } else {
        AuditSeverity::Warning
    };

    emit_trampoline_findings(
        rel_path,
        candidates,
        &active,
        &depths,
        &in_deep_chain,
        isolated_severity,
        gaming_triggered,
        findings,
    )?;

    Ok(TrampolineAnalysis {
        trampoline_count,
        trampoline_lines,
        max_chain_depth,
    })
}

/// Extracts `callee` from a single-statement `return callee(simple_args)` line.
#[must_use]
pub fn parse_simple_return_call(stmt: &str, strip_semi: bool) -> Option<&str> {
    let raw_body = stmt.strip_prefix("return ")?.trim();
    let body = if strip_semi {
        raw_body.strip_suffix(';').unwrap_or(raw_body).trim()
    } else {
        raw_body
    };
    let open = body.find('(')?;
    if !body.ends_with(')') {
        return None;
    }
    let callee = body[..open].trim();
    let args = body[open + 1..body.len() - 1].trim();
    let callee_ok = !callee.is_empty()
        && callee
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.');
    let args_ok = args.is_empty()
        || args.split(',').all(|arg| {
            let clean = arg.trim().trim_start_matches(['&', '*']);
            !clean.is_empty()
                && clean
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.')
        });
    (callee_ok && args_ok).then_some(callee)
}

/// Returns `true` when `callee` represents a cross-module or inner-field facade target.
#[must_use]
pub fn is_cross_module_or_field_delegate(callee: &str) -> bool {
    if callee.starts_with("crate::")
        || callee.starts_with("super::")
        || callee.starts_with("fg_")
        || callee.starts_with("std::")
        || callee.starts_with("core::")
        || callee.starts_with("alloc::")
    {
        return true;
    }
    if let Some(after_self) = callee
        .strip_prefix("self.")
        .or_else(|| callee.strip_prefix("this."))
    {
        return after_self.contains('.');
    }
    false
}
