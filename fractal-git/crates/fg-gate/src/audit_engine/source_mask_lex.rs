//! Module: fg-gate — Lexical Source Mask Line Scanner
//! File Path: crates/fg-gate/src/audit_engine/source_mask_lex.rs
//! Architecture Role: Pure-Rust byte/UTF-8 span scanner blanking comments, quotes, templates,
//!   regex literals, and Rust raw strings into ASCII spaces while preserving exact byte offsets.

use std::borrow::Cow;

use super::source_mask_literals::{
    is_regex_prefix, scan_raw_string_body, scan_regex_span, try_scan_char_literal,
    try_scan_rust_raw_string,
};
use super::source_mask_syntax::{LexState, MaskSyntax};

pub(super) fn mask_single_line<'a>(
    line: &'a str,
    syntax: &MaskSyntax,
    state: &mut LexState,
) -> Cow<'a, str> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut out: Option<String> = None;
    let mut last_copied = 0usize;
    let mut cursor = 0usize;

    while cursor < len {
        let Some(end_pos) = scan_next_span(line, bytes, cursor, syntax, state) else {
            cursor += 1;
            continue;
        };
        let buf = out.get_or_insert_with(|| String::with_capacity(len));
        if cursor > last_copied {
            buf.push_str(&line[last_copied..cursor]);
        }
        push_spaces(buf, end_pos.saturating_sub(cursor));
        last_copied = end_pos;
        cursor = end_pos;
    }

    match out {
        None => Cow::Borrowed(line),
        Some(mut buf) => {
            if last_copied < len {
                buf.push_str(&line[last_copied..]);
            }
            Cow::Owned(buf)
        }
    }
}

fn push_spaces(out: &mut String, count: usize) {
    const SPACES: &str = "                                                                ";
    let mut remaining = count;
    while remaining >= SPACES.len() {
        out.push_str(SPACES);
        remaining -= SPACES.len();
    }
    if remaining > 0 {
        out.push_str(&SPACES[..remaining]);
    }
}

fn scan_next_span(
    line: &str,
    bytes: &[u8],
    cursor: usize,
    syntax: &MaskSyntax,
    state: &mut LexState,
) -> Option<usize> {
    if state.block_depth > 0 {
        return Some(scan_block_continuation(bytes, cursor, syntax, state));
    }
    if state.triple_quote != 0 {
        return Some(scan_triple_quote_body(bytes, cursor, state));
    }
    if let Some(hashes) = state.raw_hashes {
        return Some(scan_raw_string_body(bytes, cursor, hashes, state));
    }
    if state.active_quote != 0 {
        let no_esc = state.active_quote == b'`' && syntax.backtick_no_escape;
        return Some(scan_quoted_body(
            bytes,
            cursor,
            state.active_quote,
            no_esc,
            state,
        ));
    }
    if bytes[cursor] >= 128 {
        return None;
    }
    if let Some(lc) = syntax.line_comment {
        if bytes[cursor..].starts_with(lc.as_bytes()) {
            return Some(bytes.len());
        }
    }
    if let Some(open) = syntax.block_open {
        if bytes[cursor..].starts_with(open.as_bytes()) {
            state.block_depth = 1;
            return Some(scan_block_continuation(
                bytes,
                cursor + open.len(),
                syntax,
                state,
            ));
        }
    }
    scan_literal_opener(line, bytes, cursor, syntax, state)
}

fn scan_literal_opener(
    line: &str,
    bytes: &[u8],
    cursor: usize,
    syntax: &MaskSyntax,
    state: &mut LexState,
) -> Option<usize> {
    let ch = bytes[cursor];
    if syntax.raw_strings && (ch == b'r' || ch == b'b' || ch == b'c') {
        if let Some(end) = try_scan_rust_raw_string(bytes, cursor, state) {
            return Some(end);
        }
    }
    if syntax.triple_quotes
        && (ch == b'"' || ch == b'\'')
        && cursor + 2 < bytes.len()
        && bytes[cursor + 1] == ch
        && bytes[cursor + 2] == ch
    {
        state.triple_quote = ch;
        return Some(scan_triple_quote_body(bytes, cursor + 3, state));
    }
    if (ch == b'"' && syntax.double_quote)
        || (ch == b'\'' && syntax.single_quote)
        || (ch == b'`' && syntax.backtick_multiline)
    {
        state.active_quote = ch;
        let no_esc = ch == b'`' && syntax.backtick_no_escape;
        return Some(scan_quoted_body(bytes, cursor + 1, ch, no_esc, state));
    }
    if ch == b'\'' && syntax.char_literals {
        return try_scan_char_literal(line, bytes, cursor);
    }
    if ch == b'/' && syntax.regex_literals && is_regex_prefix(bytes, cursor) {
        return Some(scan_regex_span(bytes, cursor));
    }
    None
}

fn scan_block_continuation(
    bytes: &[u8],
    start: usize,
    syntax: &MaskSyntax,
    state: &mut LexState,
) -> usize {
    let close = syntax.block_close.unwrap_or("*/").as_bytes();
    let open = syntax.block_open.unwrap_or("/*").as_bytes();
    let mut pos = start;
    while pos < bytes.len() {
        if syntax.nested_blocks && bytes[pos..].starts_with(open) {
            state.block_depth += 1;
            pos += open.len();
        } else if bytes[pos..].starts_with(close) {
            state.block_depth = state.block_depth.saturating_sub(1);
            pos += close.len();
            if state.block_depth == 0 {
                return pos;
            }
        } else {
            pos += 1;
        }
    }
    bytes.len()
}

fn scan_quoted_body(
    bytes: &[u8],
    start: usize,
    quote: u8,
    no_escape: bool,
    state: &mut LexState,
) -> usize {
    let mut pos = start;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if !no_escape && byte == b'\\' {
            pos += 2;
            continue;
        }
        if byte == quote {
            state.active_quote = 0;
            return pos + 1;
        }
        pos += 1;
    }
    if quote != b'`' {
        state.active_quote = 0;
    }
    bytes.len()
}

fn scan_triple_quote_body(bytes: &[u8], start: usize, state: &mut LexState) -> usize {
    let q = state.triple_quote;
    let mut pos = start;
    while pos < bytes.len() {
        if bytes[pos] == b'\\' {
            pos += 2;
            continue;
        }
        if pos + 2 < bytes.len() && bytes[pos] == q && bytes[pos + 1] == q && bytes[pos + 2] == q {
            state.triple_quote = 0;
            return pos + 3;
        }
        pos += 1;
    }
    bytes.len()
}
