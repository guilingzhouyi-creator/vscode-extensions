//! Module: fg-algorithms::diff::eloc_5d — 5D Riemannian Effective Lines of Code
//! File Path: crates/fg-algorithms/src/diff/eloc_5d.rs
//! Architecture Role: Pure Rust zero-allocation 5D ELOC evaluation and TSPR density metrics.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001 (zero transient heap allocation).

use serde::{Deserialize, Serialize};

use super::eloc_5d_lang::classify_trimmed_for_syntax;
#[path = "eloc_5d_moves.rs"]
mod moves;
use super::engine::DiffEngine;
use super::patch::split_lines;

pub use moves::{MOVE_CONSERVATION_WEIGHT, MOVE_GATE_MIN_LINES, MOVE_GATE_MIN_SIMILARITY_BPS};

/// Language comment syntax family inferred from a file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LanguageSyntax {
    Generic,
    CStyle,
    PowerShell,
    HashDocstring,
    GdScript,
    HashOnly,
    SqlLua,
    Ini,
}

const EXT_SYNTAX_TABLE: &[(&[&str], LanguageSyntax)] = &[
    (&["ps1", "psm1", "psd1"], LanguageSyntax::PowerShell),
    (&["gd"], LanguageSyntax::GdScript),
    (&["py", "sh", "bash"], LanguageSyntax::HashDocstring),
    (&["yml", "yaml", "toml", "rb"], LanguageSyntax::HashOnly),
    (&["sql", "lua"], LanguageSyntax::SqlLua),
    (&["ini", "cfg", "conf"], LanguageSyntax::Ini),
];

/// Resolves the language comment syntax family from a repository path without allocating.
pub(super) fn language_syntax_for_path(path: &str) -> LanguageSyntax {
    let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let Some((_, ext)) = file_name.rsplit_once('.') else {
        return LanguageSyntax::Generic;
    };
    for &(exts, syntax) in EXT_SYNTAX_TABLE {
        if exts.iter().any(|cand| ext.eq_ignore_ascii_case(cand)) {
            return syntax;
        }
    }
    LanguageSyntax::CStyle
}

/// Unified turnover weight applied to deleted 5D ELOC in net batch turnover.
pub const DELETION_TURNOVER_WEIGHT: f64 = 0.8;

/// Classification of a source code line in 5D Riemannian phase space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineSemanticKind {
    /// Empty or whitespace-only line.
    Blank,
    /// Single-line or block comment interior/closing line.
    Comment,
    /// Documentation comment line (`///`, `//!`, `/** ... */`).
    DocComment,
    /// Trivial forwarding call or empty brace stub.
    Trampoline,
    /// Non-trivial executable or declarative code line.
    Substantive,
}

/// Active triple-quote docstring delimiter kind for Python and GDScript files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TripleQuoteKind {
    /// Not currently inside a triple-quoted docstring.
    #[default]
    None,
    /// Inside a `""" ... """` docstring block.
    Double,
    /// Inside a `''' ... '''` docstring block.
    Single,
}

/// Tracks multi-line block comment state across consecutive source lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CommentBlockState {
    /// Whether scanning is currently inside an unclosed block comment.
    pub in_block_comment: bool,
    /// Whether the active block comment started with a doc prefix (`/**`, `"""`, `'''`).
    pub in_doc_comment: bool,
    /// Active triple-quote delimiter when scanning Python/GDScript docstrings.
    pub quote_kind: TripleQuoteKind,
}

impl LineSemanticKind {
    /// Returns the 5D Riemannian effective line weight for this semantic kind.
    #[inline(always)]
    pub const fn weight(&self) -> f64 {
        match self {
            Self::Substantive => 1.0,
            _ => 0.0,
        }
    }

    /// Returns true if this line contains substantive code payload.
    #[inline(always)]
    pub const fn is_substantive(&self) -> bool {
        matches!(self, Self::Substantive)
    }
}

/// Returns whether a trimmed line is a mechanical trampoline or empty stub.
#[inline]
#[allow(dead_code)]
pub(super) fn is_mechanical_trampoline(trimmed_line: &str) -> bool {
    is_mechanical_trampoline_for_syntax(trimmed_line, true)
}

