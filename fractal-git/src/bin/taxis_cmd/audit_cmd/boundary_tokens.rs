//! Module: taxis_cmd::audit_cmd::boundary_tokens — Token Matchers & Diagnostic Formatters
//! File Path: src/bin/taxis_cmd/audit_cmd/boundary_tokens.rs
//! Architecture Role: Word/token boundary predicates and cold-path violation pushers for the
//!   pure-Rust boundary scanner.

pub(super) fn has_standalone_ascii_term(
    text: &str,
    term: &str,
    allow_trailing_digits: bool,
) -> bool {
    let lower_text = text.to_ascii_lowercase();
    let lower_term = term.to_ascii_lowercase();
    let bytes = lower_text.as_bytes();
    let t_bytes = lower_term.as_bytes();
    let mut start = 0usize;
    while let Some(offset) = lower_text[start..].find(&lower_term) {
        let idx = start + offset;
        let prev_ok = idx == 0 || !is_ident_sep_char(bytes[idx - 1]);
        let mut after = idx + t_bytes.len();
        if allow_trailing_digits {
            while after < bytes.len() && bytes[after].is_ascii_digit() {
                after += 1;
            }
        }
        let next_ok = after >= bytes.len() || !is_ident_sep_char(bytes[after]);
        if prev_ok && next_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

#[inline]
fn is_ident_sep_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

pub(super) fn has_method_call(line: &str, needle: &str) -> bool {
    let mut start = 0usize;
    while let Some(pos) = line[start..].find(needle) {
        let abs = start + pos + needle.len();
        let rest = line[abs..].trim_start();
        if rest.starts_with('(') {
            return true;
        }
        start = start + pos + 1;
    }
    false
}

pub(super) fn contains_macro_call(line: &str, needle: &str) -> bool {
    let bytes = line.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = line[start..].find(needle) {
        let abs = start + pos;
        let prev_ok =
            abs == 0 || !(bytes[abs - 1].is_ascii_alphanumeric() || bytes[abs - 1] == b'_');
        let rest = line[abs + needle.len()..].trim_start();
        if prev_ok && rest.starts_with('(') {
            return true;
        }
        start = abs + 1;
    }
    false
}

pub(super) fn contains_keyword(line: &str, kw: &str) -> bool {
    contains_word_token(line, kw)
}

pub(super) fn contains_word_token(line: &str, token: &str) -> bool {
    let bytes = line.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = line[start..].find(token) {
        let abs = start + pos;
        let prev_ok =
            abs == 0 || !(bytes[abs - 1].is_ascii_alphanumeric() || bytes[abs - 1] == b'_');
        let end = abs + token.len();
        let next_ok =
            end >= bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if prev_ok && next_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

pub(super) fn contains_word_pair(line: &str, kw: &str, brace: char) -> bool {
    let mut start = 0usize;
    let bytes = line.as_bytes();
    while let Some(pos) = line[start..].find(kw) {
        let abs = start + pos;
        let prev_ok =
            abs == 0 || !(bytes[abs - 1].is_ascii_alphanumeric() || bytes[abs - 1] == b'_');
        let end = abs + kw.len();
        if prev_ok {
            let after = &line[end..];
            if after.trim_start().starts_with(brace) {
                return true;
            }
        }
        start = abs + 1;
    }
    false
}

#[cold]
pub(super) fn push_boundary_violation(
    violations: &mut Vec<String>,
    prefix: &str,
    rel: &str,
    line_num: usize,
) {
    violations.push(format!("{prefix} at {rel}:{line_num}"));
}

#[cold]
pub(super) fn push_pub_doc_violation(
    violations: &mut Vec<String>,
    rel: &str,
    line_num: usize,
    trimmed: &str,
) {
    violations.push(format!(
        "CMT-DOC-001: Missing Rustdoc (///) at {rel}:{line_num}: {trimmed}"
    ));
}

#[cold]
pub(super) fn push_vague_ident_violation(
    violations: &mut Vec<String>,
    ident: &str,
    rel: &str,
    line_num: usize,
) {
    violations.push(format!(
        "NAM-VAG-001: Vague identifier '{ident}' at {rel}:{line_num}"
    ));
}

#[cold]
pub(super) fn push_jargon_violation(
    violations: &mut Vec<String>,
    rel: &str,
    line_num: usize,
    trimmed: &str,
) {
    violations.push(format!(
        "CMT-TRM-001: Forbidden comment term at {rel}:{line_num}: {trimmed}"
    ));
}
