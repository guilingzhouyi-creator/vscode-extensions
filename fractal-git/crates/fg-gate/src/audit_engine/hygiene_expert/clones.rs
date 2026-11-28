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

use fg_core::error::FractalResult;
use fg_core::{FastFxBuildHasher, FastFxMap};

use crate::audit_engine::rule_registry::{
    is_test_or_fixture_path, record_finding, AuditFinding, AuditSeverity, SourceLanguage,
};
use crate::audit_engine::source_mask::{mask_source, MaskedSource};

/// Minimum consecutive meaningful lines required to report a duplicate block clone.
pub const MIN_CLONE_LINES: usize = 6;

const FNV_OFFSET_32: u32 = 0x811c_9dc5;
const FNV_PRIME_32: u32 = 0x0100_0193;
const ROLL_BASE_32: u32 = 0x0100_0193;
const MIN_WINDOW_CHARS: usize = 96;

const fn pow_u32(mut base: u32, mut exp: usize) -> u32 {
    let mut acc = 1u32;
    while exp > 0 {
        if exp & 1 == 1 {
            acc = acc.wrapping_mul(base);
        }
        base = base.wrapping_mul(base);
        exp >>= 1;
    }
    acc
}

const ROLL_HIGH_POWER_32: u32 = pow_u32(ROLL_BASE_32, MIN_CLONE_LINES - 1);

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
    let scan_limit = rust_inline_test_cutoff(masked, language);
    let mut lines_buf: Vec<MeaningfulLine<'_>> = Vec::with_capacity(scan_limit);
    for idx in 0..scan_limit {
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

fn rust_inline_test_cutoff(masked: &MaskedSource<'_>, language: SourceLanguage) -> usize {
    if language != SourceLanguage::Rust {
        return masked.lines;
    }
    for idx in 0..masked.lines {
        if masked.raw_line(idx).trim() != "#[cfg(test)]" {
            continue;
        }
        if has_following_mod_decl(masked, idx + 1) {
            return idx;
        }
    }
    masked.lines
}

fn has_following_mod_decl(masked: &MaskedSource<'_>, mut next_idx: usize) -> bool {
    while next_idx < masked.lines {
        if masked.is_blank_or_comment(next_idx) {
            next_idx += 1;
            continue;
        }
        let next_trim = masked.raw_line(next_idx).trim();
        if next_trim.starts_with("#[") {
            next_idx += 1;
            continue;
        }
        return next_trim.starts_with("mod ") || next_trim.starts_with("pub mod ");
    }
    false
}

fn scan_rolling_windows(
    rel_path: &str,
    entries: &[MeaningfulLine<'_>],
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    let window_count = entries.len() + 1 - MIN_CLONE_LINES;
    let mut seen: FastFxMap<u32, WindowHits> =
        FastFxMap::with_capacity_and_hasher(window_count, FastFxBuildHasher::default());
    let mut last_reported_end = 0usize;

    let mut win_hash = 0u32;
    let mut total_chars = 0usize;
    for entry in &entries[..MIN_CLONE_LINES] {
        win_hash = win_hash
            .wrapping_mul(ROLL_BASE_32)
            .wrapping_add(mix_entry_token(entry.hash));
        total_chars += entry.non_ws_len;
    }

    let mut start = 0usize;
    while start < window_count {
        let win = &entries[start..start + MIN_CLONE_LINES];
        if total_chars >= MIN_WINDOW_CHARS && has_min_distinct_hashes(win) {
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
        }
        if start + 1 < window_count {
            let out_entry = &entries[start];
            let in_entry = &entries[start + MIN_CLONE_LINES];
            total_chars = total_chars - out_entry.non_ws_len + in_entry.non_ws_len;
            let out_term = mix_entry_token(out_entry.hash).wrapping_mul(ROLL_HIGH_POWER_32);
            win_hash = win_hash
                .wrapping_sub(out_term)
                .wrapping_mul(ROLL_BASE_32)
                .wrapping_add(mix_entry_token(in_entry.hash));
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

#[inline]
fn mix_entry_token(hash: u32) -> u32 {
    let mixed = hash.wrapping_mul(0x9E37_79B1);
    mixed ^ (mixed >> 16)
}

#[inline]
fn has_min_distinct_hashes(win: &[MeaningfulLine<'_>]) -> bool {
    let mut distinct_hashes = 0usize;
    for (idx, entry) in win.iter().enumerate() {
        if !win[..idx].iter().any(|prev| prev.hash == entry.hash) {
            distinct_hashes += 1;
            if distinct_hashes >= 3 {
                return true;
            }
        }
    }
    false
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

#[cfg(test)]
mod tests {
    use super::*;

    fn direct_window_poly_hash(win: &[MeaningfulLine<'_>]) -> u32 {
        let mut h = 0u32;
        for entry in win {
            h = h
                .wrapping_mul(ROLL_BASE_32)
                .wrapping_add(mix_entry_token(entry.hash));
        }
        h
    }

    #[test]
    fn rolling_polynomial_hash_matches_direct_hash_across_sliding_windows() {
        let mut lines = Vec::new();
        for idx in 0..24usize {
            let raw = format!("let step_{idx} = compute_alpha_beta_gamma(input_a, {idx});");
            let leaked: &'static str = Box::leak(raw.into_boxed_str());
            let (hash, non_ws_len) = fnv1a_normalized(leaked);
            lines.push(MeaningfulLine {
                one_based_line: idx + 1,
                masked_trimmed: leaked,
                raw_trimmed: leaked,
                hash,
                non_ws_len,
            });
        }
        let mut win_hash = direct_window_poly_hash(&lines[..MIN_CLONE_LINES]);
        let window_count = lines.len() + 1 - MIN_CLONE_LINES;
        for start in 0..window_count {
            assert_eq!(
                win_hash,
                direct_window_poly_hash(&lines[start..start + MIN_CLONE_LINES]),
                "rolling hash diverged at window {start}"
            );
            if start + 1 < window_count {
                let out_term = mix_entry_token(lines[start].hash).wrapping_mul(ROLL_HIGH_POWER_32);
                win_hash = win_hash
                    .wrapping_sub(out_term)
                    .wrapping_mul(ROLL_BASE_32)
                    .wrapping_add(mix_entry_token(lines[start + MIN_CLONE_LINES].hash));
            }
        }
    }

    #[test]
    fn rolling_clone_detector_finds_shifted_duplicate_after_unique_prefix() {
        let prefix = concat!(
            "fn unique_preamble(seed_val: usize) -> usize {\n",
            "    let mut acc_value = seed_val.wrapping_mul(17);\n",
            "    acc_value = acc_value.wrapping_add(31);\n",
            "    acc_value ^ 0x55AA\n",
            "}\n",
        );
        let dup = concat!(
            "    let step_one = compute_primary_value(input_alpha, 101);\n",
            "    let step_two = transform_secondary_value(step_one, 202);\n",
            "    let combined_val = merge_pipeline_results(step_one, step_two);\n",
            "    if combined_val > threshold_ceiling_value {\n",
            "        record_diagnostic_counter(combined_val, 404);\n",
            "        dispatch_telemetry_event(step_one, step_two, combined_val);\n",
            "    }\n",
        );
        let src = format!("{prefix}fn first_fn() {{\n{dup}}}\nfn second_fn() {{\n{dup}}}\n");
        let mut findings = Vec::new();
        detect_duplicate_blocks("src/shifted.rs", &src, SourceLanguage::Rust, &mut findings)
            .expect("shifted clone detection");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "HYG-CLN-001");
    }
}