/// Returns whether a trimmed line is a mechanical trampoline or empty stub for a syntax family.
#[inline]
pub(super) fn is_mechanical_trampoline_for_syntax(
    trimmed_line: &str,
    allow_bare_implicit_return: bool,
) -> bool {
    if trimmed_line == "{}" || trimmed_line == "};" {
        return true;
    }
    if let Some(after_ret) = trimmed_line.strip_prefix("return") {
        if !after_ret.starts_with(char::is_whitespace) {
            return false;
        }
        let body = strip_optional_semicolon(after_ret.trim_start());
        return is_single_jump_call(body, true);
    }
    if let Some(after_arrow) = trimmed_line.strip_prefix("=>") {
        let body = strip_optional_semicolon(after_arrow.trim_start());
        return is_single_jump_call(body, true);
    }
    let has_semicolon = trimmed_line.ends_with(';');
    let body = strip_optional_semicolon(trimmed_line);
    if body.starts_with("self.") || body.starts_with("this.") {
        return is_single_jump_call(body, false);
    }
    !has_semicolon && allow_bare_implicit_return && is_single_jump_call(body, false)
}

#[inline]
fn strip_optional_semicolon(segment: &str) -> &str {
    if let Some(without_semi) = segment.strip_suffix(';') {
        without_semi.trim_end()
    } else {
        segment
    }
}

fn is_single_jump_call(expr: &str, allow_simple_literals: bool) -> bool {
    if !expr.ends_with(')') {
        return false;
    }
    let Some(open_idx) = expr.find('(') else {
        return false;
    };
    let callee = expr[..open_idx].trim_end();
    if !is_valid_jump_callee(callee) {
        return false;
    }
    let inner_args = &expr[open_idx + 1..expr.len() - 1];
    if inner_args.contains(['(', ')']) {
        return false;
    }
    let trimmed_args = inner_args.trim();
    if trimmed_args.is_empty() {
        return true;
    }
    trimmed_args
        .split(',')
        .all(|arg| is_simple_jump_arg(arg.trim(), allow_simple_literals))
}

fn is_valid_jump_callee(callee: &str) -> bool {
    if !is_clean_ident_path(callee, false) {
        return false;
    }
    if callee.contains('.') && !callee.starts_with("self.") && !callee.starts_with("this.") {
        return false;
    }
    !matches!(
        callee,
        "if" | "else"
            | "elif"
            | "while"
            | "for"
            | "match"
            | "switch"
            | "case"
            | "catch"
            | "typeof"
            | "sizeof"
            | "return"
            | "yield"
            | "await"
            | "throw"
            | "raise"
            | "assert"
            | "require"
            | "new"
            | "delete"
            | "super"
            | "Some"
            | "Ok"
            | "Err"
    )
}

fn is_simple_jump_arg(raw_arg: &str, allow_simple_literals: bool) -> bool {
    let stripped = raw_arg
        .strip_prefix("&mut ")
        .or_else(|| raw_arg.strip_prefix('&'))
        .or_else(|| raw_arg.strip_prefix('*'))
        .unwrap_or(raw_arg)
        .trim_start();
    if !is_clean_ident_path(stripped, allow_simple_literals) {
        return false;
    }
    !matches!(
        stripped,
        "if" | "else" | "match" | "fn" | "let" | "const" | "return" | "async" | "await"
    )
}

fn is_clean_ident_path(segment: &str, allow_digit_start: bool) -> bool {
    let bytes = segment.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if (!allow_digit_start && bytes[0].is_ascii_digit())
        || bytes[0] == b'.'
        || bytes[0] == b':'
        || bytes[bytes.len() - 1] == b'.'
        || bytes[bytes.len() - 1] == b':'
    {
        return false;
    }
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphanumeric() || byte == b'_' {
            index += 1;
            continue;
        }
        if byte == b'.' {
            if bytes.get(index + 1).copied() == Some(b'.')
                || bytes.get(index + 1).copied() == Some(b':')
            {
                return false;
            }
            index += 1;
            continue;
        }
        if byte == b':' {
            if bytes.get(index + 1).copied() != Some(b':')
                || bytes.get(index + 2).copied() == Some(b':')
                || bytes.get(index + 2).copied() == Some(b'.')
            {
                return false;
            }
            index += 2;
            continue;
        }
        return false;
    }
    true
}

