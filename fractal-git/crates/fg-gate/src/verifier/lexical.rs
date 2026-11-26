//! Module: fg-gate — TKCV Lexical State & Multi-Line Rust Signature Parsers
//! File Path: crates/fg-gate/src/verifier/lexical.rs
//! Architecture Role: Tracks brace nesting stacks (skipping strings and trailing comments),
//!   `#[cfg(test)]` / `extern "..."` exemption scopes, and multi-line Rust fn parameter counts.
//! Dependencies & Triggers: Consumed exclusively by `verifier::KernelAstVerifier`.
//! Responsibilities: Pure zero-alloc-per-line scanning helpers.

/// Reports whether `trimmed` begins a Rust or JS/TS loop construct.
pub(super) fn is_loop_header(trimmed: &str) -> bool {
    trimmed.starts_with("for ")
        || trimmed.starts_with("while ")
        || trimmed.starts_with("loop {")
        || trimmed.starts_with("loop{")
        || trimmed.contains(".for_each(")
        || trimmed.contains(".forEach(")
}

/// Cross-line lexical brace scanner that skips `//` comments, nested `/* ... */` block
/// comments, Rust raw strings (`r"..."`, `r#"..."#`), string literals, and character literals.
#[derive(Default)]
pub(super) struct BraceScanState {
    block_comment_depth: usize,
    raw_string_hashes: Option<usize>,
}

impl BraceScanState {
    pub(super) const fn in_block_comment(&self) -> bool {
        self.block_comment_depth > 0
    }

    pub(super) const fn in_raw_string(&self) -> bool {
        self.raw_string_hashes.is_some()
    }

    /// Scans `line` for code-level braces while updating cross-line block comment and raw-string
    /// state. Returns `true` when `line` contains any non-whitespace token outside comments.
    pub(super) fn scan_braces<F: FnMut(u8)>(&mut self, line: &str, mut on_brace: F) -> bool {
        let bytes = line.as_bytes();
        let mut idx = 0usize;
        let mut in_string = false;
        let mut in_char = false;
        let mut escaped = false;
        let mut has_code = false;
        while idx < bytes.len() {
            let byte = bytes[idx];
            if self.block_comment_depth > 0 {
                if byte == b'/' && bytes.get(idx + 1) == Some(&b'*') {
                    self.block_comment_depth += 1;
                    idx += 2;
                    continue;
                }
                if byte == b'*' && bytes.get(idx + 1) == Some(&b'/') {
                    self.block_comment_depth -= 1;
                    idx += 2;
                    continue;
                }
                idx += 1;
                continue;
            }
            if let Some(hashes) = self.raw_string_hashes {
                has_code = true;
                if byte == b'"' && raw_string_closes_at(bytes, idx, hashes) {
                    self.raw_string_hashes = None;
                    idx += 1 + hashes;
                    continue;
                }
                idx += 1;
                continue;
            }
            if in_string {
                has_code = true;
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    in_string = false;
                }
                idx += 1;
                continue;
            }
            if in_char {
                has_code = true;
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'\'' {
                    in_char = false;
                }
                idx += 1;
                continue;
            }
            if byte == b'/' && bytes.get(idx + 1) == Some(&b'/') {
                break;
            }
            if byte == b'/' && bytes.get(idx + 1) == Some(&b'*') {
                self.block_comment_depth = 1;
                idx += 2;
                continue;
            }
            if !byte.is_ascii_whitespace() {
                has_code = true;
            }
            if byte == b'r' {
                if let Some((hashes, next_idx)) = try_start_raw_string(bytes, idx) {
                    self.raw_string_hashes = Some(hashes);
                    idx = next_idx;
                    continue;
                }
            }
            if byte == b'"' {
                in_string = true;
            } else if byte == b'\'' && is_char_literal_start(bytes, idx) {
                in_char = true;
            } else if byte == b'{' || byte == b'}' {
                on_brace(byte);
            }
            idx += 1;
        }
        has_code
    }
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn try_start_raw_string(bytes: &[u8], idx: usize) -> Option<(usize, usize)> {
    let valid_prefix = idx == 0
        || !is_ident_byte(bytes[idx - 1])
        || ((bytes[idx - 1] == b'b' || bytes[idx - 1] == b'c')
            && (idx == 1 || !is_ident_byte(bytes[idx - 2])));
    if !valid_prefix {
        return None;
    }
    let mut scan = idx + 1;
    while bytes.get(scan) == Some(&b'#') {
        scan += 1;
    }
    if bytes.get(scan) == Some(&b'"') {
        Some((scan - (idx + 1), scan + 1))
    } else {
        None
    }
}

