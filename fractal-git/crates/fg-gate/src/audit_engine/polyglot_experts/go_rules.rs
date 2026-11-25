//! Module: fg-gate — Go Line Rules, Import Classification & Branch Counters
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/go_rules.rs
//! Architecture Role: Pure-Rust rule matchers (`GOM-ERR-001`, `GOM-CTX-001`, `GOM-STYLE-001`)
//!   and import/branch classifiers invoked by `go_expert`.

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{record_finding, AuditFinding, AuditSeverity};

use super::PolyglotAstAnalysis;

pub(super) fn update_go_imports(
    m_trim: &str,
    r_trim: &str,
    in_import_block: &mut bool,
    analysis: &mut PolyglotAstAnalysis,
) -> bool {
    if *in_import_block {
        if m_trim.starts_with(')') {
            *in_import_block = false;
            return true;
        }
        if let Some(spec) = extract_quoted_import(r_trim) {
            classify_go_import(spec, analysis);
        }
        return true;
    }
    if m_trim.starts_with("import (") || m_trim == "import(" {
        *in_import_block = !m_trim.contains(')');
        return true;
    }
    if m_trim.starts_with("import ") {
        if let Some(spec) = extract_quoted_import(r_trim) {
            classify_go_import(spec, analysis);
        }
        return true;
    }
    false
}

fn extract_quoted_import(raw_trim: &str) -> Option<&str> {
    let start = raw_trim.find('"')?;
    let rest = &raw_trim[start + 1..];
    let end = rest.find('"')?;
    let spec = &rest[..end];
    (!spec.is_empty()).then_some(spec)
}

fn classify_go_import(spec: &str, analysis: &mut PolyglotAstAnalysis) {
    let first_seg = spec.split('/').next().unwrap_or(spec);
    let is_internal = spec.starts_with("./")
        || spec.starts_with("../")
        || (spec.contains('/') && !first_seg.contains('.'));
    let bucket = if is_internal {
        &mut analysis.internal_imports
    } else {
        &mut analysis.external_packages
    };
    if !bucket.iter().any(|existing| existing == spec) {
        bucket.push(spec.to_owned());
    }
}

pub(super) fn extract_go_func_sig(m_trim: &str) -> Option<(&str, &str)> {
    let after_func = m_trim.strip_prefix("func ")?.trim_start();
    let (recv, name_start) = if let Some(after_open) = after_func.strip_prefix('(') {
        let (recv_decl, rest) = after_open.split_once(')')?;
        let recv_name = recv_decl.split_whitespace().next().unwrap_or("").trim();
        (recv_name, rest.trim_start())
    } else {
        ("", after_func)
    };
    let name = name_start.split(['(', '[']).next()?.trim();
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some((recv, name))
}

pub(super) fn count_go_branches(m_trim: &str) -> u32 {
    let mut count = 0u32;
    if m_trim.starts_with("if ")
        || m_trim.contains("} else if ")
        || m_trim.starts_with("for ")
        || m_trim.starts_with("case ")
    {
        count += 1;
    }
    count + u32::try_from(m_trim.matches("&&").count() + m_trim.matches("||").count()).unwrap_or(0)
}

pub(super) fn check_go_line_rules(
    rel_path: &str,
    m_trim: &str,
    line_num: usize,
    is_entry_func: bool,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    let ignores_err = !m_trim.starts_with("for ")
        && m_trim.contains('(')
        && (m_trim.starts_with("_ =") || m_trim.contains(", _ =") || m_trim.contains(", _ :="));
    if ignores_err {
        record_finding(
            findings,
            "GOM-ERR-001",
            "go-modern",
            AuditSeverity::Warning,
            rel_path,
            line_num,
            String::from("Go error return assigned to blank identifier `_` without handling"),
        )?;
    }
    let bypasses_ctx = m_trim.contains("context.TODO(")
        || (!is_entry_func
            && (m_trim.contains("http.Get(")
                || m_trim.contains("http.Post(")
                || m_trim.contains("http.Head(")
                || m_trim.contains("exec.Command(")));
    if bypasses_ctx {
        record_finding(
            findings,
            "GOM-CTX-001",
            "go-modern",
            AuditSeverity::Warning,
            rel_path,
            line_num,
            String::from("Go call drops or placeholders context propagation (use *Context / ctx)"),
        )?;
    }
    if m_trim.contains("interface{}") || m_trim.contains("ioutil.") {
        record_finding(
            findings,
            "GOM-STYLE-001",
            "go-modern",
            AuditSeverity::Warning,
            rel_path,
            line_num,
            String::from(
                "Deprecated Go idiom (`interface{}` or `io/ioutil`); modernize to `any`/`os`/`io`",
            ),
        )?;
    }
    Ok(())
}