/// Classifies one line using language-specific comment syntax inferred from `path`.
#[inline]
pub fn classify_line_for_path(
    path: &str,
    line_slice: &str,
    state: &mut CommentBlockState,
) -> LineSemanticKind {
    let trimmed_line = line_slice.trim();
    if trimmed_line.is_empty() {
        return LineSemanticKind::Blank;
    }
    let syntax = language_syntax_for_path(path);
    classify_trimmed_for_syntax(trimmed_line, state, syntax)
}

/// Classifies one line using and mutating multi-line block comment `state` without heap allocations.
#[inline]
pub fn classify_line_with_state(
    line_slice: &str,
    state: &mut CommentBlockState,
) -> LineSemanticKind {
    let trimmed_line = line_slice.trim();
    if trimmed_line.is_empty() {
        return LineSemanticKind::Blank;
    }
    classify_trimmed_for_syntax(trimmed_line, state, LanguageSyntax::Generic)
}

/// Classifies a single isolated line slice with zero heap allocations.
#[inline]
pub fn classify_line(line_slice: &str) -> LineSemanticKind {
    let mut initial_state = CommentBlockState::default();
    classify_line_with_state(line_slice, &mut initial_state)
}

/// 5D ELOC and density metrics evaluated over a single file.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct File5dElocMetrics {
    /// Total physical lines in the file.
    pub physical_lines: usize,
    /// Total blank lines.
    pub blank_lines: usize,
    /// Total comment and doc-comment lines.
    pub comment_lines: usize,
    /// Total substantive non-trampoline code lines.
    pub substantive_lines: usize,
    /// Total mechanical trampoline and empty stub lines.
    pub trampoline_lines: usize,
    /// Weighted effective lines of code (5D ELOC).
    pub effective_lines_of_code: f64,
    /// Ratio of non-comment, non-blank lines to physical lines.
    pub substantive_line_ratio: f64,
    /// Technical Substance Preservation Ratio over non-comment, non-blank lines.
    pub substance_preservation_ratio: f64,
    /// Ratio of trampoline lines to substantive plus trampoline lines.
    pub trampoline_ratio: f64,
}

/// Evaluates 5D ELOC metrics over a source code string using language syntax inferred from `path`.
pub fn evaluate_file_5d_eloc_for_path(path: &str, source_content: &str) -> File5dElocMetrics {
    evaluate_file_5d_eloc_with_syntax(source_content, language_syntax_for_path(path))
}

/// Evaluates 5D ELOC metrics over a source code string with stateful block comment tracking.
pub fn evaluate_file_5d_eloc(source_content: &str) -> File5dElocMetrics {
    evaluate_file_5d_eloc_with_syntax(source_content, LanguageSyntax::Generic)
}

/// Evaluates 5D ELOC metrics over a source code string for a specific `LanguageSyntax`.
fn evaluate_file_5d_eloc_with_syntax(
    source_content: &str,
    syntax: LanguageSyntax,
) -> File5dElocMetrics {
    let mut physical_lines = 0usize;
    let mut blank_lines = 0usize;
    let mut comment_lines = 0usize;
    let mut substantive_lines = 0usize;
    let mut trampoline_lines = 0usize;
    let mut effective_lines_of_code = 0.0f64;
    let mut comment_state = CommentBlockState::default();

    for source_line in source_content.lines() {
        physical_lines += 1;
        let trimmed = source_line.trim();
        let semantic_kind = if trimmed.is_empty() {
            LineSemanticKind::Blank
        } else {
            classify_trimmed_for_syntax(trimmed, &mut comment_state, syntax)
        };
        match semantic_kind {
            LineSemanticKind::Blank => blank_lines += 1,
            LineSemanticKind::Comment | LineSemanticKind::DocComment => comment_lines += 1,
            LineSemanticKind::Trampoline => trampoline_lines += 1,
            LineSemanticKind::Substantive => {
                substantive_lines += 1;
                effective_lines_of_code += semantic_kind.weight();
            }
        }
    }
    let non_comment_non_blank = physical_lines.saturating_sub(blank_lines + comment_lines);
    let substantive_line_ratio = if physical_lines > 0 {
        non_comment_non_blank as f64 / physical_lines as f64
    } else {
        0.0
    };
    let substance_preservation_ratio = if non_comment_non_blank > 0 {
        effective_lines_of_code / non_comment_non_blank as f64
    } else {
        0.0
    };
    let trampoline_denom = (substantive_lines + trampoline_lines).max(1) as f64;
    let trampoline_ratio = trampoline_lines as f64 / trampoline_denom;
    File5dElocMetrics {
        physical_lines,
        blank_lines,
        comment_lines,
        substantive_lines,
        trampoline_lines,
        effective_lines_of_code,
        substantive_line_ratio,
        substance_preservation_ratio,
        trampoline_ratio,
    }
}

