//! Module: fg-core::simd::text_x86 — x86_64 AVX2 & SSE2 Text/NUL/Newline Kernels
//! File Path: crates/fg-core/src/simd/text_x86.rs
//! Architecture Role: 32B AVX2 and 16B SSE2 kernels for Git text/binary census,
//!   newline offset extraction, and NUL-byte sniffing.
//! Domain Governance Rules: FGT-PRF-001, FGT-SAF-001.

use std::arch::x86_64::{
    __m128i, __m256i, _mm256_and_si256, _mm256_andnot_si256, _mm256_cmpeq_epi8, _mm256_cmpgt_epi8,
    _mm256_loadu_si256, _mm256_min_epu8, _mm256_movemask_epi8, _mm256_or_si256, _mm256_set1_epi8,
    _mm256_setr_epi8, _mm256_setzero_si256, _mm256_shuffle_epi8, _mm256_srli_epi16, _mm_cmpeq_epi8,
    _mm_loadu_si128, _mm_min_epu8, _mm_movemask_epi8, _mm_or_si128, _mm_set1_epi8,
    _mm_setzero_si128,
};

use super::{scan_text_stats_tail, SimdTextChunkStats};

/// Scans `chunk` with 32-byte AVX2 vectors and scalar tail.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: caller verified `avx2` CPU support;
/// Invariants: 32-byte loads stay within `chunk` slice bounds;
/// Postconditions: returns exact NUL/CR/LF/control-byte counts for `chunk`.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn scan_text_stats_avx2(chunk: &[u8], prev_cr: bool) -> SimdTextChunkStats {
    let mut stats = SimdTextChunkStats::default();
    let mut carry_cr = prev_cr;
    let mut offset = 0usize;
    let len = chunk.len();
    let ptr = chunk.as_ptr();

    let (v_zero, v_cr, v_lf, v_1f, v_7f, v_0f, lut_lo, lut_hi) = (
        _mm256_setzero_si256(),
        _mm256_set1_epi8(b'\r' as i8),
        _mm256_set1_epi8(b'\n' as i8),
        _mm256_set1_epi8(0x1f_i8),
        _mm256_set1_epi8(0x7f_i8),
        _mm256_set1_epi8(0x0f_i8),
        _mm256_setr_epi8(
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 2, 1,
            1, 0, 0,
        ),
        _mm256_setr_epi8(
            1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ),
    );

    while offset + 32 <= len {
        // SAFETY: Preconditions: `offset + 32 <= len` ensures 32 readable bytes at `ptr.add(offset)`;
        // Invariants: AVX2 verified by caller and all masks cover 32 disjoint bytes;
        // Postconditions: Returns NUL, CR, LF, and non-printable bitmasks for `[offset..offset+32]`.
        let (nul_mask, cr_mask, lf_mask, nonprint_mask) = unsafe {
            let bytes_vec = _mm256_loadu_si256(ptr.add(offset).cast::<__m256i>());
            let m_nul = _mm256_movemask_epi8(_mm256_cmpeq_epi8(bytes_vec, v_zero)) as u32;
            let m_cr = _mm256_movemask_epi8(_mm256_cmpeq_epi8(bytes_vec, v_cr)) as u32;
            let m_lf = _mm256_movemask_epi8(_mm256_cmpeq_epi8(bytes_vec, v_lf)) as u32;
            let lt20 = _mm256_cmpeq_epi8(_mm256_min_epu8(bytes_vec, v_1f), bytes_vec);
            let hi_nib = _mm256_and_si256(_mm256_srli_epi16(bytes_vec, 4), v_0f);
            let exc_bits = _mm256_and_si256(
                _mm256_shuffle_epi8(lut_lo, bytes_vec),
                _mm256_shuffle_epi8(lut_hi, hi_nib),
            );
            let exc = _mm256_cmpgt_epi8(exc_bits, v_zero);
            let nonprint = _mm256_or_si256(
                _mm256_andnot_si256(exc, lt20),
                _mm256_cmpeq_epi8(bytes_vec, v_7f),
            );
            let m_np = _mm256_movemask_epi8(nonprint) as u32;
            (m_nul, m_cr, m_lf, m_np)
        };

        let cr_cnt = u64::from(cr_mask.count_ones());
        let lf_cnt = u64::from(lf_mask.count_ones());
        let np_cnt = u64::from(nonprint_mask.count_ones());
        let crlf_mask = lf_mask & ((cr_mask << 1) | u32::from(carry_cr));
        stats.nul += u64::from(nul_mask.count_ones());
        stats.cr += cr_cnt;
        stats.lf += lf_cnt;
        stats.crlf += u64::from(crlf_mask.count_ones());
        stats.nonprintable += np_cnt;
        stats.printable += 32 - cr_cnt - lf_cnt - np_cnt;
        carry_cr = (cr_mask >> 31) != 0;
        offset += 32;
    }

    scan_text_stats_tail(&chunk[offset..], carry_cr, &mut stats);
    stats
}

