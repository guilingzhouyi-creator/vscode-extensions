//! Module: fg-gate — Lexical Mask Syntax Presets & State
//! File Path: crates/fg-gate/src/audit_engine/source_mask_syntax.rs
//! Architecture Role: Per-language comment, string, raw-string, and regex literal syntax tables.

use crate::audit_engine::rule_registry::SourceLanguage;

#[derive(Clone, Copy)]
pub(super) struct MaskSyntax {
    pub(super) line_comment: Option<&'static str>,
    pub(super) block_open: Option<&'static str>,
    pub(super) block_close: Option<&'static str>,
    pub(super) nested_blocks: bool,
    pub(super) single_quote: bool,
    pub(super) double_quote: bool,
    pub(super) char_literals: bool,
    pub(super) backtick_multiline: bool,
    pub(super) backtick_no_escape: bool,
    pub(super) regex_literals: bool,
    pub(super) raw_strings: bool,
    pub(super) triple_quotes: bool,
}

impl MaskSyntax {
    pub(super) const fn for_language(lang: SourceLanguage) -> Self {
        match lang {
            SourceLanguage::TypeScript => Self {
                line_comment: Some("//"),
                block_open: Some("/*"),
                block_close: Some("*/"),
                nested_blocks: false,
                single_quote: true,
                double_quote: true,
                char_literals: false,
                backtick_multiline: true,
                backtick_no_escape: false,
                regex_literals: true,
                raw_strings: false,
                triple_quotes: false,
            },
            SourceLanguage::Rust => Self {
                line_comment: Some("//"),
                block_open: Some("/*"),
                block_close: Some("*/"),
                nested_blocks: true,
                single_quote: false,
                double_quote: true,
                char_literals: true,
                backtick_multiline: false,
                backtick_no_escape: false,
                regex_literals: false,
                raw_strings: true,
                triple_quotes: false,
            },
            SourceLanguage::Go => Self {
                line_comment: Some("//"),
                block_open: Some("/*"),
                block_close: Some("*/"),
                nested_blocks: false,
                single_quote: false,
                double_quote: true,
                char_literals: true,
                backtick_multiline: true,
                backtick_no_escape: true,
                regex_literals: false,
                raw_strings: false,
                triple_quotes: false,
            },
            SourceLanguage::Python | SourceLanguage::GdScript => Self {
                line_comment: Some("#"),
                block_open: None,
                block_close: None,
                nested_blocks: false,
                single_quote: true,
                double_quote: true,
                char_literals: false,
                backtick_multiline: false,
                backtick_no_escape: false,
                regex_literals: false,
                raw_strings: false,
                triple_quotes: true,
            },
            SourceLanguage::Shell => Self {
                line_comment: Some("#"),
                block_open: Some("<#"),
                block_close: Some("#>"),
                nested_blocks: false,
                single_quote: true,
                double_quote: true,
                char_literals: false,
                backtick_multiline: false,
                backtick_no_escape: false,
                regex_literals: false,
                raw_strings: false,
                triple_quotes: false,
            },
            SourceLanguage::Other => Self {
                line_comment: Some("//"),
                block_open: Some("/*"),
                block_close: Some("*/"),
                nested_blocks: false,
                single_quote: true,
                double_quote: true,
                char_literals: false,
                backtick_multiline: false,
                backtick_no_escape: false,
                regex_literals: false,
                raw_strings: false,
                triple_quotes: false,
            },
        }
    }
}

#[derive(Default)]
pub(super) struct LexState {
    pub(super) block_depth: usize,
    pub(super) active_quote: u8,
    pub(super) triple_quote: u8,
    pub(super) raw_hashes: Option<usize>,
}
