//! Module: Native Acceleration Kernel — SIMD Line Stats, Preflight Skip & Teddy16
//! Crate: ops-pattern
//! Architecture Role: AVX2/SSSE3 vectorized kernels with scalar fallbacks for:
//!   1. `count_lines_and_non_blank_simd`: 32B pure-ASCII line/non-blank counter with exact UTF-8 fallback.
//!   2. `fast_skip_preflight_ascii`: 32B pure-ASCII preflight fast-skip for `scan_builtin_preflight`.
//!   3. `PreflightTeddy16`: 2-byte 16-bucket SIMD multi-pattern prefilter with HS greedy buckets.

use crate::preflight::{is_ascii_trim_whitespace, is_unicode_trim_whitespace, utf8_char_len};

#[cfg(target_arch = "x86_64")]
#[inline]
pub(super) fn has_avx2() -> bool {
    static AVX2: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVX2.get_or_init(|| std::arch::is_x86_feature_detected!("avx2"))
}

#[cfg(target_arch = "x86_64")]
#[inline]
pub(super) fn has_ssse3() -> bool {
    static SSSE3: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SSSE3.get_or_init(|| std::arch::is_x86_feature_detected!("ssse3"))
}

#[inline]
pub(super) fn apply_pure_ascii_chunk(
    nl_mask: u32,
    non_ws_mask: u32,
    lines: &mut u32,
    non_blank_lines: &mut u32,
    line_has_non_blank: &mut bool,
) {
    if nl_mask == 0 {
        if non_ws_mask != 0 {
            *line_has_non_blank = true;
        }
        return;
    }

    let mut rem_nl = nl_mask;
    let first_nl = rem_nl.trailing_zeros();
    let before_first = 1u32.checked_shl(first_nl).map_or(u32::MAX, |m| m - 1);
    if *line_has_non_blank || (non_ws_mask & before_first) != 0 {
        *non_blank_lines = non_blank_lines.saturating_add(1);
    }
    *lines = lines.saturating_add(1);
    rem_nl &= rem_nl - 1;

    let mut prev_nl = first_nl;
    while rem_nl != 0 {
        let next_nl = rem_nl.trailing_zeros();
        let after_prev = !((1u32 << (prev_nl + 1)) - 1);
        let before_next = (1u32 << next_nl) - 1;
        if (non_ws_mask & after_prev & before_next) != 0 {
            *non_blank_lines = non_blank_lines.saturating_add(1);
        }
        *lines = lines.saturating_add(1);
        prev_nl = next_nl;
        rem_nl &= rem_nl - 1;
    }

    let after_last = 1u32.checked_shl(prev_nl + 1).map_or(0, |m| !(m - 1));
    *line_has_non_blank = (non_ws_mask & after_last) != 0;
}

pub(crate) fn count_lines_scalar_range(
    bytes: &[u8],
    mut pos: usize,
    stop_at: usize,
    lines: &mut u32,
    non_blank_lines: &mut u32,
    line_has_non_blank: &mut bool,
) -> usize {
    let limit = stop_at.min(bytes.len());
    while pos < limit {
        let b = bytes[pos];
        if b == b'\n' {
            if *line_has_non_blank {
                *non_blank_lines = non_blank_lines.saturating_add(1);
            }
            *lines = lines.saturating_add(1);
            *line_has_non_blank = false;
            pos += 1;
        } else if b < 0x80 {
            if !*line_has_non_blank && !is_ascii_trim_whitespace(b) {
                *line_has_non_blank = true;
            }
            pos += 1;
        } else {
            let step = utf8_char_len(b).min(bytes.len() - pos);
            if !*line_has_non_blank && !is_unicode_trim_whitespace(&bytes[pos..pos + step]) {
                *line_has_non_blank = true;
            }
            pos += step;
        }
    }
    pos
}