/// Scans `chunk` with 16-byte SSE2 vectors and scalar tail.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: caller verified `sse2` CPU support;
/// Invariants: 16-byte loads stay within `chunk` slice bounds;
/// Postconditions: returns exact NUL/CR/LF/control-byte counts for `chunk`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn scan_text_stats_sse2(chunk: &[u8], prev_cr: bool) -> SimdTextChunkStats {
    let mut stats = SimdTextChunkStats::default();
    let mut carry_cr = prev_cr;
    let mut offset = 0usize;
    let len = chunk.len();
    let ptr = chunk.as_ptr();

    let (v_zero, v_cr, v_lf, v_1f, v_7f, v_bs, v_tab, v_ff, v_esc) = (
        _mm_setzero_si128(),
        _mm_set1_epi8(b'\r' as i8),
        _mm_set1_epi8(b'\n' as i8),
        _mm_set1_epi8(0x1f_i8),
        _mm_set1_epi8(0x7f_i8),
        _mm_set1_epi8(0x08_i8),
        _mm_set1_epi8(0x09_i8),
        _mm_set1_epi8(0x0c_i8),
        _mm_set1_epi8(0x1b_i8),
    );

    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` ensures 16 readable bytes at `ptr.add(offset)`;
        // Invariants: SSE2 verified by caller and all masks cover 16 disjoint bytes;
        // Postconditions: Returns NUL, CR, LF, and non-printable 16-bit masks.
        let (nul_mask, cr_mask, lf_mask, nonprint_mask) = unsafe {
            let bytes_vec = _mm_loadu_si128(ptr.add(offset).cast::<__m128i>());
            let eq_cr = _mm_cmpeq_epi8(bytes_vec, v_cr);
            let eq_lf = _mm_cmpeq_epi8(bytes_vec, v_lf);
            let eq_nul = _mm_cmpeq_epi8(bytes_vec, v_zero);
            let lt20 = _mm_cmpeq_epi8(_mm_min_epu8(bytes_vec, v_1f), bytes_vec);
            let exc_a = _mm_or_si128(eq_cr, eq_lf);
            let exc_b = _mm_or_si128(
                _mm_cmpeq_epi8(bytes_vec, v_bs),
                _mm_cmpeq_epi8(bytes_vec, v_tab),
            );
            let exc_c = _mm_or_si128(
                _mm_cmpeq_epi8(bytes_vec, v_ff),
                _mm_cmpeq_epi8(bytes_vec, v_esc),
            );
            let exc = _mm_or_si128(exc_a, _mm_or_si128(exc_b, exc_c));
            let ctrl_np = std::arch::x86_64::_mm_andnot_si128(exc, lt20);
            let nonprint = _mm_or_si128(ctrl_np, _mm_cmpeq_epi8(bytes_vec, v_7f));
            (
                (_mm_movemask_epi8(eq_nul) as u32) & 0xFFFF,
                (_mm_movemask_epi8(eq_cr) as u32) & 0xFFFF,
                (_mm_movemask_epi8(eq_lf) as u32) & 0xFFFF,
                (_mm_movemask_epi8(nonprint) as u32) & 0xFFFF,
            )
        };

        let cr_cnt = u64::from(cr_mask.count_ones());
        let lf_cnt = u64::from(lf_mask.count_ones());
        let np_cnt = u64::from(nonprint_mask.count_ones());
        let crlf_mask = lf_mask & ((cr_mask << 1) | u32::from(carry_cr));
        stats.nul += u64::from(nul_mask.count_ones());
        stats.cr += cr_cnt;
        stats.lf += lf_cnt;
        stats.crlf += u64::from(crlf_mask.count_ones());
        stats.nonprintable += np_cnt;
        stats.printable += 16 - cr_cnt - lf_cnt - np_cnt;
        carry_cr = (cr_mask >> 15) != 0;
        offset += 16;
    }

    scan_text_stats_tail(&chunk[offset..], carry_cr, &mut stats);
    stats
}
