//! Module: Native Acceleration Kernel — Fused Builtin Preflight & LineStats
//! Crate: ops-pattern
//! Architecture Role: Single-pass zero-allocation byte scanner computing line counts
//!   (ECMAScript `String.prototype.trim` parity) and builtin analyzer trigger bits
//!   in one pass over source bytes.
//! Exit Semantics & Design Rationale: Pure, zero-panic, zero-heap-allocation byte FSM
//!   with 256-entry first-byte candidate LUT and early all-bits tail short-circuit.

#[cfg(test)]
mod tests;
mod triggers_core;
mod triggers_domain;

pub use triggers_core::{
    PREFLIGHT_BIT_CLIENT_EXPOSURE, PREFLIGHT_BIT_COMMENTS, PREFLIGHT_BIT_COMPLEXITY,
    PREFLIGHT_BIT_CONCURRENCY, PREFLIGHT_BIT_DATA_ARCHITECTURE, PREFLIGHT_BIT_FRONTEND,
    PREFLIGHT_BIT_SECRETS, PREFLIGHT_BIT_VSCODE,
};

use triggers_core::{
    match_comments_at, match_complexity_at, match_concurrency_at, match_frontend_at,
    match_secrets_at, ALL_PREFLIGHT_BITS, BIT_CLIENT_EXPOSURE, BIT_COMMENTS, BIT_COMPLEXITY,
    BIT_CONCURRENCY, BIT_DATA_ARCHITECTURE, BIT_FRONTEND, BIT_SECRETS, BIT_VSCODE,
};
use triggers_domain::{match_client_exposure_at, match_data_architecture_at, match_vscode_at};

/// Combined line statistics and builtin trigger bitmask produced in one pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilePreflightSummary {
    pub lines: u32,
    pub non_blank_lines: u32,
    pub trigger_bits: u32,
}

const fn mark(table: &mut [u8; 256], bytes: &[u8], bit: u8, ci: bool) {
    let mut idx = 0usize;
    while idx < bytes.len() {
        let b = bytes[idx];
        table[b as usize] |= bit;
        if ci && b.is_ascii_lowercase() {
            table[(b - 32) as usize] |= bit;
        }
        idx += 1;
    }
}

const fn build_first_byte_table() -> [u8; 256] {
    let mut table = [0u8; 256];
    mark(&mut table, b"tkspabcg", BIT_SECRETS, true);
    mark(&mut table, b"/#\"'<{-epdfc", BIT_COMMENTS, false);
    mark(&mut table, b"fwdscie?&|l", BIT_COMPLEXITY, false);
    mark(&mut table, b"aPg.lMm", BIT_CONCURRENCY, false);
    mark(&mut table, b"<PHEe1ta@", BIT_FRONTEND, false);
    mark(&mut table, b"vw<t:", BIT_VSCODE, true);
    mark(&mut table, b"rSEolfs", BIT_VSCODE, false);
    mark(&mut table, b"/<fao", BIT_CLIENT_EXPOSURE, true);
    mark(&mut table, b".jeravcbdpmtso", BIT_DATA_ARCHITECTURE, true);
    table
}

const FIRST_BYTE_BIT_TABLE: [u8; 256] = build_first_byte_table();

