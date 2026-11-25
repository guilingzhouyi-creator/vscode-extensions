//! Module: fg-gate — Lexical Mask Literal Span Scanners
//! File Path: crates/fg-gate/src/audit_engine/source_mask_literals.rs
//! Architecture Role: Scans Rust raw strings (`r#"..."#`, `br#"..."#`, `cr#"..."#`), Rust/Go
//!   character literals, and JS/TS regular-expression literals for `source_mask_lex`.

use super::source_mask_syntax::LexState;

pub(super) fn try_scan_rust_raw_string(
    bytes: &[u8],
    cursor: usize,
    state: &mut LexState,
) -> Option<usize> {
    if cursor > 0 && (bytes[cursor - 1].is_ascii_alphanumeric() || bytes[cursor - 1] == b'_') {
        return None;
    }
    let r_pos = if (bytes[cursor] == b'b' || bytes[cursor] == b'c')
        && cursor + 1 < bytes.len()
        && bytes[cursor + 1] == b'r'
    {
        cursor + 1
    } else if bytes[cursor] == b'r' {
        cursor
    } else {
        return None;
    };
    let mut pos = r_pos + 1;
    let mut hashes = 0usize;
    while pos < bytes.len() && bytes[pos] == b'#' {
        hashes += 1;
        pos += 1;
    }
    if pos >= bytes.len() || bytes[pos] != b'"' {
        return None;
    }
    Some(scan_raw_string_body(bytes, pos + 1, hashes, state))
}

pub(super) fn scan_raw_string_body(
    bytes: &[u8],
    start: usize,
    hashes: usize,
    state: &mut LexState,
) -> usize {
    let mut pos = start;
    while pos + hashes < bytes.len() {
        if bytes[pos] == b'"' && bytes[pos + 1..=pos + hashes].iter().all(|&b| b == b'#') {
            state.raw_hashes = None;
            return pos + 1 + hashes;
        }
        pos += 1;
    }
    state.raw_hashes = Some(hashes);
    bytes.len()
}

pub(super) fn try_scan_char_literal(line: &str, bytes: &[u8], cursor: usize) -> Option<usize> {
    let after_tick = cursor + 1;
    if after_tick >= bytes.len() {
        return None;
    }
    if bytes[after_tick] == b'\\' {
        let mut pos = after_tick + 2;
        let limit = (after_tick + 12).min(bytes.len());
        while pos < limit {
            if bytes[pos] == b'\'' {
                return Some(pos + 1);
            }
            pos += 1;
        }
        return None;
    }
    let ch = line[after_tick..].chars().next()?;
    if ch == '\'' {
        return None;
    }
    let end = after_tick + ch.len_utf8();
    (end < bytes.len() && bytes[end] == b'\'').then_some(end + 1)
}

pub(super) fn is_regex_prefix(bytes: &[u8], cursor: usize) -> bool {
    let mut back = cursor;
    while back > 0 {
        back -= 1;
        let byte = bytes[back];
        if byte == b' ' || byte == b'\t' {
            continue;
        }
        return matches!(
            byte,
            b'(' | b'['
                | b'{'
                | b','
                | b'='
                | b':'
                | b'!'
                | b'&'
                | b'|'
                | b'?'
                | b';'
                | b'+'
                | b'-'
                | b'*'
                | b'%'
                | b'<'
                | b'>'
        );
    }
    true
}

pub(super) fn scan_regex_span(bytes: &[u8], start: usize) -> usize {
    let mut pos = start + 1;
    let mut in_class = false;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if byte == b'\\' {
            pos += 2;
            continue;
        }
        if byte == b'[' {
            in_class = true;
        } else if byte == b']' {
            in_class = false;
        } else if byte == b'/' && !in_class {
            pos += 1;
            while pos < bytes.len() && bytes[pos].is_ascii_alphabetic() {
                pos += 1;
            }
            return pos;
        }
        pos += 1;
    }
    bytes.len()
}
