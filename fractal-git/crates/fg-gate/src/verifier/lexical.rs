//! Module: fg-gate — TKCV Lexical State & Multi-Line Rust Signature Parsers
//! File Path: crates/fg-gate/src/verifier/lexical.rs
//! Architecture Role: Tracks brace nesting stacks (skipping strings and trailing comments),
//!   `#[cfg(test)]` / `extern "..."` exemption scopes, and multi-line Rust fn parameter counts.
//! Dependencies & Triggers: Consumed exclusively by `verifier::KernelAstVerifier`.
//! Responsibilities: Pure zero-alloc-per-line scanning helpers.

/// Reports whether `trimmed` is a single-line or block-comment continuation line.
pub(super) fn is_comment_line(trimmed: &str) -> bool {
    trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*')
}

/// Reports whether `trimmed` begins a Rust or JS/TS loop construct.
pub(super) fn is_loop_header(trimmed: &str) -> bool {
    trimmed.starts_with("for ")
        || trimmed.starts_with("while ")
        || trimmed.starts_with("loop {")
        || trimmed.starts_with("loop{")
        || trimmed.contains(".for_each(")
        || trimmed.contains(".forEach(")
}

/// Tracks brace balance and active loop nesting stack during lexical scanning.
pub(super) struct LoopBraceState {
    loop_stack: Vec<isize>,
    brace_balance: isize,
    pending_loop: bool,
}

impl LoopBraceState {
    pub(super) fn new() -> Self {
        Self {
            loop_stack: Vec::with_capacity(8),
            brace_balance: 0,
            pending_loop: false,
        }
    }

    pub(super) fn in_loop(&self) -> bool {
        !self.loop_stack.is_empty()
    }

    pub(super) fn observe_line(&mut self, trimmed: &str, source_line: &str) {
        if is_loop_header(trimmed) {
            self.pending_loop = true;
        }
        let bytes = source_line.as_bytes();
        let mut idx = 0usize;
        let mut in_string = false;
        let mut in_char = false;
        let mut in_block_comment = false;
        let mut escaped = false;
        while idx < bytes.len() {
            let byte = bytes[idx];
            if in_block_comment {
                if byte == b'*' && bytes.get(idx + 1) == Some(&b'/') {
                    in_block_comment = false;
                    idx += 2;
                    continue;
                }
                idx += 1;
                continue;
            }
            if in_string {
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
                in_block_comment = true;
                idx += 2;
                continue;
            }
            if byte == b'"' {
                in_string = true;
            } else if byte == b'\'' {
                if bytes
                    .get(idx + 1..idx + 5)
                    .is_some_and(|w| w.contains(&b'\''))
                    || bytes.get(idx + 2) == Some(&b'\'')
                {
                    in_char = true;
                }
            } else if byte == b'{' {
                if self.pending_loop {
                    self.loop_stack.push(self.brace_balance);
                    self.pending_loop = false;
                }
                self.brace_balance += 1;
            } else if byte == b'}' {
                self.brace_balance -= 1;
                while self
                    .loop_stack
                    .last()
                    .is_some_and(|&entry| self.brace_balance <= entry)
                {
                    self.loop_stack.pop();
                }
            }
            idx += 1;
        }
    }
}

/// Tracks brace scope of inline `#[cfg(test)]` blocks so unit tests embedded in source modules
/// remain exempt from production loop-allocation gates without relaxing checks outside them.
#[derive(Default)]
pub(crate) struct CfgTestBlockState {
    pending_item: bool,
    brace_depth: usize,
}

impl CfgTestBlockState {
    pub(crate) fn observe_line(&mut self, trimmed: &str) -> bool {
        if self.brace_depth > 0 {
            self.apply_braces(trimmed);
            return true;
        }
        if is_cfg_test_attribute(trimmed) {
            self.pending_item = true;
            if trimmed.contains('{') {
                self.apply_braces(trimmed);
                self.pending_item = false;
            }
            return true;
        }
        if self.pending_item {
            if trimmed.contains('{') {
                self.apply_braces(trimmed);
                self.pending_item = false;
            } else if trimmed.ends_with(';') {
                self.pending_item = false;
            }
            return true;
        }
        false
    }

    fn apply_braces(&mut self, line: &str) {
        apply_braces_to_depth(&mut self.brace_depth, line);
    }
}

/// Tracks brace scope of foreign FFI `extern "..." { ... }` ABI blocks.
#[derive(Default)]
pub(super) struct ExternBlockState {
    brace_depth: usize,
}

impl ExternBlockState {
    pub(super) fn observe_line(&mut self, trimmed: &str) -> bool {
        if self.brace_depth > 0 {
            apply_braces_to_depth(&mut self.brace_depth, trimmed);
            return true;
        }
        let is_extern_block = (trimmed.starts_with("extern \"")
            || trimmed.starts_with("unsafe extern \""))
            && !trimmed.contains(" fn ")
            && trimmed.contains('{');
        if is_extern_block {
            apply_braces_to_depth(&mut self.brace_depth, trimmed);
            return true;
        }
        false
    }
}

fn apply_braces_to_depth(depth: &mut usize, line: &str) {
    let bytes = line.as_bytes();
    let mut idx = 0usize;
    let mut in_string = false;
    let mut in_char = false;
    let mut in_block_comment = false;
    let mut escaped = false;
    while idx < bytes.len() {
        let byte = bytes[idx];
        if in_block_comment {
            if byte == b'*' && bytes.get(idx + 1) == Some(&b'/') {
                in_block_comment = false;
                idx += 2;
                continue;
            }
            idx += 1;
            continue;
        }
        if in_string {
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
            in_block_comment = true;
            idx += 2;
            continue;
        }
        if byte == b'"' {
            in_string = true;
        } else if byte == b'\''
            && (bytes.get(idx + 2) == Some(&b'\'')
                || (bytes.get(idx + 1) == Some(&b'\\') && bytes.get(idx + 3) == Some(&b'\'')))
        {
            in_char = true;
        } else if byte == b'{' {
            *depth += 1;
        } else if byte == b'}' {
            *depth = depth.saturating_sub(1);
        }
        idx += 1;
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
    let count = split_params_respecting_brackets(params_str)
        .into_iter()
        .map(str::trim)
        .filter(|param| {
            !param.is_empty() && *param != "self" && *param != "&self" && *param != "&mut self"
        })
        .count();
    Some(count)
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

fn split_params_respecting_brackets(params_str: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut depth = 0usize;
    let mut start_idx = 0usize;

    for (char_idx, char_code) in params_str.char_indices() {
        match char_code {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                tokens.push(&params_str[start_idx..char_idx]);
                start_idx = char_idx + 1;
            }
            _ => {}
        }
    }

    if start_idx < params_str.len() {
        tokens.push(&params_str[start_idx..]);
    }

    tokens
}
