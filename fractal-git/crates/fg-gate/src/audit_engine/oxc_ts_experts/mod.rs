//! Module: fg-gate — Oxc AST TypeScript / JavaScript Quality Expert Facade
//! File Path: crates/fg-gate/src/audit_engine/oxc_ts_experts/mod.rs
//! Architecture Role: Pure-Rust syntactic analyzer for `.ts`, `.tsx`, `.js`, `.jsx`, `.mjs`, `.cjs`
//!   files powered by `oxc_parser v0.158.0` operating strictly over immutable in-memory slices.
//! Dependencies & Triggers: Coordinates `cycles`, `checks`, and `visitor`; consumed by `audit_engine`.
//! Responsibilities: Parse TS/JS files in zero-copy arenas and return metrics and SSOT findings.
//! Exit Semantics & Design Rationale: Zero filesystem writes or external Node.js subprocess calls.

#[cfg(feature = "ast-gate")]
mod checks;
mod cycles;
mod cycles_resolve;
#[cfg(all(test, feature = "ast-gate"))]
mod unit_tests;
#[cfg(feature = "ast-gate")]
mod visitor;

pub use cycles::{
    analyze_dependency_cycles, analyze_ts_dependency_cycles, group_cross_language_imports,
    group_ts_imports, scan_ts_tautological_calls,
};

#[cfg(not(feature = "ast-gate"))]
use fg_core::error::FractalError;
use fg_core::error::FractalResult;
#[cfg(feature = "ast-gate")]
use oxc_allocator::Allocator;
#[cfg(feature = "ast-gate")]
use oxc_ast_visit::Visit;
#[cfg(feature = "ast-gate")]
use oxc_parser::Parser;
#[cfg(feature = "ast-gate")]
use oxc_span::SourceType;

#[cfg(feature = "ast-gate")]
use crate::audit_engine::rule_registry::{
    is_test_code_path, record_finding, AuditSeverity, SourceLanguage,
};
use crate::audit_engine::rule_registry::{AuditFinding, SnapshotFileSlice};
#[cfg(feature = "ast-gate")]
use crate::audit_engine::source_mask::{mask_source, MaskedSource};
#[cfg(feature = "ast-gate")]
use crate::audit_engine::trampoline::{analyze_trampolines, TrampolineAnalysis};
#[cfg(feature = "ast-gate")]
use visitor::OxcTsVisitor;

/// Structural metrics and findings extracted by Oxc AST analysis of one TS/JS snapshot slice.
#[derive(Debug, Clone, PartialEq)]
pub struct TsAstAnalysis {
    /// Maximum nested control-flow block depth across the file.
    pub max_nesting_depth: usize,
    /// Number of exported functions, variables, classes, and types.
    pub exported_symbols: usize,
    /// Cyclomatic complexity for each concrete function body.
    pub function_complexities: Vec<f64>,
    /// Internal relative import paths resolved from the current file.
    pub internal_imports: Vec<String>,
    /// External third-party package imports outside workspace files.
    pub external_packages: Vec<String>,
    /// Count of active pass-through forwarding wrapper functions.
    pub trivial_forwarders: usize,
    /// Physical lines spanned by active trampoline jump wrappers.
    pub trampoline_lines: usize,
    /// Maximum intra-file trampoline jump-call chain depth.
    pub max_trampoline_chain_depth: usize,
    /// Verified AST findings collected for this file.
    pub findings: Vec<AuditFinding>,
}

/// Evaluates TypeScript and JavaScript source bytes using `oxc_parser` without Node.js.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] on unsupported paths, rule
/// closure failure, or builds missing the `ast-gate` feature.
#[cfg(feature = "ast-gate")]
pub fn analyze_typescript_ast(slice: &SnapshotFileSlice<'_>) -> FractalResult<TsAstAnalysis> {
    analyze_typescript_ast_with_masked(slice, None)
}

#[cfg(feature = "ast-gate")]
pub(crate) fn analyze_typescript_ast_with_masked(
    slice: &SnapshotFileSlice<'_>,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<TsAstAnalysis> {
    let pre_utf8 = std::str::from_utf8(slice.content).ok();
    analyze_typescript_source_with_masked(slice.rel_path, pre_utf8, pre_masked)
}

