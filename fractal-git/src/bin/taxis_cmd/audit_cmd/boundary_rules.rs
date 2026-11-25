//! Module: taxis_cmd::audit_cmd::boundary_rules — Boundary Rule Checkers
//! File Path: src/bin/taxis_cmd/audit_cmd/boundary_rules.rs
//! Architecture Role: Evaluates error propagation, loop heap-allocations, `unsafe` safety
//!   proofs, Rustdoc presence, vague identifiers, and forbidden comment terminology.

use super::boundary_state::{brace_delta, FileScanState};
use super::boundary_tokens::{
    contains_macro_call, contains_word_pair, contains_word_token, has_method_call,
    has_standalone_ascii_term, push_boundary_violation, push_jargon_violation,
    push_pub_doc_violation, push_vague_ident_violation,
};

pub(super) fn check_error_propagation(
    line: &str,
    rel: &str,
    line_num: usize,
    violations: &mut Vec<String>,
) {
    let unwrap_pat = concat!(".un", "wrap");
    let expect_pat = concat!(".ex", "pect");
    if has_method_call(line, unwrap_pat) || has_method_call(line, expect_pat) {
        push_boundary_violation(
            violations,
            "FGT-ERR-001: Naked panic-or-fail call in production code",
            rel,
            line_num,
        );
    }
    let panic_pat = concat!("pan", "ic!");
    let todo_pat = concat!("to", "do!");
    let unimpl_pat = concat!("unimple", "mented!");
    if contains_macro_call(line, panic_pat)
        || contains_macro_call(line, todo_pat)
        || contains_macro_call(line, unimpl_pat)
    {
        push_boundary_violation(
            violations,
            "FGT-ERR-001: Explicit panic/placeholder macro",
            rel,
            line_num,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_loop_allocation(
    line: &str,
    trimmed: &str,
    is_prod: bool,
    is_comment: bool,
    rel: &str,
    line_num: usize,
    state: &mut FileScanState,
    violations: &mut Vec<String>,
) {
    if !is_prod {
        state.in_loop_block = false;
        state.loop_brace_depth = 0;
        return;
    }
    if trimmed.starts_with("for ")
        || trimmed.starts_with("while ")
        || trimmed.starts_with("loop ")
        || trimmed == "loop{"
    {
        state.in_loop_block = true;
    }
    if !state.in_loop_block {
        return;
    }
    state.loop_brace_depth += brace_delta(line);
    if !is_comment && line_has_transient_alloc(line) {
        push_boundary_violation(
            violations,
            "FGT-PRF-001: Transient heap allocation inside loop",
            rel,
            line_num,
        );
    }
    if state.loop_brace_depth <= 0 {
        state.in_loop_block = false;
        state.loop_brace_depth = 0;
    }
}

/// Cold-path error formatting and owned string pushes are excluded for 1:1 parity with the
/// retired Node.js boundary scanner (`Vec::new`, `String::from`, `Box::new`).
fn line_has_transient_alloc(line: &str) -> bool {
    let vec_new = concat!("Vec", "::", "new");
    let str_from = concat!("String::", "from");
    let box_new = concat!("Box::", "new");
    contains_word_token(line, vec_new)
        || contains_word_token(line, str_from)
        || contains_word_token(line, box_new)
}

pub(super) fn advance_safety_proof(trimmed: &str, was_pending: bool) -> bool {
    let no_prefix = trimmed
        .strip_prefix("///")
        .or_else(|| trimmed.strip_prefix("//!"))
        .or_else(|| trimmed.strip_prefix("//"));
    if let Some(comment_body) = no_prefix {
        if comment_body.trim_start().starts_with("SAFETY:") {
            return true;
        }
        return was_pending;
    }
    false
}

pub(super) fn check_unsafe_proof(
    trimmed: &str,
    has_proof: bool,
    rel: &str,
    line_num: usize,
    violations: &mut Vec<String>,
) {
    if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
        return;
    }
    let unsafe_kw = concat!("un", "safe ");
    let unsafe_brace = concat!("un", "safe {");
    let is_unsafe = trimmed.starts_with(unsafe_kw)
        || trimmed == unsafe_brace
        || contains_word_pair(trimmed, concat!("un", "safe"), '{');
    if is_unsafe && !has_proof {
        push_boundary_violation(
            violations,
            "FGT-SAF-001: Undocumented unsafe block missing safety proof",
            rel,
            line_num,
        );
    }
}

pub(super) fn check_public_rustdoc(
    raw_trimmed: &str,
    masked_trimmed: &str,
    is_prod: bool,
    has_pending_doc: &mut bool,
    rel: &str,
    line_num: usize,
    violations: &mut Vec<String>,
) {
    if raw_trimmed.starts_with("///") || raw_trimmed.starts_with("//!") {
        *has_pending_doc = true;
        return;
    }
    if masked_trimmed.starts_with("#[") {
        return;
    }
    if is_prod && starts_with_pub_decl(masked_trimmed) && !*has_pending_doc {
        push_pub_doc_violation(violations, rel, line_num, raw_trimmed);
    }
    if !masked_trimmed.is_empty() {
        *has_pending_doc = false;
    }
}

fn starts_with_pub_decl(trimmed: &str) -> bool {
    let Some(after_pub) = trimmed.strip_prefix("pub ") else {
        return false;
    };
    ["struct ", "enum ", "fn ", "trait ", "const ", "type "]
        .iter()
        .any(|kw| after_pub.starts_with(kw))
}

pub(super) fn check_vague_identifier(
    line: &str,
    rel: &str,
    line_num: usize,
    violations: &mut Vec<String>,
) {
    let Some(idx) = line.find("let ") else {
        return;
    };
    if idx > 0 && line.as_bytes()[idx - 1].is_ascii_alphanumeric() {
        return;
    }
    let rest = line[idx + 4..].trim_start();
    let after_mut = rest.strip_prefix("mut ").map_or(rest, str::trim_start);
    let ident_len = after_mut
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    let ident = &after_mut[..ident_len];
    let after_ident = after_mut[ident_len..].trim_start();
    if (after_ident.starts_with(':') || after_ident.starts_with('='))
        && matches!(ident, "data" | "item" | "res" | "tmp" | "ret" | "obj")
    {
        push_vague_ident_violation(violations, ident, rel, line_num);
    }
}

pub(super) fn check_forbidden_jargon(
    trimmed: &str,
    rel: &str,
    line_num: usize,
    violations: &mut Vec<String>,
) {
    let terms: &[&str] = &[
        concat!("TO", "DO"),
        concat!("FIX", "ME"),
        concat!("HA", "CK"),
        concat!("XX", "X"),
        concat!("te", "mp"),
        concat!("leg", "acy"),
    ];
    let sprint_prefix = concat!("spr", "int");
    if has_standalone_ascii_term(trimmed, sprint_prefix, true)
        || terms
            .iter()
            .any(|term| has_standalone_ascii_term(trimmed, term, false))
    {
        push_jargon_violation(violations, rel, line_num, trimmed);
    }
}
