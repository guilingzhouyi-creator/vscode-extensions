//! Module: fg-gate — Polyglot Audit Experts Entry Facade
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/mod.rs
//! Architecture Role: Pure-Rust multi-language AST & structural quality dispatcher over
//!   in-memory snapshot slices for Rust (`syn`), Python, PowerShell/Bash, and GDScript.
//! Dependencies & Triggers: Dispatches to `rust_expert`, `python_expert`, and
//!   `shell_gdscript_experts` based on [`SourceLanguage`].
//! Responsibilities: Define [`PolyglotAstAnalysis`] and dispatch `analyze_polyglot_slice`.
//! Exit Semantics & Design Rationale: Zero filesystem mutation and zero child processes.

mod gdscript_expert;
mod go_expert;
mod go_rules;
mod python_expert;
mod python_trampoline;
#[cfg(feature = "ast-gate")]
mod rust_expert;
#[cfg(feature = "ast-gate")]
mod rust_visit_impl;
#[cfg(feature = "ast-gate")]
mod rust_visitor;
mod shell_gdscript_experts;
pub mod shell_taint;
mod shell_taint_operands;
#[cfg(test)]
mod shell_taint_tests;

#[cfg(test)]
mod unit_tests;

pub use shell_taint::scan_destructive_taint;

#[cfg(not(feature = "ast-gate"))]
use fg_core::error::FractalError;
use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{AuditFinding, SnapshotFileSlice, SourceLanguage};
use crate::audit_engine::source_mask::MaskedSource;

/// Structural metrics and findings emitted by polyglot experts.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyglotAstAnalysis {
    /// Maximum observed nesting depth.
    pub max_nesting_depth: usize,
    /// Publicly exported symbol count (`pub` items / top-level `def`/`func`).
    pub exported_symbols: usize,
    /// Function cyclomatic complexities.
    pub function_complexities: Vec<f64>,
    /// Internal workspace module imports.
    pub internal_imports: Vec<String>,
    /// External crate/package dependencies.
    pub external_packages: Vec<String>,
    /// Count of active pass-through forwarding wrapper functions.
    pub trivial_forwarders: usize,
    /// Physical lines spanned by active trampoline jump wrappers.
    pub trampoline_lines: usize,
    /// Maximum intra-file trampoline jump-call chain depth.
    pub max_trampoline_chain_depth: usize,
    /// Verified SSOT findings.
    pub findings: Vec<AuditFinding>,
}

/// Dispatches snapshot slice analysis by [`SourceLanguage`] for non-TS languages.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if a rule ID fails registry
/// validation or if Rust AST evaluation is requested without the `ast-gate` feature.
pub fn analyze_polyglot_slice(
    slice: &SnapshotFileSlice<'_>,
    language: SourceLanguage,
) -> FractalResult<PolyglotAstAnalysis> {
    analyze_polyglot_slice_with_masked(slice, language, None)
}

pub(crate) fn analyze_polyglot_slice_with_masked(
    slice: &SnapshotFileSlice<'_>,
    language: SourceLanguage,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    let source = std::str::from_utf8(slice.content).unwrap_or("");
    analyze_polyglot_source_with_masked((slice.rel_path, source), language, pre_masked)
}

pub(crate) fn analyze_polyglot_source_with_masked(
    input: (&str, &str),
    language: SourceLanguage,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    let (rel_path, source) = input;
    match language {
        SourceLanguage::Rust => analyze_rust_slice(rel_path, source, pre_masked),
        SourceLanguage::Go => go_expert::analyze_go_slice(rel_path, source, pre_masked),
        SourceLanguage::Python => python_expert::analyze_python_slice(rel_path, source, pre_masked),
        SourceLanguage::Shell => {
            shell_gdscript_experts::analyze_shell_slice(rel_path, source, pre_masked)
        }
        SourceLanguage::GdScript => {
            gdscript_expert::analyze_gdscript_slice(rel_path, source, pre_masked)
        }
        _ => Ok(empty_polyglot_analysis()),
    }
}

#[cfg(feature = "ast-gate")]
fn analyze_rust_slice(
    rel_path: &str,
    source: &str,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    rust_expert::analyze_rust_syn_ast(rel_path, source, pre_masked)
}

#[cfg(not(feature = "ast-gate"))]
fn analyze_rust_slice(
    rel_path: &str,
    _source: &str,
    _pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    Err(FractalError::PolicyViolation(format!(
        "Rust AST audit for '{rel_path}' requires the 'ast-gate' Cargo feature"
    )))
}

pub(super) fn empty_polyglot_analysis() -> PolyglotAstAnalysis {
    PolyglotAstAnalysis {
        max_nesting_depth: 0,
        exported_symbols: 0,
        function_complexities: Vec::new(),
        internal_imports: Vec::new(),
        external_packages: Vec::new(),
        trivial_forwarders: 0,
        trampoline_lines: 0,
        max_trampoline_chain_depth: 0,
        findings: Vec::new(),
    }
}