fn raw_string_closes_at(bytes: &[u8], quote_idx: usize, hashes: usize) -> bool {
    let end = quote_idx.saturating_add(1).saturating_add(hashes);
    bytes
        .get(quote_idx + 1..end)
        .is_some_and(|tail| tail.iter().all(|&b| b == b'#'))
}

fn is_char_literal_start(bytes: &[u8], idx: usize) -> bool {
    if bytes.get(idx + 1) != Some(&b'\\')
        && bytes.get(idx + 1) != Some(&b'\'')
        && bytes.get(idx + 2) == Some(&b'\'')
    {
        return true;
    }
    if bytes.get(idx + 1) == Some(&b'\\') {
        let start = (idx + 3).min(bytes.len());
        let max_offset = if bytes.get(idx + 2) == Some(&b'u') {
            12
        } else {
            6
        };
        let end = (idx + max_offset).min(bytes.len());
        return bytes[start..end].contains(&b'\'');
    }
    false
}

/// Tracks brace balance and active loop nesting stack during lexical scanning.
pub(super) struct LoopBraceState {
    loop_stack: Vec<isize>,
    brace_balance: isize,
    pending_loop: bool,
    scanner: BraceScanState,
}

impl LoopBraceState {
    pub(super) fn new() -> Self {
        Self {
            loop_stack: Vec::with_capacity(8),
            brace_balance: 0,
            pending_loop: false,
            scanner: BraceScanState::default(),
        }
    }

    pub(super) fn in_loop(&self) -> bool {
        !self.loop_stack.is_empty()
    }

    pub(super) fn observe_line(&mut self, trimmed: &str, source_line: &str) {
        if !self.scanner.in_block_comment()
            && !self.scanner.in_raw_string()
            && is_loop_header(trimmed)
        {
            self.pending_loop = true;
        }
        let loop_stack = &mut self.loop_stack;
        let brace_balance = &mut self.brace_balance;
        let pending_loop = &mut self.pending_loop;
        self.scanner.scan_braces(source_line, |brace| {
            if brace == b'{' {
                if *pending_loop {
                    loop_stack.push(*brace_balance);
                    *pending_loop = false;
                }
                *brace_balance += 1;
            } else {
                *brace_balance -= 1;
                while loop_stack
                    .last()
                    .is_some_and(|&entry| *brace_balance <= entry)
                {
                    loop_stack.pop();
                }
            }
        });
    }
}

/// Tracks brace scope of inline `#[cfg(test)]` blocks so unit tests embedded in source modules
/// remain exempt from production loop-allocation gates without relaxing checks outside them.
#[derive(Default)]
pub(crate) struct CfgTestBlockState {
    pending_item: bool,
    brace_depth: usize,
    scanner: BraceScanState,
}

impl CfgTestBlockState {
    pub(crate) fn observe_line(&mut self, trimmed: &str) -> bool {
        let was_in_comment = self.scanner.in_block_comment();
        let was_in_raw = self.scanner.in_raw_string();
        if self.brace_depth > 0 {
            self.apply_braces(trimmed);
            return true;
        }
        if self.pending_item {
            let mut saw_brace = false;
            let depth = &mut self.brace_depth;
            let has_code = self.scanner.scan_braces(trimmed, |brace| {
                saw_brace = true;
                if brace == b'{' {
                    *depth += 1;
                } else {
                    *depth = depth.saturating_sub(1);
                }
            });
            if saw_brace || (has_code && !was_in_comment && !was_in_raw && trimmed.ends_with(';')) {
                self.pending_item = false;
            }
            return true;
        }
        if !was_in_comment && !was_in_raw && is_cfg_test_attribute(trimmed) {
            self.pending_item = true;
            let mut saw_brace = false;
            let depth = &mut self.brace_depth;
            self.scanner.scan_braces(trimmed, |brace| {
                saw_brace = true;
                if brace == b'{' {
                    *depth += 1;
                } else {
                    *depth = depth.saturating_sub(1);
                }
            });
            if saw_brace {
                self.pending_item = false;
            }
            return true;
        }
        self.scanner.scan_braces(trimmed, |_| {});
        false
    }

    fn apply_braces(&mut self, line: &str) {
        let depth = &mut self.brace_depth;
        self.scanner.scan_braces(line, |brace| {
            if brace == b'{' {
                *depth += 1;
            } else {
                *depth = depth.saturating_sub(1);
            }
        });
    }
}

/// Tracks brace scope of foreign FFI `extern "..." { ... }` ABI blocks.
#[derive(Default)]
pub(super) struct ExternBlockState {
    brace_depth: usize,
    scanner: BraceScanState,
}

