//! Module: fg-gate — Unified Single-Pass Lexical Source Masker & Feature Tape
//! File Path: crates/fg-gate/src/audit_engine/source_mask.rs
//! Architecture Role: Pure-Rust lexical state machine that blanks comments, string literals,
//!   Rust raw strings (`r#"..."#`), and templates into ASCII spaces while preserving exact byte
//!   and column offsets, plus computes a single-pass `LineFeatureTape`.
//! Dependencies & Triggers: Depends on `source_mask_syntax`, `source_mask_lex`, and `SourceLanguage`.
//! Responsibilities: Eliminate comment/string false positives across `audit_engine` and
//!   `taxis audit kernel` boundary scanners.
//! Exit Semantics & Design Rationale: Total and allocation-lean; never reorders or drops bytes.

use std::borrow::Cow;

use crate::audit_engine::rule_registry::SourceLanguage;

use super::source_mask_lex::mask_single_line;
use super::source_mask_syntax::{LexState, MaskSyntax};

#[cfg(test)]
#[path = "source_mask_tests.rs"]
mod tests;

/// Bitmask flag indicating a line is completely blank (ASCII spaces/tabs only).
pub const LINE_BLANK: u32 = 1 << 0;
/// Bitmask flag indicating a line contains only comments or literals (blank after masking).
pub const LINE_COMMENT_ONLY: u32 = 1 << 1;
/// Bitmask flag indicating a masked line contains `(`.
pub const LINE_HAS_CALL_PAREN: u32 = 1 << 2;
/// Bitmask flag indicating a masked line contains both `?` and `:`.
pub const LINE_HAS_TERNARY: u32 = 1 << 3;
/// Bitmask flag indicating a masked line contains `&&` or `||`.
pub const LINE_HAS_LOGICAL_OP: u32 = 1 << 4;
/// Bitmask flag indicating a masked line contains `{` or `}`.
pub const LINE_HAS_BRACE: u32 = 1 << 5;
/// Bitmask flag indicating a masked line contains `;`.
pub const LINE_HAS_SEMICOLON: u32 = 1 << 6;
/// Bitmask flag indicating a raw line contains non-ASCII bytes.
pub const LINE_HAS_NON_ASCII: u32 = 1 << 7;

/// Single-pass per-line feature flags and indentation widths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineFeatureTape {
    /// Bitmask flags (`LINE_BLANK`, `LINE_COMMENT_ONLY`, `LINE_HAS_CALL_PAREN`, `LINE_HAS_BRACE`, etc.).
    pub line_flags: Vec<u32>,
    /// Leading ASCII space/tab indentation count for each line.
    pub line_indents: Vec<u16>,
}

/// Raw and comment/literal-masked line views plus single-pass feature tape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskedSource<'a> {
    /// Raw source lines borrowed directly from the input slice with any trailing `\r` stripped.
    pub raw: Vec<&'a str>,
    /// Masked lines with comments, strings, raw strings, and templates replaced by ASCII spaces;
    /// lines without comments or literals borrow directly from the source slice.
    pub masked: Vec<Cow<'a, str>>,
    /// Per-line lexical feature flags and indentation widths.
    pub tape: LineFeatureTape,
    /// Total physical line count.
    pub lines: usize,
    /// Non-blank line count.
    pub non_blank_lines: usize,
}

impl<'a> MaskedSource<'a> {
    /// Returns `true` when 0-based line `line_idx` is blank or comment-only after masking.
    #[must_use]
    pub fn is_blank_or_comment(&self, line_idx: usize) -> bool {
        self.tape
            .line_flags
            .get(line_idx)
            .is_some_and(|flags| (*flags & (LINE_BLANK | LINE_COMMENT_ONLY)) != 0)
    }

    /// Returns `true` when 0-based line `line_idx` carries `flag`.
    #[must_use]
    pub fn has_flag(&self, line_idx: usize, flag: u32) -> bool {
        self.tape
            .line_flags
            .get(line_idx)
            .is_some_and(|flags| (*flags & flag) == flag)
    }

    /// Returns the masked line slice for 0-based `line_idx`, or `""` if out of bounds.
    #[must_use]
    pub fn masked_line(&self, line_idx: usize) -> &str {
        self.masked.get(line_idx).map_or("", Cow::as_ref)
    }

