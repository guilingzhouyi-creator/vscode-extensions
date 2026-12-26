//! Module: fg-core::simd::text_scan_x86 — x86_64 AVX2 & SSE2 Newline & NUL Scanners
//! File Path: crates/fg-core/src/simd/text_scan_x86.rs
//! Architecture Role: 32B AVX2 and 16B SSE2 kernels for newline offset extraction and NUL sniffing.
//! Domain Governance Rules: FGT-PRF-001, FGT-SAF-001.

use std::arch::x86_64::{
    __m128i, __m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8,
    _mm256_set1_epi8, _mm256_setzero_si256, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8,
    _mm_set1_epi8, _mm_setzero_si128,
};

use super::{
    contains_zero_swar, find_byte_swar, find_newlines_scalar, push_newline_mask, rfind_byte_swar,
};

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

/// Returns the first byte offset equal to `needle` using 32-byte AVX2 scans.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime before calling.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn find_byte_avx2(bytes: &[u8], needle: u8) -> Option<usize> {
    let mut offset = 0usize;
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let v_needle = _mm256_set1_epi8(needle as i8);
    while offset + 32 <= len {
        // SAFETY: Preconditions: `offset + 32 <= len` and caller verified AVX2;
        // Invariants: unaligned 32-byte load stays within `bytes`;
        // Postconditions: returns exact lowest matching index if any lane matches `needle`.
        let mask = unsafe {
            let chunk_vec = _mm256_loadu_si256(ptr.add(offset).cast::<__m256i>());
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk_vec, v_needle)) as u32
        };
        if mask != 0 {
            return Some(offset + mask.trailing_zeros() as usize);
        }
        offset += 32;
    }
    find_byte_swar(&bytes[offset..], needle).map(|rel| offset + rel)
}

/// Returns the first byte offset equal to `needle` using 16-byte SSE2 scans.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime before calling.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn find_byte_sse2(bytes: &[u8], needle: u8) -> Option<usize> {
    let mut offset = 0usize;
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    let v_needle = _mm_set1_epi8(needle as i8);
    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` and caller verified SSE2;
        // Invariants: unaligned 16-byte load stays within `bytes`;
        // Postconditions: returns exact lowest matching index if any lane matches `needle`.
        let mask = unsafe {
            let chunk_vec = _mm_loadu_si128(ptr.add(offset).cast::<__m128i>());
            (_mm_movemask_epi8(_mm_cmpeq_epi8(chunk_vec, v_needle)) as u32) & 0xFFFF
        };
        if mask != 0 {
            return Some(offset + mask.trailing_zeros() as usize);
        }
        offset += 16;
    }
    find_byte_swar(&bytes[offset..], needle).map(|rel| offset + rel)
}

/// Returns the last byte offset equal to `needle` using 32-byte AVX2 reverse scans.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime before calling.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn rfind_byte_avx2(bytes: &[u8], needle: u8) -> Option<usize> {
    let mut pos = bytes.len();
    let ptr = bytes.as_ptr();
    let v_needle = _mm256_set1_epi8(needle as i8);
    while pos >= 32 {
        pos -= 32;
        // SAFETY: Preconditions: `pos + 32 <= bytes.len()` and caller verified AVX2;
        // Invariants: reverse walk guarantees `pos..pos+32` is in bounds;
        // Postconditions: returns highest index where `bytes[idx] == needle`.
        let mask = unsafe {
            let chunk_vec = _mm256_loadu_si256(ptr.add(pos).cast::<__m256i>());
            _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk_vec, v_needle)) as u32
        };
        if mask != 0 {
            return Some(pos + 31 - mask.leading_zeros() as usize);
        }
    }
    rfind_byte_swar(&bytes[..pos], needle)
}

/// Returns the last byte offset equal to `needle` using 16-byte SSE2 reverse scans.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime before calling.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn rfind_byte_sse2(bytes: &[u8], needle: u8) -> Option<usize> {
    let mut pos = bytes.len();
    let ptr = bytes.as_ptr();
    let v_needle = _mm_set1_epi8(needle as i8);
    while pos >= 16 {
        pos -= 16;
        // SAFETY: Preconditions: `pos + 16 <= bytes.len()` and caller verified SSE2;
        // Invariants: reverse walk guarantees `pos..pos+16` is in bounds;
        // Postconditions: returns highest index where `bytes[idx] == needle`.
        let mask = unsafe {
            let chunk_vec = _mm_loadu_si128(ptr.add(pos).cast::<__m128i>());
            (_mm_movemask_epi8(_mm_cmpeq_epi8(chunk_vec, v_needle)) as u32) & 0xFFFF
        };
        if mask != 0 {
            return Some(pos + 31 - mask.leading_zeros() as usize);
        }
    }
    rfind_byte_swar(&bytes[..pos], needle)
}
