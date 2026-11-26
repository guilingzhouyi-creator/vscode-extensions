//! Module: fg-gate — Rolling-Hash Duplicate Block Clone Detector
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/clones.rs
//! Architecture Role: Detects copy-pasted intra-file code blocks using a pure-Rust 32-bit FNV-1a
//!   rolling hash over comment/literal-masked meaningful lines, emitting `HYG-CLN-001` (`Warning`).
//! Dependencies & Triggers: Uses `crate::audit_engine::source_mask::mask_source` and
//!   `crate::audit_engine::rule_registry::{is_test_or_fixture_path, record_finding}`.
//! Responsibilities: Identify duplicate >= 6-line code blocks while skipping blank lines,
//!   comments, lone braces, import lines, and test/fixture paths.
//! Exit Semantics & Design Rationale: Verifies exact normalized line equality on hash hits so
//!   32-bit FNV-1a collisions never produce false-positive clone findings.

use std::collections::HashMap;

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{
    is_test_or_fixture_path, record_finding, AuditFinding, AuditSeverity, SourceLanguage,
};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};

/// Minimum consecutive meaningful lines required to report a duplicate block clone.
pub const MIN_CLONE_LINES: usize = 6;

const FNV_OFFSET_32: u32 = 0x811c_9dc5;
const FNV_PRIME_32: u32 = 0x0100_0193;
const MIN_WINDOW_CHARS: usize = 96;

enum WindowHits {
    One(usize),
    Many(Vec<usize>),
}

impl WindowHits {
    fn find_match<F: Fn(usize) -> bool>(&self, pred: F) -> Option<usize> {
        match self {
            Self::One(pos) => pred(*pos).then_some(*pos),
            Self::Many(positions) => positions.iter().copied().find(|&pos| pred(pos)),
        }
    }

    fn push(&mut self, pos: usize) {
        match self {
            Self::One(first) => {
                let existing = *first;
                let mut bucket = Vec::with_capacity(4);
                bucket.push(existing);
                bucket.push(pos);
                *self = Self::Many(bucket);
            }
            Self::Many(positions) => positions.push(pos),
        }
    }
}

struct MeaningfulLine<'a> {
    one_based_line: usize,
    masked_trimmed: &'a str,
    raw_trimmed: &'a str,
    hash: u32,
    non_ws_len: usize,
}

/// Scans `text` for intra-file duplicate blocks of at least [`MIN_CLONE_LINES`] meaningful lines.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if `HYG-CLN-001` registration fails.
pub fn detect_duplicate_blocks(
    rel_path: &str,
    text: &str,
    language: SourceLanguage,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    if is_test_or_fixture_path(rel_path) {
        return Ok(());
    }
    let masked = mask_source(text, language);
    detect_duplicate_blocks_with_masked(rel_path, &masked, language, findings)
}

/// Scans a precomputed [`MaskedSource`] for intra-file duplicate blocks without remasking.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if `HYG-CLN-001` registration fails.
pub(crate) fn detect_duplicate_blocks_with_masked(
    rel_path: &str,
    masked: &MaskedSource<'_>,
    language: SourceLanguage,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    if is_test_or_fixture_path(rel_path) {
        return Ok(());
    }
    let mut lines_buf: Vec<MeaningfulLine<'_>> = Vec::with_capacity(masked.lines);
    for idx in 0..masked.lines {
        if masked.is_blank_or_comment(idx) {
            continue;
        }
        let m_trim = masked.masked_line(idx).trim();
        let r_trim = masked.raw_line(idx).trim();
        if is_structural_noise(m_trim, language) {
            continue;
        }
        let (hash, non_ws_len) = fnv1a_normalized(m_trim);
        if non_ws_len < 3 {
            continue;
        }
        lines_buf.push(MeaningfulLine {
            one_based_line: idx + 1,
            masked_trimmed: m_trim,
            raw_trimmed: r_trim,
            hash,
            non_ws_len,
        });
    }

    if lines_buf.len() < MIN_CLONE_LINES * 2 {
        return Ok(());
    }
    scan_rolling_windows(rel_path, &lines_buf, findings)
}

