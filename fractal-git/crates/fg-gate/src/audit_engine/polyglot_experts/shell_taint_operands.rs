//! Module: fg-gate — Recursive Delete Sink & Operand Extraction Helpers
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/shell_taint_operands.rs
//! Architecture Role: Extracts recursive deletion target operands from POSIX shell, PowerShell,
//!   Rust `fs::remove_dir_all`, Python `shutil.rmtree`, and JS/TS `fs.rmSync`/`rimraf`.

/// Extracts the target path operand from a recursive delete call on `trimmed`, if present.
pub(super) fn extract_destructive_operand<'a>(
    trimmed: &'a str,
    window: &[&'a str],
) -> Option<&'a str> {
    if let Some(arg) = extract_shell_rm_operand(trimmed) {
        return Some(arg);
    }
    if let Some(arg) = extract_ps_remove_operand(trimmed) {
        return Some(arg);
    }
    if let Some(arg) = extract_call_first_arg(trimmed, "remove_dir_all(") {
        return Some(arg);
    }
    if let Some(arg) = extract_call_first_arg(trimmed, "rmtree(") {
        return Some(arg);
    }
    extract_js_recursive_operand(trimmed, window)
}

fn extract_shell_rm_operand(trimmed: &str) -> Option<&str> {
    let tail = trimmed
        .split([';', '&', '|'])
        .map(str::trim)
        .find_map(strip_rm_invocation_prefix)?;
    let mut has_rec = false;
    let mut operand: Option<&str> = None;
    for tok in tail.split_whitespace() {
        if tok == "--recursive" || (tok.starts_with('-') && tok.contains(['r', 'R'])) {
            has_rec = true;
        } else if !tok.starts_with('-') && operand.is_none() {
            operand = Some(tok);
        }
    }
    has_rec.then_some(operand).flatten()
}

fn strip_rm_invocation_prefix(stmt: &str) -> Option<&str> {
    let mut rest = stmt.trim();
    loop {
        if let Some(after) = rest
            .strip_prefix("sudo ")
            .or_else(|| rest.strip_prefix("command "))
            .or_else(|| rest.strip_prefix("env "))
        {
            rest = after.trim_start();
            continue;
        }
        break;
    }
    for prefix in ["/bin/rm", "/usr/bin/rm", "rm"] {
        if let Some(after) = rest.strip_prefix(prefix) {
            if after.starts_with(|c: char| c.is_ascii_whitespace()) {
                return Some(after.trim_start());
            }
        }
    }
    None
}

fn extract_ps_remove_operand(trimmed: &str) -> Option<&str> {
    let is_ps_cmd = trimmed
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("remove-item"))
        || trimmed.starts_with("ri ")
        || trimmed.starts_with("del ")
        || trimmed.starts_with("rd ");
    if !is_ps_cmd || !contains_ascii_icase(trimmed, "-recurse") {
        return None;
    }
    let mut parts = trimmed.split_whitespace().skip(1);
    while let Some(tok) = parts.next() {
        if tok.eq_ignore_ascii_case("-Path") || tok.eq_ignore_ascii_case("-LiteralPath") {
            return parts.next();
        }
        if !tok.starts_with('-') {
            return Some(tok);
        }
    }
    None
}

fn extract_js_recursive_operand<'a>(trimmed: &'a str, window: &[&'a str]) -> Option<&'a str> {
    let arg = extract_call_first_arg(trimmed, "rmSync(")
        .or_else(|| extract_call_first_arg(trimmed, "fs.rm("))
        .or_else(|| extract_call_first_arg(trimmed, "rimraf("))
        .or_else(|| extract_call_first_arg(trimmed, "removeSync("))?;
    if trimmed.contains("rimraf(") || trimmed.contains("removeSync(") {
        return Some(arg);
    }
    let has_recursive = window
        .iter()
        .take(5)
        .any(|line| line.contains("recursive") && line.contains("true"));
    has_recursive.then_some(arg)
}

fn extract_call_first_arg<'a>(trimmed: &'a str, marker: &str) -> Option<&'a str> {
    let pos = trimmed.find(marker)?;
    let tail = &trimmed[pos + marker.len()..];
    let mut depth = 0usize;
    let mut end = tail.len();
    for (i, ch) in tail.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => {
                end = i;
                break;
            }
            ',' if depth == 0 => {
                end = i;
                break;
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let first = tail[..end].trim();
    (!first.is_empty()).then_some(first)
}

fn contains_ascii_icase(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|win| win.eq_ignore_ascii_case(n))
}