    /// Returns the raw line slice for 0-based `line_idx`, or `""` if out of bounds.
    #[must_use]
    pub fn raw_line(&self, line_idx: usize) -> &'a str {
        self.raw.get(line_idx).copied().unwrap_or("")
    }

    /// Counts non-blank, non-comment code lines using the precomputed feature tape.
    #[must_use]
    pub fn code_line_count(&self) -> usize {
        self.tape
            .line_flags
            .iter()
            .filter(|&&flags| (flags & (LINE_BLANK | LINE_COMMENT_ONLY)) == 0)
            .count()
    }
}

/// Masks comments, string literals, templates, and Rust raw strings into ASCII spaces.
#[must_use]
pub fn mask_source(source: &str, lang: SourceLanguage) -> MaskedSource<'_> {
    let syntax = MaskSyntax::for_language(lang);
    let line_cap = source.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let mut raw = Vec::with_capacity(line_cap);
    let mut masked = Vec::with_capacity(line_cap);
    let mut line_flags = Vec::with_capacity(line_cap);
    let mut line_indents = Vec::with_capacity(line_cap);
    let mut state = LexState::default();
    let mut non_blank_lines = 0usize;

    for segment in source.split('\n') {
        let clean_line = segment.strip_suffix('\r').unwrap_or(segment);
        let masked_line = mask_single_line(clean_line, &syntax, &mut state);
        let (flags, indent) = scan_line_features(clean_line, &masked_line);
        if (flags & LINE_BLANK) == 0 {
            non_blank_lines += 1;
        }
        raw.push(clean_line);
        masked.push(masked_line);
        line_flags.push(flags);
        line_indents.push(indent);
    }

    let lines = raw.len();
    MaskedSource {
        raw,
        masked,
        tape: LineFeatureTape {
            line_flags,
            line_indents,
        },
        lines,
        non_blank_lines,
    }
}

/// Computes a [`LineFeatureTape`] from parallel slices of raw and masked source lines.
#[must_use]
pub fn compute_line_feature_tape<R: AsRef<str>, M: AsRef<str>>(
    raw: &[R],
    masked: &[M],
) -> LineFeatureTape {
    let mut line_flags = Vec::with_capacity(raw.len());
    let mut line_indents = Vec::with_capacity(raw.len());
    for (idx, raw_line) in raw.iter().enumerate() {
        let masked_line = masked.get(idx).map_or("", AsRef::as_ref);
        let (flags, indent) = scan_line_features(raw_line.as_ref(), masked_line);
        line_flags.push(flags);
        line_indents.push(indent);
    }
    LineFeatureTape {
        line_flags,
        line_indents,
    }
}

fn scan_line_features(raw_line: &str, masked_line: &str) -> (u32, u16) {
    let raw_bytes = raw_line.as_bytes();
    let mut indent = 0usize;
    while indent < raw_bytes.len() && (raw_bytes[indent] == b' ' || raw_bytes[indent] == b'\t') {
        indent += 1;
    }
    let indent_u16 = u16::try_from(indent).unwrap_or(u16::MAX);
    if indent == raw_bytes.len() {
        return (LINE_BLANK, indent_u16);
    }
    let mut flags = 0u32;
    for &byte in &raw_bytes[indent..] {
        if byte >= 128 {
            flags |= LINE_HAS_NON_ASCII;
            break;
        }
    }
    let m_bytes = masked_line.as_bytes();
    let (mut has_code, mut has_q, mut has_colon) = (false, false, false);
    let mut cursor = indent.min(m_bytes.len());
    while cursor < m_bytes.len() {
        let byte = m_bytes[cursor];
        if byte > b' ' {
            has_code = true;
            match byte {
                b'(' => flags |= LINE_HAS_CALL_PAREN,
                b'{' | b'}' => flags |= LINE_HAS_BRACE,
                b';' => flags |= LINE_HAS_SEMICOLON,
                b'?' => has_q = true,
                b':' => has_colon = true,
                b'&' | b'|' if cursor + 1 < m_bytes.len() && m_bytes[cursor + 1] == byte => {
                    flags |= LINE_HAS_LOGICAL_OP;
                }
                _ => {}
            }
        }
        cursor += 1;
    }
    if !has_code {
        return (flags | LINE_COMMENT_ONLY, indent_u16);
    }
    if has_q && has_colon {
        flags |= LINE_HAS_TERNARY;
    }
    (flags, indent_u16)
}