impl ExternBlockState {
    pub(super) fn observe_line(&mut self, trimmed: &str) -> bool {
        let was_in_comment = self.scanner.in_block_comment();
        let was_in_raw = self.scanner.in_raw_string();
        if self.brace_depth > 0 {
            self.apply_braces(trimmed);
            return true;
        }
        let is_extern_block = !was_in_comment
            && !was_in_raw
            && (trimmed.starts_with("extern \"") || trimmed.starts_with("unsafe extern \""))
            && !trimmed.contains(" fn ")
            && trimmed.contains('{');
        if is_extern_block {
            self.apply_braces(trimmed);
            return true;
        }
        self.scanner.scan_braces(trimmed, |_| {});
        false
    }

    fn apply_braces(&mut self, line: &str) {
        let depth = &mut self.brace_depth;
        self.scanner.scan_braces(line, |brace| {
            if brace == b'{' {
                *depth += 1;
            } else {
                *depth = depth.saturating_sub(1);
            }
        });
    }
}

fn is_cfg_test_attribute(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("#[cfg(") else {
        return false;
    };
    let inner = rest.trim();
    if inner.starts_with("test)") || inner.starts_with("test,") || inner.starts_with("test ") {
        return true;
    }
    if let Some(after_all) = inner.strip_prefix("all(") {
        return !contains_negated_test_cfg(after_all)
            && after_all
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|tok| tok == "test");
    }
    false
}

fn contains_negated_test_cfg(text: &str) -> bool {
    text.split(|c: char| c.is_ascii_whitespace())
        .any(|part| part.contains("not(test)") || part.contains("not("))
}

/// Reports whether `trimmed` begins a Rust fn signature (including visibility/async/unsafe/const).
pub(super) fn starts_rust_fn_decl(trimmed: &str) -> bool {
    let mut rest = trimmed;
    if let Some(after_pub) = rest.strip_prefix("pub") {
        let tail = after_pub.trim_start();
        if let Some(paren_tail) = tail.strip_prefix('(') {
            let Some(close) = paren_tail.find(')') else {
                return false;
            };
            rest = paren_tail[close + 1..].trim_start();
        } else if tail.len() < after_pub.len()
            || tail.starts_with("async ")
            || tail.starts_with("const ")
            || tail.starts_with("unsafe ")
            || tail.starts_with("fn ")
        {
            rest = tail;
        }
    }
    for kw in ["default ", "const ", "async ", "unsafe "] {
        if let Some(after) = rest.strip_prefix(kw) {
            rest = after.trim_start();
        }
    }
    rest.starts_with("fn ")
}

/// Counts non-`self` parameters in a single-line or accumulated multi-line Rust fn signature.
pub(super) fn count_effective_fn_parameters(sig_text: &str) -> Option<usize> {
    let trimmed = sig_text.trim();
    if !starts_rust_fn_decl(trimmed) {
        return None;
    }
    let after_fn = trimmed
        .find("fn ")
        .map_or(trimmed, |pos| &trimmed[pos + 3..]);
    let open_idx = find_fn_param_open_paren(after_fn)?;
    let sig_tail = &after_fn[open_idx + 1..];
    let close_idx = find_matching_paren(sig_tail)?;
    let params_str = sig_tail[..close_idx].trim();
    if params_str.is_empty() {
        return Some(0);
    }
    Some(count_non_self_params(params_str))
}

fn find_fn_param_open_paren(after_fn: &str) -> Option<usize> {
    let mut angle_depth = 0usize;
    for (idx, ch) in after_fn.char_indices() {
        match ch {
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            '(' if angle_depth == 0 => return Some(idx),
            '{' if angle_depth == 0 => return None,
            _ => {}
        }
    }
    None
}

fn find_matching_paren(tail: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in tail.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(idx),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn is_non_self_param(raw: &str) -> bool {
    let param = raw.trim();
    !param.is_empty() && param != "self" && param != "&self" && param != "&mut self"
}

fn count_non_self_params(params_str: &str) -> usize {
    let mut count = 0usize;
    let mut depth = 0usize;
    let mut start_idx = 0usize;

    for (char_idx, char_code) in params_str.char_indices() {
        match char_code {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                if is_non_self_param(&params_str[start_idx..char_idx]) {
                    count += 1;
                }
                start_idx = char_idx + 1;
            }
            _ => {}
        }
    }

    if start_idx < params_str.len() && is_non_self_param(&params_str[start_idx..]) {
        count += 1;
    }

    count
}