#[inline(always)]
pub(super) fn utf8_char_len(first_byte: u8) -> usize {
    match first_byte {
        0x00..=0x7F => 1,
        0x80..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

#[inline(always)]
pub(super) fn is_ascii_trim_whitespace(b: u8) -> bool {
    b == b' ' || (0x09..=0x0D).contains(&b)
}

#[inline]
pub(super) fn is_unicode_trim_whitespace(ch: &[u8]) -> bool {
    match ch {
        [0xC2, 0xA0]
        | [0xE1, 0x9A, 0x80]
        | [0xE2, 0x81, 0x9F]
        | [0xE3, 0x80, 0x80]
        | [0xEF, 0xBB, 0xBF] => true,
        [0xE2, 0x80, b] => matches!(b, 0x80..=0x8A | 0xA8 | 0xA9 | 0xAF),
        _ => false,
    }
}

#[inline]
fn probe_triggers_at(rest: &[u8], first: u8, candidates: u8) -> u8 {
    let mut hits = 0u8;
    macro_rules! check {
        ($bit:expr, $matcher:expr) => {
            if (candidates & $bit) != 0 && $matcher(rest, first) {
                hits |= $bit;
            }
        };
    }
    check!(BIT_SECRETS, match_secrets_at);
    check!(BIT_COMMENTS, match_comments_at);
    check!(BIT_COMPLEXITY, match_complexity_at);
    check!(BIT_CONCURRENCY, match_concurrency_at);
    check!(BIT_FRONTEND, match_frontend_at);
    check!(BIT_VSCODE, match_vscode_at);
    check!(BIT_CLIENT_EXPOSURE, match_client_exposure_at);
    check!(BIT_DATA_ARCHITECTURE, match_data_architecture_at);
    hits
}

#[inline(always)]
fn step_non_blank(bytes: &[u8], i: usize) -> (usize, bool) {
    let b = bytes[i];
    if b < 0x80 {
        (1, !is_ascii_trim_whitespace(b))
    } else {
        let step = utf8_char_len(b).min(bytes.len() - i);
        (step, !is_unicode_trim_whitespace(&bytes[i..i + step]))
    }
}

#[inline]
fn finish_line_stats_only(
    bytes: &[u8],
    mut lines: u32,
    mut non_blank_lines: u32,
    mut line_has_non_blank: bool,
    trigger_bits: u8,
) -> FilePreflightSummary {
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if line_has_non_blank {
                non_blank_lines = non_blank_lines.saturating_add(1);
            }
            lines = lines.saturating_add(1);
            line_has_non_blank = false;
            i += 1;
        } else if !line_has_non_blank {
            let (step, non_blank) = step_non_blank(bytes, i);
            line_has_non_blank = non_blank;
            i += step;
        } else {
            i += 1;
        }
    }
    if line_has_non_blank {
        non_blank_lines = non_blank_lines.saturating_add(1);
    }
    FilePreflightSummary {
        lines,
        non_blank_lines,
        trigger_bits: u32::from(trigger_bits),
    }
}

/// Scans `content` in a single allocation-free pass to compute `lines`, `non_blank_lines`,
/// and the fused builtin preflight `trigger_bits` (`PREFLIGHT_BIT_*`).
pub fn scan_builtin_preflight(content: &str) -> FilePreflightSummary {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut lines = 1u32;
    let mut non_blank_lines = 0u32;
    let mut line_has_non_blank = false;
    let mut trigger_bits = 0u8;

    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            if line_has_non_blank {
                non_blank_lines = non_blank_lines.saturating_add(1);
            }
            lines = lines.saturating_add(1);
            line_has_non_blank = false;
            i += 1;
            continue;
        }
        if b >= 0x80 {
            let step = utf8_char_len(b).min(len - i);
            if !line_has_non_blank && !is_unicode_trim_whitespace(&bytes[i..i + step]) {
                line_has_non_blank = true;
            }
            i += step;
            continue;
        }
        if !line_has_non_blank && !is_ascii_trim_whitespace(b) {
            line_has_non_blank = true;
        }
        let candidates = FIRST_BYTE_BIT_TABLE[b as usize] & !trigger_bits;
        if candidates != 0 {
            trigger_bits |= probe_triggers_at(&bytes[i..], b, candidates);
            if trigger_bits == ALL_PREFLIGHT_BITS {
                return finish_line_stats_only(
                    &bytes[i + 1..],
                    lines,
                    non_blank_lines,
                    line_has_non_blank,
                    trigger_bits,
                );
            }
        }
        i += 1;
    }

    if line_has_non_blank {
        non_blank_lines = non_blank_lines.saturating_add(1);
    }

    FilePreflightSummary {
        lines,
        non_blank_lines,
        trigger_bits: u32::from(trigger_bits),
    }
}
