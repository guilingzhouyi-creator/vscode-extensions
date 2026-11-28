//! Module: Native Acceleration Kernel — AVX2 Preflight Fast-Skip Scanner
//! Crate: ops-pattern
//! Architecture Role: Advances pure-ASCII, zero-trigger spans in 32-byte AVX2 chunks while
//!   maintaining exact newline and non-blank line counters for `scan_builtin_preflight`.

use super::{apply_pure_ascii_chunk, has_avx2};

#[inline]
pub(crate) fn fast_skip_preflight_ascii(
    bytes: &[u8],
    pos: &mut usize,
    lines: &mut u32,
    non_blank_lines: &mut u32,
    line_has_non_blank: &mut bool,
    row_bitmap: &[u8; 16],
) {
    #[cfg(target_arch = "x86_64")]
    {
        if *pos + 32 <= bytes.len() && has_avx2() {
            // SAFETY: Preconditions: `has_avx2()` verified runtime AVX2 support and `*pos + 32 <= bytes.len()`;
            // Invariants: Advances `*pos` only across pure-ASCII bytes with zero candidate triggers;
            // Postconditions: `*pos` remains on a valid UTF-8 char boundary and line stats match scalar.
            unsafe {
                fast_skip_preflight_ascii_avx2(
                    bytes,
                    pos,
                    lines,
                    non_blank_lines,
                    line_has_non_blank,
                    row_bitmap,
                );
            }
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (
            bytes,
            pos,
            lines,
            non_blank_lines,
            line_has_non_blank,
            row_bitmap,
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified AVX2 CPU support and `*pos` is a UTF-8 char boundary;
// Invariants: 32-byte loads check `*pos + 32 <= bytes.len()`, stopping before any non-ASCII or trigger byte;
// Postconditions: All skipped bytes are pure ASCII with zero trigger candidates.
unsafe fn fast_skip_preflight_ascii_avx2(
    bytes: &[u8],
    pos: &mut usize,
    lines: &mut u32,
    non_blank_lines: &mut u32,
    line_has_non_blank: &mut bool,
    row_bitmap: &[u8; 16],
) {
    use std::arch::x86_64::{
        __m128i, __m256i, _mm256_and_si256, _mm256_broadcastsi128_si256, _mm256_cmpeq_epi8,
        _mm256_cmpgt_epi8, _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_or_si256,
        _mm256_set1_epi8, _mm256_setzero_si256, _mm256_shuffle_epi8, _mm256_srli_epi16,
        _mm_loadu_si128,
    };

    const HI_BIT_LUT: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 0, 0, 0, 0, 0, 0, 0, 0];

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    // SAFETY: Preconditions: `row_bitmap` and `HI_BIT_LUT` are 16 readable bytes;
    // Invariants: Broadcasts 16-byte nibble tables to both 128-bit lanes;
    // Postconditions: Lookup vectors initialized for exact 7-bit ASCII trigger detection.
    let (row_v, hi_v, v_nl, v_space, v_8, v_14, v_0f, v_zero) = unsafe {
        (
            _mm256_broadcastsi128_si256(_mm_loadu_si128(row_bitmap.as_ptr().cast::<__m128i>())),
            _mm256_broadcastsi128_si256(_mm_loadu_si128(HI_BIT_LUT.as_ptr().cast::<__m128i>())),
            _mm256_set1_epi8(b'\n' as i8),
            _mm256_set1_epi8(b' ' as i8),
            _mm256_set1_epi8(0x08),
            _mm256_set1_epi8(0x0E),
            _mm256_set1_epi8(0x0F),
            _mm256_setzero_si256(),
        )
    };

    while *pos + 32 <= len {
        // SAFETY: Preconditions: `*pos + 32 <= len` guarantees 32 readable bytes at `ptr.add(*pos)`;
        // Invariants: High-bit mask checked before trusting 7-bit nibble lookup;
        // Postconditions: Extracts high-bit, newline, non-whitespace, and candidate trigger masks.
        let (high_mask, nl_mask, non_ws_mask, trig_mask) = unsafe {
            let v = _mm256_loadu_si256(ptr.add(*pos).cast::<__m256i>());
            let high = _mm256_movemask_epi8(v) as u32;
            let nl = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, v_nl)) as u32;
            let ctl_ws = _mm256_and_si256(_mm256_cmpgt_epi8(v, v_8), _mm256_cmpgt_epi8(v_14, v));
            let ws = _mm256_or_si256(_mm256_cmpeq_epi8(v, v_space), ctl_ws);
            let ws_mask = _mm256_movemask_epi8(ws) as u32;

            let lo_nib = _mm256_and_si256(v, v_0f);
            let hi_nib = _mm256_and_si256(_mm256_srli_epi16(v, 4), v_0f);
            let hit = _mm256_and_si256(
                _mm256_shuffle_epi8(row_v, lo_nib),
                _mm256_shuffle_epi8(hi_v, hi_nib),
            );
            let trig = !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(hit, v_zero)) as u32);
            (high, nl, (!ws_mask) & (!high), trig)
        };

        if high_mask != 0 {
            break;
        }
        if trig_mask == 0 {
            apply_pure_ascii_chunk(
                nl_mask,
                non_ws_mask,
                lines,
                non_blank_lines,
                line_has_non_blank,
            );
            *pos += 32;
            continue;
        }

        let first_trig = trig_mask.trailing_zeros() as usize;
        if first_trig > 0 {
            let prefix_mask = (1u32 << first_trig) - 1;
            if (nl_mask & prefix_mask) == 0 {
                if !*line_has_non_blank && (non_ws_mask & prefix_mask) != 0 {
                    *line_has_non_blank = true;
                }
                *pos += first_trig;
            }
        }
        break;
    }
}