/// 5D ELOC differential delta between old and new texts.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Diff5dElocDelta {
    /// Added physical lines.
    pub physical_lines_added: usize,
    /// Deleted physical lines.
    pub physical_lines_deleted: usize,
    /// Added 5D effective lines of code.
    pub effective_lines_added: f64,
    /// Deleted 5D effective lines of code.
    pub effective_lines_deleted: f64,
    /// Weighted net semantic turnover (`eloc_add + eloc_del * 0.8`).
    pub net_turnover_weighted: f64,
    /// Technical Substance Preservation Ratio on added lines.
    pub preservation_ratio_added: f64,
    /// Ratio of non-comment, non-blank additions to physical lines added.
    pub substantive_ratio_added: f64,
    /// Added blank lines.
    pub blank_lines_added: usize,
    /// Added comment and doc-comment lines.
    pub comment_lines_added: usize,
    /// Added structured documentation comment lines.
    pub doc_comment_lines_added: usize,
    /// Added non-comment, non-blank lines (substantive + trampoline).
    pub non_comment_non_blank_added: usize,
    /// Deleted executable or trampoline lines.
    pub executable_lines_deleted: usize,
    /// Added mechanical trampoline and empty stub lines.
    pub trampoline_lines_added: usize,
}

/// Raw accumulated counters before normalizing a `Diff5dElocDelta`.
#[derive(Debug, Clone, Copy, Default)]
struct DiffDeltaCounters {
    physical_lines_added: usize,
    blank_lines_added: usize,
    comment_lines_added: usize,
    doc_comment_lines_added: usize,
    trampoline_lines_added: usize,
    raw_substantive_lines_added: usize,
    effective_lines_added: f64,
    physical_lines_deleted: usize,
    effective_lines_deleted: f64,
    executable_lines_deleted: usize,
}

/// Extension trait providing deterministic decimal rounding.
pub trait FloatPrecisionExt: Sized {
    /// Rounds the float to the given number of decimal digits.
    fn round_to_precision(self, decimals: u32) -> f64;
}

impl FloatPrecisionExt for f64 {
    #[inline]
    fn round_to_precision(self, decimals: u32) -> f64 {
        let scaling_factor = 10f64.powi(decimals as i32);
        (self * scaling_factor).round() / scaling_factor
    }
}

/// Builds normalized `Diff5dElocDelta` metrics from accumulated counters.
#[inline]
fn assemble_diff_delta(counters: DiffDeltaCounters) -> Diff5dElocDelta {
    let non_comment_non_blank_added = counters
        .physical_lines_added
        .saturating_sub(counters.blank_lines_added + counters.comment_lines_added);
    let substantive_ratio_added = if counters.physical_lines_added > 0 {
        non_comment_non_blank_added as f64 / counters.physical_lines_added as f64
    } else {
        1.0
    };
    let preservation_ratio_added = if counters.physical_lines_added == 0 {
        1.0
    } else if non_comment_non_blank_added > 0 {
        counters.raw_substantive_lines_added as f64 / non_comment_non_blank_added as f64
    } else {
        0.0
    };
    let net_turnover_weighted = (counters.effective_lines_added
        + counters.effective_lines_deleted * DELETION_TURNOVER_WEIGHT)
        .round_to_precision(2);

    Diff5dElocDelta {
        physical_lines_added: counters.physical_lines_added,
        physical_lines_deleted: counters.physical_lines_deleted,
        effective_lines_added: counters.effective_lines_added,
        effective_lines_deleted: counters.effective_lines_deleted,
        net_turnover_weighted,
        preservation_ratio_added,
        substantive_ratio_added,
        blank_lines_added: counters.blank_lines_added,
        comment_lines_added: counters.comment_lines_added,
        doc_comment_lines_added: counters.doc_comment_lines_added,
        non_comment_non_blank_added,
        executable_lines_deleted: counters.executable_lines_deleted,
        trampoline_lines_added: counters.trampoline_lines_added,
    }
}

