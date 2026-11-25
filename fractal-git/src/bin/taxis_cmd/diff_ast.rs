//! Module: taxis_cmd::diff_ast — AST Structural Symbol-Summary Diff Renderer
//! File Path: src/bin/taxis_cmd/diff_ast.rs
//! Architecture Role: Condenses file comparisons into compact AST-level symbol, complexity,
//!   ELOC, and finding deltas using `fg_gate::audit_engine`, saving Agent context tokens.
//! Dependencies & Triggers: Dispatched from `diff::handle_diff` under `--format ast-summary`.
//! Responsibilities: Analyze before/after in-memory blobs and emit concise JSON or text summaries,
//!   gracefully degrading to line counts on unparseable or binary files.
//! Exit Semantics & Design Rationale: Read-only; never fails on syntax errors inside WIP edits.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation in hot loops

use fg_gate::audit_engine::{audit_snapshot_slices, FileAuditOutcome, SnapshotFileSlice};
use serde::Serialize;

use super::common::print_json;
use super::diff::FileComparison;

/// Structural summary of changes for a single file comparison.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct AstFileDiffSummary {
    pub(crate) path: String,
    pub(crate) status: &'static str,
    pub(crate) binary: bool,
    pub(crate) language: String,
    pub(crate) lines_before: usize,
    pub(crate) lines_after: usize,
    pub(crate) eloc_delta: isize,
    pub(crate) exported_symbols_before: usize,
    pub(crate) exported_symbols_after: usize,
    pub(crate) exported_delta: isize,
    pub(crate) functions_before: usize,
    pub(crate) functions_after: usize,
    pub(crate) max_depth_before: usize,
    pub(crate) max_depth_after: usize,
    pub(crate) findings_after: usize,
    pub(crate) parse_mode: &'static str,
}

/// Renders AST symbol & complexity summaries for all changed files in `comparisons`.
pub(crate) fn report_ast_summary(comparisons: &[FileComparison], json_mode: bool) {
    let summaries: Vec<AstFileDiffSummary> = comparisons.iter().map(summarize_one).collect();
    if json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "diff",
            "format": "ast-summary",
            "file_count": summaries.len(),
            "files": summaries,
        }));
        return;
    }
    for s in &summaries {
        if s.binary {
            println!("{} {} [binary]", s.status, s.path);
            continue;
        }
        println!(
            "{} {} [{}|{}] lines:{}->{} eloc:{:+} exports:{}->{} ({:+}) funcs:{}->{} depth:{}->{} findings:{}",
            s.status,
            s.path,
            s.language,
            s.parse_mode,
            s.lines_before,
            s.lines_after,
            s.eloc_delta,
            s.exported_symbols_before,
            s.exported_symbols_after,
            s.exported_delta,
            s.functions_before,
            s.functions_after,
            s.max_depth_before,
            s.max_depth_after,
            s.findings_after,
        );
    }
}

fn summarize_one(comp: &FileComparison) -> AstFileDiffSummary {
    let path = comp.path().to_owned();
    let status = comp.status_code();
    if comp.is_binary() {
        return AstFileDiffSummary {
            path,
            status,
            binary: true,
            language: "binary".to_owned(),
            lines_before: 0,
            lines_after: 0,
            eloc_delta: 0,
            exported_symbols_before: 0,
            exported_symbols_after: 0,
            exported_delta: 0,
            functions_before: 0,
            functions_after: 0,
            max_depth_before: 0,
            max_depth_after: 0,
            findings_after: 0,
            parse_mode: "binary",
        };
    }

    let before = analyze_side(&comp.old_path, comp.old_text.as_deref());
    let after = analyze_side(&comp.new_path, comp.new_text.as_deref());
    let lang = after.as_ref().or(before.as_ref()).map_or_else(
        || "other".to_owned(),
        |o| format!("{:?}", o.language).to_lowercase(),
    );
    let (lb, eb, xb, fb, db) = extract_metrics(before.as_ref());
    let (la, ea, xa, fa, da) = extract_metrics(after.as_ref());
    let findings_after = after.as_ref().map_or(0, |o| o.findings.len());
    let has_ast = before.as_ref().is_some_and(used_ast) || after.as_ref().is_some_and(used_ast);

    AstFileDiffSummary {
        path,
        status,
        binary: false,
        language: lang,
        lines_before: lb,
        lines_after: la,
        eloc_delta: ea as isize - eb as isize,
        exported_symbols_before: xb,
        exported_symbols_after: xa,
        exported_delta: xa as isize - xb as isize,
        functions_before: fb,
        functions_after: fa,
        max_depth_before: db,
        max_depth_after: da,
        findings_after,
        parse_mode: if has_ast { "ast" } else { "line-fallback" },
    }
}

fn used_ast(outcome: &FileAuditOutcome) -> bool {
    outcome.exported_symbols > 0
        || !outcome.function_complexities.is_empty()
        || outcome.max_nesting_depth > 0
}

fn extract_metrics(outcome: Option<&FileAuditOutcome>) -> (usize, usize, usize, usize, usize) {
    match outcome {
        Some(o) => (
            o.lines,
            o.eloc,
            o.exported_symbols,
            o.function_complexities.len(),
            o.max_nesting_depth,
        ),
        None => (0, 0, 0, 0, 0),
    }
}

fn analyze_side(rel_path: &str, bytes_opt: Option<&[u8]>) -> Option<FileAuditOutcome> {
    let content = bytes_opt?;
    let slices = [SnapshotFileSlice { rel_path, content }];
    if let Ok(mut bundle) = audit_snapshot_slices(&slices) {
        return bundle.file_outcomes.pop();
    }
    #[cfg(not(feature = "ast-gate"))]
    {
        let language = fg_gate::audit_engine::SourceLanguage::detect(rel_path);
        let mut findings = Vec::with_capacity(4);
        if let Ok(hygiene) = fg_gate::audit_engine::hygiene_expert::inspect_file_hygiene(
            &slices[0],
            language,
            &mut findings,
        ) {
            return Some(FileAuditOutcome {
                file: rel_path.to_owned(),
                language,
                lines: hygiene.lines,
                non_blank_lines: hygiene.non_blank_lines,
                eloc: hygiene.eloc,
                max_nesting_depth: 0,
                exported_symbols: 0,
                function_complexities: Vec::new(),
                internal_imports: Vec::new(),
                external_packages: Vec::new(),
                shannon_entropy: hygiene.shannon_entropy,
                trivial_forwarders: 0,
                trampoline_lines: 0,
                max_trampoline_chain_depth: 0,
                findings,
            });
        }
    }
    None
}