#[cfg(feature = "ast-gate")]
pub(crate) fn analyze_typescript_source_with_masked(
    rel_path: &str,
    source_opt: Option<&str>,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<TsAstAnalysis> {
    let ext = rel_path.rsplit_once('.').map_or("", |(_, suffix)| suffix);
    let source_type = match ext.to_ascii_lowercase().as_str() {
        "tsx" => SourceType::tsx(),
        "ts" | "mts" | "cts" => SourceType::ts(),
        "jsx" => SourceType::jsx(),
        "mjs" => SourceType::mjs(),
        "cjs" => SourceType::cjs(),
        "js" => SourceType::unambiguous(),
        _ => {
            return Err(fg_core::error::FractalError::PolicyViolation(format!(
                "AST analyzer supports TS/JS (.ts/.tsx/.mts/.cts/.js/.jsx/.mjs/.cjs); rejected '{rel_path}'"
            )));
        }
    };
    let is_test_file = is_test_code_path(rel_path);
    let Some(source) = source_opt else {
        let mut findings = Vec::with_capacity(1);
        if !is_test_file {
            record_finding(
                &mut findings,
                "FGT-VRF-001",
                "oxc-ts",
                AuditSeverity::Error,
                rel_path,
                1,
                String::from("Invalid UTF-8 bytes in JS/TS source slice"),
            )?;
        }
        return Ok(TsAstAnalysis {
            max_nesting_depth: 0,
            exported_symbols: 0,
            function_complexities: Vec::new(),
            internal_imports: Vec::new(),
            external_packages: Vec::new(),
            trivial_forwarders: 0,
            trampoline_lines: 0,
            max_trampoline_chain_depth: 0,
            findings,
        });
    };
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type).parse();

    let mut line_starts = Vec::with_capacity(64);
    line_starts.push(0usize);
    collect_line_starts(source.as_bytes(), &mut line_starts);

    let mut visitor = OxcTsVisitor {
        rel_path,
        source,
        line_starts: &line_starts,
        is_daemon_path: rel_path.contains("/daemon") || rel_path.contains("server."),
        is_test_file,
        in_export: false,
        active_fn_name: None,
        control_depth: 0,
        max_nesting_depth: 0,
        exported_symbols: 0,
        cc_stack: Vec::with_capacity(8),
        function_complexities: Vec::with_capacity(16),
        internal_imports: Vec::with_capacity(8),
        external_packages: Vec::with_capacity(8),
        trampoline_candidates: Vec::with_capacity(8),
        findings: Vec::with_capacity(8),
        deferred_error: None,
    };

    if !parsed.diagnostics.is_empty() && !is_test_file {
        let err_detail = parsed
            .diagnostics
            .first()
            .map(ToString::to_string)
            .unwrap_or_else(|| String::from("syntax error in JS/TS source"));
        visitor.emit(
            "FGT-VRF-001",
            "oxc-ts",
            AuditSeverity::Error,
            0,
            &format!("Failed to parse JS/TS source with oxc AST: {err_detail}"),
        );
    }

    visitor.visit_program(&parsed.program);
    if let Some(gate_err) = visitor.deferred_error {
        return Err(gate_err);
    }

    let tramp = if visitor.trampoline_candidates.is_empty() {
        TrampolineAnalysis::default()
    } else {
        let code_lines = match pre_masked {
            Some(masked) => masked.code_line_count(),
            None => mask_source(source, SourceLanguage::TypeScript).code_line_count(),
        };
        analyze_trampolines(
            rel_path,
            &visitor.trampoline_candidates,
            code_lines,
            &mut visitor.findings,
        )?
    };

    Ok(TsAstAnalysis {
        max_nesting_depth: visitor.max_nesting_depth,
        exported_symbols: visitor.exported_symbols,
        function_complexities: visitor.function_complexities,
        internal_imports: visitor.internal_imports,
        external_packages: visitor.external_packages,
        trivial_forwarders: tramp.trampoline_count,
        trampoline_lines: tramp.trampoline_lines,
        max_trampoline_chain_depth: tramp.max_chain_depth,
        findings: visitor.findings,
    })
}

/// Fail-closed stub when `fg-gate` is compiled without the `ast-gate` feature.
///
/// # Errors
///
/// Always returns [`fg_core::error::FractalError::PolicyViolation`] so AST evaluation never
/// silently reports zero defects in slim builds.
#[cfg(not(feature = "ast-gate"))]
pub fn analyze_typescript_ast(slice: &SnapshotFileSlice<'_>) -> FractalResult<TsAstAnalysis> {
    analyze_typescript_ast_with_masked(slice, None)
}

#[cfg(not(feature = "ast-gate"))]
pub(crate) fn analyze_typescript_ast_with_masked(
    slice: &SnapshotFileSlice<'_>,
    pre_masked: Option<&crate::audit_engine::source_mask::MaskedSource<'_>>,
) -> FractalResult<TsAstAnalysis> {
    analyze_typescript_source_with_masked(slice.rel_path, None, pre_masked)
}

#[cfg(not(feature = "ast-gate"))]
pub(crate) fn analyze_typescript_source_with_masked(
    rel_path: &str,
    _source_opt: Option<&str>,
    _pre_masked: Option<&crate::audit_engine::source_mask::MaskedSource<'_>>,
) -> FractalResult<TsAstAnalysis> {
    Err(FractalError::PolicyViolation(format!(
        "TypeScript AST audit for '{rel_path}' requires the 'ast-gate' Cargo feature"
    )))
}

#[cfg(feature = "ast-gate")]
fn collect_line_starts(bytes: &[u8], starts: &mut Vec<usize>) {
    let mut newline_offsets = Vec::with_capacity(bytes.len() / 32 + 16);
    fg_core::simd::find_newlines_into(bytes, &mut newline_offsets);
    starts.reserve(newline_offsets.len());
    for offset in newline_offsets {
        starts.push(offset as usize + 1);
    }
}

#[cfg(all(test, not(feature = "ast-gate")))]
mod slim_tests {
    use super::*;

    #[test]
    fn slim_build_fails_closed_on_typescript_ast_audit() {
        let slice = SnapshotFileSlice {
            rel_path: "src/demo.ts",
            content: b"export const x = 1;\n",
        };
        let err = analyze_typescript_ast(&slice).expect_err("must fail closed without ast-gate");
        assert!(err.to_string().contains("ast-gate"));
    }
}