/// Classifies every slice in `lines` in full file context into pre-allocated `out_kinds`.
fn classify_file_lines_into(
    lines: &[&str],
    syntax: LanguageSyntax,
    out_kinds: &mut Vec<LineSemanticKind>,
) {
    let mut comment_state = CommentBlockState::default();
    for line_slice in lines {
        let trimmed = line_slice.trim();
        let kind = if trimmed.is_empty() {
            LineSemanticKind::Blank
        } else {
            classify_trimmed_for_syntax(trimmed, &mut comment_state, syntax)
        };
        out_kinds.push(kind);
    }
}

/// Evaluates file-level 5D ELOC differential delta for a known repository `path`.
pub fn evaluate_file_diff_5d_eloc_for_path(
    path: &str,
    old_content: &str,
    new_content: &str,
) -> Diff5dElocDelta {
    evaluate_file_diff_5d_eloc_with_syntax(old_content, new_content, language_syntax_for_path(path))
}

/// Evaluates file-level 5D ELOC differential delta between full `old_content` and `new_content`.
///
/// Tracks multi-line block comment state across full file context before diffing lines so edited
/// interior lines inside `/* ... */` are classified accurately rather than treated as substantive.
pub fn evaluate_file_diff_5d_eloc(old_content: &str, new_content: &str) -> Diff5dElocDelta {
    evaluate_file_diff_5d_eloc_with_syntax(old_content, new_content, LanguageSyntax::Generic)
}

/// Evaluates file-level 5D ELOC differential delta using a resolved `LanguageSyntax`.
fn evaluate_file_diff_5d_eloc_with_syntax(
    old_content: &str,
    new_content: &str,
    syntax: LanguageSyntax,
) -> Diff5dElocDelta {
    if old_content == new_content {
        return assemble_diff_delta(DiffDeltaCounters::default());
    }
    let old_lines = split_lines(old_content);
    let new_lines = split_lines(new_content);
    let mut old_kinds = Vec::with_capacity(old_lines.len());
    let mut new_kinds = Vec::with_capacity(new_lines.len());
    classify_file_lines_into(&old_lines, syntax, &mut old_kinds);
    classify_file_lines_into(&new_lines, syntax, &mut new_kinds);

    let (old_changed, new_changed) = DiffEngine::new().compute_change_flags_with_lines(
        old_content,
        new_content,
        &old_lines,
        &new_lines,
    );

    let mut counters = DiffDeltaCounters::default();

    for (changed, kind) in new_changed.iter().zip(new_kinds.iter()) {
        if !*changed {
            continue;
        }
        counters.physical_lines_added += 1;
        match kind {
            LineSemanticKind::Blank => counters.blank_lines_added += 1,
            LineSemanticKind::Comment => counters.comment_lines_added += 1,
            LineSemanticKind::DocComment => {
                counters.comment_lines_added += 1;
                counters.doc_comment_lines_added += 1;
            }
            LineSemanticKind::Trampoline => counters.trampoline_lines_added += 1,
            LineSemanticKind::Substantive => {
                counters.raw_substantive_lines_added += 1;
                counters.effective_lines_added += 1.0;
            }
        }
    }

    for (changed, kind) in old_changed.iter().zip(old_kinds.iter()) {
        if !*changed {
            continue;
        }
        counters.physical_lines_deleted += 1;
        match kind {
            LineSemanticKind::Substantive => {
                counters.effective_lines_deleted += 1.0;
                counters.executable_lines_deleted += 1;
            }
            LineSemanticKind::Trampoline => counters.executable_lines_deleted += 1,
            LineSemanticKind::Blank | LineSemanticKind::Comment | LineSemanticKind::DocComment => {}
        }
    }

    moves::apply_move_conservation(
        (old_content, new_content),
        ((&old_kinds, &old_changed), (&new_kinds, &new_changed)),
        &mut counters,
    );

    assemble_diff_delta(counters)
}

