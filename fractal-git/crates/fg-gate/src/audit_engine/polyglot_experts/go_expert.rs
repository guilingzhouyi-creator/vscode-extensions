//! Module: fg-gate — Go Snapshot Quality, Error-Handling & Trampoline Expert
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/go_expert.rs
//! Architecture Role: Pure-Rust masked-line analyzer for `.go` files extracting exports,
//!   cyclomatic complexity, imports, `GOM-*` rules, and pass-through trampoline wrappers.
//! Dependencies & Triggers: Uses `source_mask::mask_source`, `trampoline`, and `go_rules`.
//! Responsibilities: Populate [`PolyglotAstAnalysis`] metrics and Go findings deterministically.
//! Exit Semantics & Design Rationale: Zero external `go` toolchain calls inside sandboxed gates.

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{is_test_code_path, SourceLanguage};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};
use crate::audit_engine::trampoline::{
    analyze_trampolines, parse_simple_return_call, TrampolineCandidate,
};

use super::go_rules::{
    check_go_line_rules, count_go_branches, extract_go_func_sig, update_go_imports,
};
use super::{empty_polyglot_analysis, PolyglotAstAnalysis};

struct GoScanState {
    in_import_block: bool,
    brace_depth: usize,
    in_func: bool,
    func_start_line: usize,
    func_name: String,
    func_receiver: String,
    func_is_public: bool,
    func_is_entry: bool,
    func_cc: u32,
    func_body_stmts: usize,
    func_return_callee: Option<String>,
    func_invalid_tramp: bool,
    code_lines: usize,
}

impl Default for GoScanState {
    fn default() -> Self {
        Self {
            in_import_block: false,
            brace_depth: 0,
            in_func: false,
            func_start_line: 0,
            func_name: String::with_capacity(32),
            func_receiver: String::with_capacity(16),
            func_is_public: false,
            func_is_entry: false,
            func_cc: 1,
            func_body_stmts: 0,
            func_return_callee: None,
            func_invalid_tramp: false,
            code_lines: 0,
        }
    }
}

pub(super) fn analyze_go_slice(
    rel_path: &str,
    source: &str,
    pre_masked: Option<&MaskedSource<'_>>,
) -> FractalResult<PolyglotAstAnalysis> {
    let owned_masked;
    let masked = match pre_masked {
        Some(existing) => existing,
        None => {
            owned_masked = mask_source(source, SourceLanguage::Go);
            &owned_masked
        }
    };
    let mut analysis = empty_polyglot_analysis();
    let is_test = is_test_code_path(rel_path) || rel_path.ends_with("_test.go");
    let mut state = GoScanState::default();
    let mut candidates = Vec::with_capacity(8);

    let mut idx = 0usize;
    while idx < masked.lines {
        process_go_line(
            rel_path,
            idx,
            masked,
            is_test,
            &mut state,
            &mut candidates,
            &mut analysis,
        )?;
        idx += 1;
    }

    let tramp = analyze_trampolines(
        rel_path,
        &candidates,
        state.code_lines,
        &mut analysis.findings,
    )?;
    analysis.trivial_forwarders = tramp.trampoline_count;
    analysis.trampoline_lines = tramp.trampoline_lines;
    analysis.max_trampoline_chain_depth = tramp.max_chain_depth;
    Ok(analysis)
}

