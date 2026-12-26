//! Module: fg-gate — Python Function Complexity & Trampoline Tracker
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/python_trampoline.rs
//! Architecture Role: Tracks active Python `def`/`async def` boundaries, cyclomatic complexity,
//!   and single-statement pass-through forwarding wrapper candidates.

use crate::audit_engine::trampoline::{parse_simple_return_call, TrampolineCandidate};

use super::PolyglotAstAnalysis;

#[derive(Default)]
pub(super) struct PyFuncTracker {
    pub(super) active: bool,
    pub(super) name: String,
    pub(super) def_indent: usize,
    pub(super) start_line: usize,
    pub(super) last_code_line: usize,
    pub(super) cc: u32,
    pub(super) body_stmts: usize,
    pub(super) return_callee: Option<String>,
    pub(super) invalid_tramp: bool,
}

pub(super) fn update_py_func(
    m_trim: &str,
    indent: usize,
    line_num: usize,
    func: &mut PyFuncTracker,
    analysis: &mut PolyglotAstAnalysis,
) {
    if let Some(rest) = m_trim
        .strip_prefix("async def ")
        .or_else(|| m_trim.strip_prefix("def "))
    {
        if indent == 0 {
            analysis.exported_symbols += 1;
        }
        func.active = true;
        func.name.clear();
        func.name
            .push_str(rest.split('(').next().unwrap_or("").trim());
        func.def_indent = indent;
        func.start_line = line_num;
        func.last_code_line = line_num;
        func.cc = 1;
        func.body_stmts = 0;
        func.return_callee = None;
        func.invalid_tramp = false;
        return;
    }
    if !func.active {
        return;
    }
    func.last_code_line = line_num;
    func.body_stmts += 1;
    let branches = count_py_branches(m_trim);
    func.cc += branches;
    if branches > 0 || func.body_stmts > 1 {
        func.invalid_tramp = true;
    } else if let Some(callee) = parse_simple_return_call(m_trim, false)
        .filter(|target| !target.contains('.') || target.starts_with("self."))
    {
        func.return_callee = Some(callee.to_owned());
    } else {
        func.invalid_tramp = true;
    }
}

pub(super) fn flush_py_func(
    func: &mut PyFuncTracker,
    candidates: &mut Vec<TrampolineCandidate>,
    analysis: &mut PolyglotAstAnalysis,
) {
    analysis.function_complexities.push(f64::from(func.cc));
    if !func.invalid_tramp {
        if let Some(callee) = func.return_callee.take() {
            candidates.push(TrampolineCandidate {
                fn_name: func.name.clone(),
                callee_name: callee,
                line: func.start_line,
                line_span: func.last_code_line.saturating_sub(func.start_line) + 1,
                is_public: func.def_indent == 0 && !func.name.starts_with('_'),
                is_trait_or_adapter: false,
            });
        }
    }
    func.active = false;
}

fn count_py_branches(m_trim: &str) -> u32 {
    let head = m_trim.starts_with("if ")
        || m_trim.starts_with("elif ")
        || m_trim.starts_with("for ")
        || m_trim.starts_with("while ")
        || m_trim.starts_with("except");
    u32::from(head)
        + u32::try_from(m_trim.matches(" and ").count() + m_trim.matches(" or ").count())
            .unwrap_or(0)
}
