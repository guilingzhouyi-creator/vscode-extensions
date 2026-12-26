//! Module: fg-gate — Lexical Provenance Taint Analyzer for Destructive Deletes
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/shell_taint.rs
//! Architecture Role: Tracks single-pass variable assignments and loop aliases across PowerShell,
//!   POSIX shell, JavaScript/TypeScript, Python, and Rust to intercept direct root deletions and
//!   multi-hop tainted operands (`GUARD-DESTR-001`) plus PowerShell read-only var shadowing
//!   (`GUARD-VAR-001`).
//! Dependencies & Triggers: Ported from `auto-refactor/src/analyzers/shell-safety-taint.ts`.
//! Responsibilities: Zero-loop-allocation provenance resolution bounded at `TAINT_VISIT_LIMIT = 64`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use fg_core::simd::FatTeddyPrefilter;

use super::shell_taint_operands::extract_destructive_operand;

const TAINT_VISIT_LIMIT: usize = 64;

static SINK_TEDDY: OnceLock<Option<FatTeddyPrefilter>> = OnceLock::new();

const SINK_TEDDY_PREFIXES: [&[u8]; 9] = [
    b"rm", b"re", b"fs", b"ri", b"de", b"rd", b"Re", b"RE", b"rE",
];

fn sink_teddy() -> Option<&'static FatTeddyPrefilter> {
    SINK_TEDDY
        .get_or_init(|| FatTeddyPrefilter::build(&SINK_TEDDY_PREFIXES))
        .as_ref()
}

const PS_READONLY_VARS: [&str; 11] = [
    "$home",
    "$pshome",
    "$pid",
    "$host",
    "$error",
    "$executioncontext",
    "$shellid",
    "$psversiontable",
    "$iswindows",
    "$islinux",
    "$ismacos",
];

/// Scans `source` lines cleanly for destructive tainted deletions and PS automatic var shadowing.
#[must_use]
pub fn scan_destructive_taint<'a>(
    rel_path: &str,
    source: &'a str,
) -> Vec<(usize, &'static str, &'static str)> {
    let is_ps1 =
        rel_path.ends_with(".ps1") || rel_path.ends_with(".psm1") || rel_path.ends_with(".psd1");
    if !is_ps1 && !has_destructive_sink_marker(source) {
        return Vec::new();
    }
    let is_rs = rel_path.ends_with(".rs");
    let mut cfg_test = crate::verifier::CfgTestBlockState::default();
    let mut findings = Vec::new();
    let mut bindings: BTreeMap<&'a str, &'a str> = BTreeMap::new();
    let lines: Vec<&'a str> = source.split('\n').collect();

    for (idx, raw_line) in lines.iter().enumerate() {
        let trimmed = raw_line.strip_suffix('\r').unwrap_or(raw_line).trim();
        if is_rs && cfg_test.observe_line(trimmed) {
            continue;
        }
        if is_non_statement(trimmed) {
            continue;
        }
        if let Some((lhs, rhs)) = capture_assignment(trimmed) {
            if is_ps1 && is_ps_readonly_var(lhs) {
                findings.push((
                    idx + 1,
                    "GUARD-VAR-001",
                    "PowerShell binding shadows a read-only automatic variable",
                ));
            }
            bindings.insert(strip_var_sigil(lhs), rhs);
            continue;
        }
        if let Some((loop_var, iter_expr)) = capture_loop_binding(trimmed) {
            bindings.insert(strip_var_sigil(loop_var), iter_expr);
        }
        if let Some(operand) = extract_destructive_operand(trimmed, &lines[idx..]) {
            if is_tainted_operand(operand, &bindings) {
                findings.push((
                    idx + 1,
                    "GUARD-DESTR-001",
                    "Recursive delete targets root/home or tainted provenance expression",
                ));
            }
        }
    }
    findings
}

fn has_destructive_sink_marker(source: &str) -> bool {
    let bytes = source.as_bytes();
    let Some(prefilter) = sink_teddy() else {
        return false;
    };
    let mut cursor = 0usize;
    while let Some((pos, _mask)) = prefilter.find_candidate(bytes, cursor) {
        if matches_sink_marker_at(&bytes[pos..]) {
            return true;
        }
        cursor = pos + 1;
    }
    false
}

fn matches_sink_marker_at(tail: &[u8]) -> bool {
    const LITERAL_SINKS: [&[u8]; 11] = [
        b"rm ",
        b"rm\t",
        b"remove_dir_all(",
        b"rmtree(",
        b"rmSync(",
        b"fs.rm(",
        b"rimraf(",
        b"removeSync(",
        b"ri ",
        b"del ",
        b"rd ",
    ];
    if LITERAL_SINKS.iter().any(|marker| tail.starts_with(marker)) {
        return true;
    }
    tail.len() >= 11 && tail[..11].eq_ignore_ascii_case(b"remove-item")
}

fn is_non_statement(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
        || trimmed.starts_with('\'')
        || trimmed.starts_with('"')
        || trimmed.starts_with('[')
        || trimmed.starts_with(',')
        || (trimmed.starts_with("const ") && trimmed.contains("concat!"))
}