fn process_go_line(
    rel_path: &str,
    idx: usize,
    masked: &MaskedSource<'_>,
    is_test: bool,
    state: &mut GoScanState,
    candidates: &mut Vec<TrampolineCandidate>,
    analysis: &mut PolyglotAstAnalysis,
) -> FractalResult<()> {
    if masked.is_blank_or_comment(idx) {
        return Ok(());
    }
    state.code_lines += 1;
    let m_trim = masked.masked_line(idx).trim();
    let r_trim = masked.raw_line(idx).trim();
    let line_num = idx + 1;

    if update_go_imports(m_trim, r_trim, &mut state.in_import_block, analysis) {
        return Ok(());
    }

    let opens = m_trim.bytes().filter(|&b| b == b'{').count();
    let closes = m_trim.bytes().filter(|&b| b == b'}').count();

    if state.brace_depth == 0 {
        check_go_top_level_decl(m_trim, line_num, opens, closes, state, analysis);
    } else if state.in_func {
        update_go_func_body(m_trim, state);
    }

    if !is_test {
        check_go_line_rules(
            rel_path,
            m_trim,
            line_num,
            state.func_is_entry,
            &mut analysis.findings,
        )?;
    }

    state.brace_depth = state
        .brace_depth
        .saturating_add(opens)
        .saturating_sub(closes);
    let nest = if state.in_func {
        state.brace_depth.saturating_sub(1)
    } else {
        state.brace_depth
    };
    if nest > analysis.max_nesting_depth {
        analysis.max_nesting_depth = nest;
    }
    if state.in_func && state.brace_depth == 0 {
        finalize_go_func(line_num, state, candidates, analysis);
    }
    Ok(())
}

fn check_go_top_level_decl(
    m_trim: &str,
    line_num: usize,
    opens: usize,
    closes: usize,
    state: &mut GoScanState,
    analysis: &mut PolyglotAstAnalysis,
) {
    if let Some((recv, name)) = extract_go_func_sig(m_trim) {
        let is_pub = name.as_bytes().first().is_some_and(u8::is_ascii_uppercase);
        if is_pub {
            analysis.exported_symbols += 1;
        }
        if opens > closes {
            state.in_func = true;
            state.func_start_line = line_num;
            state.func_name.clear();
            state.func_name.push_str(name);
            state.func_receiver.clear();
            state.func_receiver.push_str(recv);
            state.func_is_public = is_pub;
            state.func_is_entry = name == "main" || name == "init";
            state.func_cc = 1;
            state.func_body_stmts = 0;
            state.func_return_callee = None;
            state.func_invalid_tramp = false;
        } else if opens == 1 && closes == 1 {
            analysis.function_complexities.push(1.0);
        }
        return;
    }
    for kw in ["type ", "const ", "var "] {
        if let Some(rest) = m_trim.strip_prefix(kw) {
            let ident = rest
                .trim_start()
                .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .next()
                .unwrap_or("");
            if ident.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                analysis.exported_symbols += 1;
            }
            break;
        }
    }
}

fn update_go_func_body(m_trim: &str, state: &mut GoScanState) {
    if m_trim == "}" {
        return;
    }
    state.func_body_stmts += 1;
    let branches = count_go_branches(m_trim);
    state.func_cc += branches;
    if branches > 0 || state.func_body_stmts > 1 {
        state.func_invalid_tramp = true;
    } else if let Some(callee) = parse_simple_return_call(m_trim, true).filter(|target| {
        !target.contains('.')
            || (!state.func_receiver.is_empty()
                && target
                    .strip_prefix(state.func_receiver.as_str())
                    .is_some_and(|rest| rest.starts_with('.')))
    }) {
        state.func_return_callee = Some(callee.to_owned());
    } else {
        state.func_invalid_tramp = true;
    }
}

fn finalize_go_func(
    end_line: usize,
    state: &mut GoScanState,
    candidates: &mut Vec<TrampolineCandidate>,
    analysis: &mut PolyglotAstAnalysis,
) {
    analysis
        .function_complexities
        .push(f64::from(state.func_cc));
    if !state.func_invalid_tramp {
        if let Some(callee) = state.func_return_callee.take() {
            let line_span = end_line.saturating_sub(state.func_start_line) + 1;
            candidates.push(TrampolineCandidate {
                fn_name: state.func_name.clone(),
                callee_name: callee,
                line: state.func_start_line,
                line_span,
                is_public: state.func_is_public,
                is_trait_or_adapter: false,
            });
        }
    }
    state.in_func = false;
    state.func_return_callee = None;
}