/// Evaluates 5D ELOC delta over slices of added and deleted lines.
pub fn evaluate_diff_5d_eloc<'a>(
    added_lines: impl IntoIterator<Item = &'a str>,
    deleted_lines: impl IntoIterator<Item = &'a str>,
) -> Diff5dElocDelta {
    let mut counters = DiffDeltaCounters::default();
    let mut add_state = CommentBlockState::default();

    for line in added_lines {
        counters.physical_lines_added += 1;
        let semantic_kind = classify_line_with_state(line, &mut add_state);
        match semantic_kind {
            LineSemanticKind::Blank => counters.blank_lines_added += 1,
            LineSemanticKind::Comment => counters.comment_lines_added += 1,
            LineSemanticKind::DocComment => {
                counters.comment_lines_added += 1;
                counters.doc_comment_lines_added += 1;
            }
            LineSemanticKind::Trampoline => counters.trampoline_lines_added += 1,
            LineSemanticKind::Substantive => {
                counters.raw_substantive_lines_added += 1;
                counters.effective_lines_added += 1.0;
            }
        }
    }

    let mut del_state = CommentBlockState::default();
    for line in deleted_lines {
        counters.physical_lines_deleted += 1;
        let semantic_kind = classify_line_with_state(line, &mut del_state);
        match semantic_kind {
            LineSemanticKind::Substantive => {
                counters.effective_lines_deleted += 1.0;
                counters.executable_lines_deleted += 1;
            }
            LineSemanticKind::Trampoline => counters.executable_lines_deleted += 1,
            LineSemanticKind::Blank | LineSemanticKind::Comment | LineSemanticKind::DocComment => {}
        }
    }

    assemble_diff_delta(counters)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_comment_state_machine_tracks_multiline_and_pointers() {
        let mut state = CommentBlockState::default();
        assert_eq!(
            classify_line_with_state("*ptr = 42;", &mut state),
            LineSemanticKind::Substantive
        );
        assert_eq!(
            classify_line_with_state("-- SQL style comment", &mut state),
            LineSemanticKind::Comment
        );
        assert_eq!(
            classify_line_with_state("; ASM style comment", &mut state),
            LineSemanticKind::Comment
        );
        assert_eq!(
            classify_line_with_state("/* start block", &mut state),
            LineSemanticKind::Comment
        );
        assert!(state.in_block_comment);
        assert_eq!(
            classify_line_with_state("plain interior explanation without star", &mut state),
            LineSemanticKind::Comment
        );
        assert_eq!(
            classify_line_with_state("*/", &mut state),
            LineSemanticKind::Comment
        );
        assert!(!state.in_block_comment);
        assert_eq!(
            classify_line_with_state("let active = 1;", &mut state),
            LineSemanticKind::Substantive
        );
    }

    #[test]
    fn file_diff_delta_extracts_incremental_changes_only() {
        let mut old_lines: Vec<String> = (0..130)
            .map(|idx| format!("pub fn existing_{idx}() -> usize {{ {idx} }}"))
            .collect();
        let old_text = format!("{}\n", old_lines.join("\n"));
        old_lines[5] = "pub fn existing_5() -> usize { 999 }".to_string();
        let new_text = format!("{}\n", old_lines.join("\n"));

        let delta = evaluate_file_diff_5d_eloc(&old_text, &new_text);
        assert_eq!(delta.physical_lines_added, 1);
        assert_eq!(delta.physical_lines_deleted, 1);
        assert_eq!(delta.effective_lines_added, 1.0);
        assert_eq!(delta.effective_lines_deleted, 1.0);
        assert_eq!(delta.net_turnover_weighted, 1.8);
    }

    #[test]
    fn tspr_denominator_excludes_comments_and_blanks() {
        let source = "// hdr\n/// doc\nlet value = 42;\n";
        let metrics = evaluate_file_5d_eloc(source);
        assert_eq!(metrics.effective_lines_of_code, 1.0);
        assert!((metrics.substance_preservation_ratio - 1.0).abs() < 1e-6);
        assert!((metrics.substantive_line_ratio - (1.0 / 3.0)).abs() < 1e-6);
    }
}