fn is_ps_readonly_var(lhs: &str) -> bool {
    PS_READONLY_VARS
        .iter()
        .any(|var| lhs.eq_ignore_ascii_case(var))
}

fn strip_var_sigil(raw: &str) -> &str {
    let s = raw.trim();
    let s = s.strip_prefix('$').unwrap_or(s);
    s.trim_start_matches('&').trim()
}

fn capture_assignment(trimmed: &str) -> Option<(&str, &str)> {
    let body = trimmed
        .strip_prefix("const ")
        .or_else(|| trimmed.strip_prefix("let mut "))
        .or_else(|| trimmed.strip_prefix("let "))
        .or_else(|| trimmed.strip_prefix("var "))
        .or_else(|| trimmed.strip_prefix("export "))
        .unwrap_or(trimmed);
    let eq_idx = body.find('=')?;
    if eq_idx == 0 {
        return None;
    }
    let after = body.as_bytes().get(eq_idx + 1).copied().unwrap_or(0);
    let before = body.as_bytes()[eq_idx - 1];
    if after == b'=' || matches!(before, b'!' | b'<' | b'>' | b'=') {
        return None;
    }
    let lhs = body[..eq_idx].trim();
    if !is_simple_ident_or_sigil(lhs) {
        return None;
    }
    let rhs = body[eq_idx + 1..].trim().trim_end_matches(';').trim();
    (!rhs.is_empty()).then_some((lhs, rhs))
}

fn is_simple_ident_or_sigil(lhs: &str) -> bool {
    let s = lhs.strip_prefix('$').unwrap_or(lhs);
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn capture_loop_binding(trimmed: &str) -> Option<(&str, &str)> {
    if let Some(rest) = trimmed.strip_prefix("foreach") {
        let open = rest.find('(')?;
        let close = rest[open..].find(')')?;
        let inner = &rest[open + 1..open + close];
        let in_pos = inner.find(" in ")?;
        let var_name = inner[..in_pos].trim();
        let iter_expr = inner[in_pos + 4..].trim();
        return is_simple_ident_or_sigil(var_name).then_some((var_name, iter_expr));
    }
    let rest = trimmed.strip_prefix("for ")?;
    let in_pos = rest.find(" in ")?;
    let var_name = rest[..in_pos].trim();
    let tail = rest[in_pos + 4..].trim();
    let iter_expr = tail.split(['{', ';', ':']).next().unwrap_or(tail).trim();
    is_simple_ident_or_sigil(var_name).then_some((var_name, iter_expr))
}

fn is_tainted_operand<'a>(operand: &'a str, bindings: &BTreeMap<&'a str, &'a str>) -> bool {
    let cleaned = operand.trim_matches(['"', '\'', ';', ')']);
    if matches_forbidden_shape(cleaned) || contains_taint_source(cleaned) {
        return true;
    }
    let mut current_var = extract_ident_candidate(cleaned);
    let mut hops = 0usize;
    while let Some(var_key) = current_var {
        if hops >= TAINT_VISIT_LIMIT {
            return true;
        }
        hops += 1;
        let Some(&expr) = bindings.get(var_key) else {
            return false;
        };
        if matches_forbidden_shape(expr) || contains_taint_source(expr) {
            return true;
        }
        current_var = extract_next_chain_ident(expr, var_key);
    }
    false
}

fn matches_forbidden_shape(expr: &str) -> bool {
    let clean = expr.trim().trim_matches(|c| matches!(c, '"' | '\''));
    matches!(
        clean,
        "/" | "\\" | "." | ".." | "~" | "C:" | "C:\\" | "C:/" | "/*" | "$HOME" | "${HOME}"
    ) || clean == "$PSHOME"
        || clean == "$PROFILE"
        || clean.eq_ignore_ascii_case("$env:USERPROFILE")
        || clean.eq_ignore_ascii_case("%USERPROFILE%")
}

fn contains_taint_source(expr: &str) -> bool {
    const SOURCES: [&str; 9] = [
        "$HOME",
        "${HOME}",
        "$PSHOME",
        "$PROFILE",
        "$env:USERPROFILE",
        "%USERPROFILE%",
        "os.homedir(",
        "process.env.HOME",
        concat!("\"", "/\""),
    ];
    SOURCES.iter().any(|s| expr.contains(s)) || expr.contains("'/'")
}

fn extract_ident_candidate(raw: &str) -> Option<&str> {
    let s = strip_var_sigil(raw).trim_matches(|c| matches!(c, '(' | ')' | '{' | '}'));
    if is_simple_ident_or_sigil(s) {
        Some(s)
    } else {
        None
    }
}

fn extract_next_chain_ident<'a>(expr: &'a str, prev_var: &str) -> Option<&'a str> {
    for tok in expr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$') {
        let candidate = strip_var_sigil(tok);
        if !candidate.is_empty()
            && candidate != prev_var
            && (tok.starts_with('$') || !matches!(candidate, "Join" | "Path" | "path" | "join"))
            && is_simple_ident_or_sigil(candidate)
        {
            return Some(candidate);
        }
    }
    None
}
