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
    mark(&mut table, b"fwdscie?&|lm", BIT_COMPLEXITY, false);
    mark(&mut table, b"aPg.lMmLA", BIT_CONCURRENCY, false);
    mark(&mut table, b"<PHEe1ta@", BIT_FRONTEND, false);
    mark(&mut table, b"vw<t:", BIT_VSCODE, true);
    mark(&mut table, b"rSEolfs", BIT_VSCODE, false);
    mark(&mut table, b"/<fao", BIT_CLIENT_EXPOSURE, true);
    mark(&mut table, b".jeravcbdpmtso", BIT_DATA_ARCHITECTURE, true);
    table
}

const FIRST_BYTE_BIT_TABLE: [u8; 256] = build_first_byte_table();

const fn build_row_mask_by_bit() -> [u128; 8] {
    let mut rows = [0u128; 8];
    let mut bit_idx = 0usize;
    while bit_idx < 8 {
        let bit = 1u8 << bit_idx;
        let mut packed = 0u128;
        let mut lo = 0usize;
        while lo < 16 {
            let mut col_mask = 0u8;
            let mut hi = 0usize;
            while hi < 8 {
                if (FIRST_BYTE_BIT_TABLE[(hi << 4) | lo] & bit) != 0 {
                    col_mask |= 1u8 << hi;
                }
                hi += 1;
            }
            packed |= (col_mask as u128) << (lo * 8);
            lo += 1;
        }
        rows[bit_idx] = packed;
        bit_idx += 1;
    }
    rows
}

const ROW_MASK_BY_BIT: [u128; 8] = build_row_mask_by_bit();

#[inline]
fn row_bitmap_for_remaining(remaining_bits: u8) -> [u8; 16] {
    let mut packed = 0u128;
    let mut rem = remaining_bits;
    while rem != 0 {
        let k = rem.trailing_zeros() as usize;
        packed |= ROW_MASK_BY_BIT[k];
        rem &= rem - 1;
    }
    packed.to_le_bytes()
}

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

#[inline]
fn finish_line_stats_only(
    bytes: &[u8],
    mut lines: u32,
    mut non_blank_lines: u32,
    mut line_has_non_blank: bool,
    trigger_bits: u8,
) -> FilePreflightSummary {
    crate::simd::count_lines_and_non_blank_simd(
        bytes,
        &mut lines,
        &mut non_blank_lines,
        &mut line_has_non_blank,
    );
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
    let mut last_trigger_bits = u8::MAX;
    let mut row_bitmap = [0u8; 16];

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
        if i + 32 <= len && (FIRST_BYTE_BIT_TABLE[b as usize] & !trigger_bits) == 0 {
            if trigger_bits != last_trigger_bits {
                row_bitmap = row_bitmap_for_remaining(ALL_PREFLIGHT_BITS & !trigger_bits);
                last_trigger_bits = trigger_bits;
            }
            let prev_i = i;
            crate::simd::fast_skip_preflight_ascii(
                bytes,
                &mut i,
                &mut lines,
                &mut non_blank_lines,
                &mut line_has_non_blank,
                &row_bitmap,
            );
            if i != prev_i {
                continue;
            }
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
