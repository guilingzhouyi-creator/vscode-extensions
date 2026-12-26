//! Module: taxis_cmd::audit_cmd::boundary_state — Raw-String & Inline-Test State Trackers
//! File Path: src/bin/taxis_cmd/audit_cmd/boundary_state.rs
//! Architecture Role: Tracks multi-line raw string literals (`r#"..."#`) and inline
//!   `#[cfg(test)] mod ... { ... }` regions while scanning production Rust sources.

#[derive(Default)]
pub(super) struct FileScanState {
    pub(super) in_loop_block: bool,
    pub(super) loop_brace_depth: isize,
    pub(super) pending_test_attr: bool,
    pub(super) in_test_module: bool,
    pub(super) test_depth: isize,
    pub(super) has_pending_doc: bool,
    pub(super) raw_hashes: Option<usize>,
    pub(super) safety_proof_pending: bool,
}

pub(super) fn brace_delta(line: &str) -> isize {
    let mut opens = 0isize;
    let mut closes = 0isize;
    for byte in line.bytes() {
        if byte == b'{' {
            opens += 1;
        } else if byte == b'}' {
            closes += 1;
        }
    }
    opens - closes
}

pub(super) fn advance_raw_string_state(trimmed: &str, raw_hashes: &mut Option<usize>) -> bool {
    if let Some(hashes) = *raw_hashes {
        if matches_raw_close(trimmed, hashes) {
            *raw_hashes = None;
        }
        return true;
    }
    if trimmed.starts_with("//") {
        return false;
    }
    if let Some((hashes, after_open)) = find_raw_open(trimmed) {
        if !matches_raw_close(after_open, hashes) {
            *raw_hashes = Some(hashes);
        }
    }
    false
}

fn find_raw_open(trimmed: &str) -> Option<(usize, &str)> {
    let bytes = trimmed.as_bytes();
    let mut pos = 0usize;
    while pos + 2 < bytes.len() {
        if bytes[pos] == b'r'
            && bytes[pos + 1] == b'#'
            && (pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_')
        {
            let mut hashes = 0usize;
            while pos + 1 + hashes < bytes.len() && bytes[pos + 1 + hashes] == b'#' {
                hashes += 1;
            }
            if pos + 1 + hashes < bytes.len() && bytes[pos + 1 + hashes] == b'"' {
                return Some((hashes, &trimmed[pos + 2 + hashes..]));
            }
        }
        pos += 1;
    }
    None
}

fn matches_raw_close(text: &str, hashes: usize) -> bool {
    let bytes = text.as_bytes();
    let mut idx = 0usize;
    while idx + hashes < bytes.len() {
        if bytes[idx] == b'"' && bytes[idx + 1..=idx + hashes].iter().all(|b| *b == b'#') {
            return true;
        }
        idx += 1;
    }
    false
}

pub(super) fn advance_test_module_state(state: &mut FileScanState, trimmed: &str) {
    let cfg_test_attr = concat!("#[cfg(", "test)]");
    if state.in_test_module {
        state.test_depth += brace_delta(trimmed);
        if state.test_depth <= 0 {
            state.in_test_module = false;
            state.test_depth = 0;
        }
        return;
    }
    if trimmed.starts_with(cfg_test_attr) {
        state.pending_test_attr = true;
        return;
    }
    if !state.pending_test_attr || trimmed.starts_with("#[") {
        return;
    }
    state.pending_test_attr = false;
    let is_mod_open = contains_mod_open(trimmed);
    let is_fn = super::boundary_tokens::contains_keyword(trimmed, "fn");
    if is_mod_open || is_fn {
        state.in_test_module = true;
        state.test_depth = brace_delta(trimmed);
    }
}

fn contains_mod_open(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = line[start..].find("mod") {
        let abs = start + pos;
        let prev_ok =
            abs == 0 || !(bytes[abs - 1].is_ascii_alphanumeric() || bytes[abs - 1] == b'_');
        let after_kw = abs + 3;
        if prev_ok && after_kw < bytes.len() && bytes[after_kw].is_ascii_whitespace() {
            let rest = line[after_kw..].trim_start();
            let ident_len = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            if ident_len > 0 && rest[ident_len..].trim_start().starts_with('{') {
                return true;
            }
        }
        start = abs + 1;
    }
    false
}