/// Counts newlines and tracks `line_has_non_blank` across `bytes` using AVX2 32B pure-ASCII
/// chunks and exact Unicode trim-whitespace scalar fallback whenever any byte `>= 0x80` appears.
/// Does NOT flush the final trailing `line_has_non_blank` into `non_blank_lines`, allowing
/// callers to stream or close the final line consistently.
pub fn count_lines_and_non_blank_simd(
    bytes: &[u8],
    lines: &mut u32,
    non_blank_lines: &mut u32,
    line_has_non_blank: &mut bool,
) {
    #[cfg(target_arch = "x86_64")]
    {
        if bytes.len() >= 32 && has_avx2() {
            // SAFETY: Preconditions: `has_avx2()` verified runtime AVX2 support and `bytes` is a valid slice;
            // Invariants: Every 32-byte load checks `pos + 32 <= bytes.len()`, falling back on high-bit bytes;
            // Postconditions: Updates `lines`, `non_blank_lines`, and `line_has_non_blank` identically to scalar.
            unsafe {
                count_lines_and_non_blank_avx2(bytes, lines, non_blank_lines, line_has_non_blank);
            }
            return;
        }
    }

    count_lines_scalar_range(
        bytes,
        0,
        bytes.len(),
        lines,
        non_blank_lines,
        line_has_non_blank,
    );
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified AVX2 CPU support;
// Invariants: 32-byte loads only occur while `pos + 32 <= bytes.len()`, and UTF-8 fallbacks advance by `utf8_char_len`;
// Postconditions: Exact parity with scalar ECMAScript `trim()` line and non-blank counting.
unsafe fn count_lines_and_non_blank_avx2(
    bytes: &[u8],
    lines: &mut u32,
    non_blank_lines: &mut u32,
    line_has_non_blank: &mut bool,
) {
    use std::arch::x86_64::{
        __m256i, _mm256_and_si256, _mm256_cmpeq_epi8, _mm256_cmpgt_epi8, _mm256_loadu_si256,
        _mm256_movemask_epi8, _mm256_or_si256, _mm256_set1_epi8,
    };

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let v_nl = _mm256_set1_epi8(b'\n' as i8);
    let v_space = _mm256_set1_epi8(b' ' as i8);
    let v_8 = _mm256_set1_epi8(0x08);
    let v_14 = _mm256_set1_epi8(0x0E);

    let mut pos = 0usize;
    while pos + 32 <= len {
        // SAFETY: Preconditions: `pos + 32 <= len` ensures `ptr.add(pos)..ptr.add(pos + 32)` is readable;
        // Invariants: AVX2 verified by caller and unaligned load is valid for any byte alignment;
        // Postconditions: Extracts exact bitmasks for high-bit bytes, `\n`, and non-whitespace ASCII.
        let (high_mask, nl_mask, non_ws_mask) = unsafe {
            let v = _mm256_loadu_si256(ptr.add(pos).cast::<__m256i>());
            let high = _mm256_movemask_epi8(v) as u32;
            let nl = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, v_nl)) as u32;
            let ctl_ws = _mm256_and_si256(_mm256_cmpgt_epi8(v, v_8), _mm256_cmpgt_epi8(v_14, v));
            let ws = _mm256_or_si256(_mm256_cmpeq_epi8(v, v_space), ctl_ws);
            let ws_mask = _mm256_movemask_epi8(ws) as u32;
            (high, nl, (!ws_mask) & (!high))
        };

        if high_mask == 0 {
            apply_pure_ascii_chunk(
                nl_mask,
                non_ws_mask,
                lines,
                non_blank_lines,
                line_has_non_blank,
            );
            pos += 32;
        } else {
            pos = count_lines_scalar_range(
                bytes,
                pos,
                pos + 32,
                lines,
                non_blank_lines,
                line_has_non_blank,
            );
        }
    }

    if pos < len {
        count_lines_scalar_range(bytes, pos, len, lines, non_blank_lines, line_has_non_blank);
    }
}

#[path = "preflight_skip_simd.rs"]
mod preflight_skip_simd;
#[path = "teddy16.rs"]
mod teddy16;

pub(crate) use preflight_skip_simd::fast_skip_preflight_ascii;
pub use teddy16::PreflightTeddy16;

#[cfg(test)]
#[path = "simd_tests.rs"]
mod tests;