fn scan_rolling_windows(
    rel_path: &str,
    entries: &[MeaningfulLine<'_>],
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    let window_count = entries.len() + 1 - MIN_CLONE_LINES;
    let mut seen: HashMap<u32, WindowHits> = HashMap::with_capacity(window_count);
    let mut last_reported_end = 0usize;
    let mut start = 0usize;

    while start < window_count {
        let win = &entries[start..start + MIN_CLONE_LINES];
        if !window_has_substance(win) {
            start += 1;
            continue;
        }
        let win_hash = mix_window_hash(win);
        let match_start = seen.get(&win_hash).and_then(|prev_hits| {
            prev_hits.find_match(|prev| {
                start >= prev + MIN_CLONE_LINES
                    && windows_equal(&entries[prev..prev + MIN_CLONE_LINES], win)
            })
        });

        if let Some(first_start) = match_start {
            if start >= last_reported_end {
                let first_line = entries[first_start].one_based_line;
                let dup_line = entries[start].one_based_line;
                emit_clone_finding(findings, rel_path, first_line, dup_line)?;
                last_reported_end = start + MIN_CLONE_LINES;
            }
        } else {
            seen.entry(win_hash)
                .and_modify(|hits| hits.push(start))
                .or_insert(WindowHits::One(start));
        }
        start += 1;
    }
    Ok(())
}

fn emit_clone_finding(
    findings: &mut Vec<AuditFinding>,
    rel_path: &str,
    first_line: usize,
    dup_line: usize,
) -> FractalResult<()> {
    record_finding(
        findings,
        "HYG-CLN-001",
        "hygiene",
        AuditSeverity::Warning,
        rel_path,
        dup_line,
        format!(
            "Duplicate {MIN_CLONE_LINES}+ line code block mirrors lines starting at line {first_line}"
        ),
    )
}

fn is_structural_noise(trimmed: &str, language: SourceLanguage) -> bool {
    if matches!(
        trimmed,
        "{" | "}"
            | "};"
            | "});"
            | "],"
            | ");"
            | "),"
            | "["
            | "]"
            | "("
            | ")"
            | "else {"
            | "} else {"
    ) {
        return true;
    }
    if trimmed.starts_with("#[") {
        return true;
    }
    match language {
        SourceLanguage::Rust => trimmed.starts_with("use ") || trimmed.starts_with("pub use "),
        SourceLanguage::TypeScript | SourceLanguage::Python | SourceLanguage::Go => {
            trimmed.starts_with("import ") || trimmed.starts_with("from ")
        }
        _ => false,
    }
}

fn fnv1a_normalized(line: &str) -> (u32, usize) {
    let mut hash = FNV_OFFSET_32;
    let mut non_ws = 0usize;
    let mut prev_space = false;
    for byte in line.bytes() {
        if byte.is_ascii_whitespace() {
            if !prev_space {
                hash ^= u32::from(b' ');
                hash = hash.wrapping_mul(FNV_PRIME_32);
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        non_ws += 1;
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME_32);
    }
    (hash, non_ws)
}

fn mix_window_hash(win: &[MeaningfulLine<'_>]) -> u32 {
    let mut acc = FNV_OFFSET_32;
    for entry in win {
        acc ^= entry.hash;
        acc = acc.wrapping_mul(FNV_PRIME_32);
    }
    acc
}

fn window_has_substance(win: &[MeaningfulLine<'_>]) -> bool {
    let mut total_chars = 0usize;
    let mut distinct_hashes = 0usize;
    let mut idx = 0usize;
    while idx < win.len() {
        total_chars += win[idx].non_ws_len;
        let mut seen_before = false;
        let mut prev = 0usize;
        while prev < idx {
            if win[prev].hash == win[idx].hash {
                seen_before = true;
                break;
            }
            prev += 1;
        }
        if !seen_before {
            distinct_hashes += 1;
        }
        idx += 1;
    }
    total_chars >= MIN_WINDOW_CHARS && distinct_hashes >= 3
}

fn windows_equal(left: &[MeaningfulLine<'_>], right: &[MeaningfulLine<'_>]) -> bool {
    let mut idx = 0usize;
    while idx < left.len() {
        if left[idx].hash != right[idx].hash
            || !normalized_eq(left[idx].masked_trimmed, right[idx].masked_trimmed)
            || !normalized_eq(left[idx].raw_trimmed, right[idx].raw_trimmed)
        {
            return false;
        }
        idx += 1;
    }
    true
}

fn normalized_eq(left: &str, right: &str) -> bool {
    let mut lb = left.bytes().filter(|byte| !byte.is_ascii_whitespace());
    let mut rb = right.bytes().filter(|byte| !byte.is_ascii_whitespace());
    loop {
        match (lb.next(), rb.next()) {
            (Some(lc), Some(rc)) if lc == rc => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}
