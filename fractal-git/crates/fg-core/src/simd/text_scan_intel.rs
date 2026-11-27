//! Module: fg-core::simd::text_scan_x86 — x86_64 AVX2 & SSE2 Newline & NUL Scanners
//! File Path: crates/fg-core/src/simd/text_scan_x86.rs
//! Architecture Role: 32B AVX2 and 16B SSE2 kernels for newline offset extraction and NUL sniffing.
//! Domain Governance Rules: FGT-PRF-001, FGT-SAF-001.

use std::arch::x86_64::{
    __m128i, __m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8,
    _mm256_set1_epi8, _mm256_setzero_si256, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8,
    _mm_set1_epi8, _mm_setzero_si128,
};

use super::{contains_zero_swar, find_newlines_scalar, push_newline_mask};

/// Appends byte offsets of every `b'\n'` in `bytes` using 32-byte AVX2 scans.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: `avx2` verified. Invariants: 32-byte loads stay within `bytes`;
/// Postconditions: appends exact byte offsets of every `b'\n'` in `bytes`.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn find_newlines_avx2(bytes: &[u8], out_offsets: &mut Vec<u32>) {
    let mut offset = 0usize;
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let v_lf = _mm256_set1_epi8(b'\n' as i8);
    while offset + 32 <= len {
        // SAFETY: Preconditions: `offset + 32 <= len` ensures 32 readable bytes;
        // Invariants: AVX2 verified by caller;
        // Postconditions: `mask` has bit `i = 1` iff `bytes[offset + i] == b'\n'`.
        let mask = unsafe {
            let chunk_vec = _mm256_loadu_si256(ptr.add(offset).cast::<__m256i>());
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk_vec, v_lf)) as u32
        };
        push_newline_mask(offset, mask, out_offsets);
        offset += 32;
    }
    find_newlines_scalar(&bytes[offset..], offset, out_offsets);
}

/// Appends byte offsets of every `b'\n'` in `bytes` using 16-byte SSE2 scans.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: `sse2` verified. Invariants: 16-byte loads stay within `bytes`;
/// Postconditions: appends exact byte offsets of every `b'\n'` in `bytes`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn find_newlines_sse2(bytes: &[u8], out_offsets: &mut Vec<u32>) {
    let mut offset = 0usize;
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let v_lf = _mm_set1_epi8(b'\n' as i8);
    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` ensures 16 readable bytes;
        // Invariants: SSE2 verified by caller;
        // Postconditions: `mask` has bit `i = 1` iff `bytes[offset + i] == b'\n'`.
        let mask = unsafe {
            let chunk_vec = _mm_loadu_si128(ptr.add(offset).cast::<__m128i>());
            (_mm_movemask_epi8(_mm_cmpeq_epi8(chunk_vec, v_lf)) as u32) & 0xFFFF
        };
        push_newline_mask(offset, mask, out_offsets);
        offset += 16;
    }
    find_newlines_scalar(&bytes[offset..], offset, out_offsets);
}

/// Returns `true` if `bytes` contains `0x00` using 32-byte AVX2 scans.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: `avx2` verified. Invariants: 32-byte loads stay within `bytes`;
/// Postconditions: returns `true` iff `bytes` contains `0x00`.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn contains_zero_avx2(bytes: &[u8]) -> bool {
    let mut offset = 0usize;
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let v_zero = _mm256_setzero_si256();
    while offset + 32 <= len {
        // SAFETY: Preconditions: `offset + 32 <= len` ensures 32 readable bytes;
        // Invariants: AVX2 verified by caller;
        // Postconditions: Returns `true` immediately if any lane is `0x00`.
        let has_nul = unsafe {
            let chunk_vec = _mm256_loadu_si256(ptr.add(offset).cast::<__m256i>());
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk_vec, v_zero)) != 0
        };
        if has_nul {
            return true;
        }
        offset += 32;
    }
    contains_zero_swar(&bytes[offset..])
}

/// Returns `true` if `bytes` contains `0x00` using 16-byte SSE2 scans.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: `sse2` verified. Invariants: 16-byte loads stay within `bytes`;
/// Postconditions: returns `true` iff `bytes` contains `0x00`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn contains_zero_sse2(bytes: &[u8]) -> bool {
    let mut offset = 0usize;
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let v_zero = _mm_setzero_si128();
    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` ensures 16 readable bytes;
        // Invariants: SSE2 verified by caller;
        // Postconditions: Returns `true` immediately if any lane is `0x00`.
        let has_nul = unsafe {
            let chunk_vec = _mm_loadu_si128(ptr.add(offset).cast::<__m128i>());
            _mm_movemask_epi8(_mm_cmpeq_epi8(chunk_vec, v_zero)) != 0
        };
        if has_nul {
            return true;
        }
        offset += 16;
    }
    contains_zero_swar(&bytes[offset..])
}
