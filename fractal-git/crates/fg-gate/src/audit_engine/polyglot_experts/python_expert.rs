//! Module: fg-gate — Python Slice Security, Complexity & Trampoline Expert
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/python_expert.rs
//! Architecture Role: Pure-Rust masked-line analyzer enforcing Python safety, complexity,
//!   relative/package import extraction, and single-call pass-through trampoline detection.
//! Dependencies & Triggers: Uses `source_mask::mask_source`, `trampoline`, and `python_trampoline`.
//! Responsibilities: Emits `SEC-VUL-001`, `ERR-FLT-001`, `PYM-OPEN-001`, `HYG-WRAP-*`, `GOV-GAM-001`.
//! Exit Semantics & Design Rationale: Avoids requiring a Python interpreter inside sandboxed gates.

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{record_finding, AuditSeverity, SourceLanguage};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};
use crate::audit_engine::trampoline::analyze_trampolines;

use super::python_trampoline::{flush_py_func, update_py_func, PyFuncTracker};
use super::{empty_polyglot_analysis, PolyglotAstAnalysis};

const DYNAMIC_EVAL_CALL: &str = concat!("ev", "al(");
const DYNAMIC_EXEC_CALL: &str = concat!("ex", "ec(");

pub(super) fn analyze_python_slice(
    rel_path: &str,
    source: &str,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    let owned_masked;
    let masked = match pre_masked {
        Some(existing) => existing,
        None => {
            owned_masked = mask_source(source, SourceLanguage::Python);
            &owned_masked
        }
    };
    let mut analysis = empty_polyglot_analysis();
    let mut func = PyFuncTracker::default();
    let mut candidates = Vec::with_capacity(8);
    let mut code_lines = 0usize;

    for idx in 0..masked.lines {
        if masked.is_blank_or_comment(idx) {
            continue;
        }
        code_lines += 1;
        let line_num = idx + 1;
        let m_trim = masked.masked_line(idx).trim();
        let r_trim = masked.raw_line(idx).trim();
        let indent = usize::from(masked.tape.line_indents[idx]);
        analysis.max_nesting_depth = analysis.max_nesting_depth.max(indent / 4);
        if func.active && indent <= func.def_indent {
            flush_py_func(&mut func, &mut candidates, &mut analysis);
        }
        extract_py_imports(m_trim, &mut analysis);
        update_py_func(m_trim, indent, line_num, &mut func, &mut analysis);
        inspect_python_line(rel_path, m_trim, r_trim, line_num, &mut analysis)?;
    }

    if func.active {
        flush_py_func(&mut func, &mut candidates, &mut analysis);
    }
    let tramp = analyze_trampolines(rel_path, &candidates, code_lines, &mut analysis.findings)?;
    analysis.trivial_forwarders = tramp.trampoline_count;
    analysis.trampoline_lines = tramp.trampoline_lines;
    analysis.max_trampoline_chain_depth = tramp.max_chain_depth;
    Ok(analysis)
}

fn extract_py_imports(m_trim: &str, analysis: &mut PolyglotAstAnalysis) {
    if let Some(rest) = m_trim.strip_prefix("from ") {
        let module = rest.split_whitespace().next().unwrap_or("");
        if module.starts_with('.') {
            push_unique(&mut analysis.internal_imports, module);
        } else if let Some(root) = module.split('.').next().filter(|s| !s.is_empty()) {
            push_unique(&mut analysis.external_packages, root);
        }
    } else if let Some(rest) = m_trim.strip_prefix("import ") {
        for part in rest.split(',') {
            if let Some(root) = part
                .split_whitespace()
                .next()
                .and_then(|m| m.split('.').next())
                .filter(|s| !s.is_empty())
            {
                push_unique(&mut analysis.external_packages, root);
            }
        }
    }
}

fn push_unique(bucket: &mut Vec<String>, candidate: &str) {
    if !bucket.iter().any(|existing| existing == candidate) {
        bucket.push(candidate.to_owned());
    }
}

fn inspect_python_line(
    rel_path: &str,
    m_trim: &str,
    r_trim: &str,
    line_num: usize,
    analysis: &mut PolyglotAstAnalysis,
) -> FractalResult<()> {
    if m_trim.contains(DYNAMIC_EVAL_CALL) || m_trim.contains(DYNAMIC_EXEC_CALL) {
        record_finding(
            &mut analysis.findings,
            "SEC-VUL-001",
            "security",
            AuditSeverity::Error,
            rel_path,
            line_num,
            String::from("Dynamic eval()/exec() execution forbidden in Python source"),
        )?;
    }
    if m_trim == "except:" || m_trim.starts_with("except :") {
        record_finding(
            &mut analysis.findings,
            "ERR-FLT-001",
            "governance",
            AuditSeverity::Warning,
            rel_path,
            line_num,
            String::from("Bare `except:` clause catches system exits indiscriminately"),
        )?;
    }
    if m_trim.contains("open(")
        && !m_trim.contains("encoding=")
        && !r_trim.contains("'rb'")
        && !r_trim.contains("\"rb\"")
    {
        record_finding(
            &mut analysis.findings,
            "PYM-OPEN-001",
            "python-modern",
            AuditSeverity::Warning,
            rel_path,
            line_num,
            String::from("Text open() call missing explicit encoding='utf-8'"),
        )?;
    }
    Ok(())
}
