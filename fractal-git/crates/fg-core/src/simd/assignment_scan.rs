//! Module: fg-core::simd::assignment_scan — SIMD Assignment Delimiter & Quote Scanner
//! File Path: crates/fg-core/src/simd/assignment_scan.rs
//! Architecture Role: Vectorized AVX2/SSE2 single-pass probe locating the first `=`, first `:`,
//!   and presence of `"` or `'` with scalar fallback for secret/taint prefiltering.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

/// Scans `bytes` for the first `b'='`, first `b':'`, and whether any `b'"'` or `b'\''` exists.
#[must_use]
pub fn scan_assignment_delimiters(bytes: &[u8]) -> (Option<usize>, Option<usize>, bool) {
    if bytes.is_empty() {
        return (None, None, false);
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && bytes.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()` and `bytes.len() >= 32`;
            // Invariants: `bytes` is a valid immutable slice;
            // Postconditions: Returns exact `(first_eq, first_colon, has_quote)` matching scalar scan.
            return unsafe { scan_assignment_delimiters_avx2(bytes) };
        }
        if caps.sse2 && bytes.len() >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via runtime `cpu_caps()` and `bytes.len() >= 16`;
            // Invariants: `bytes` is a valid immutable slice;
            // Postconditions: Returns exact `(first_eq, first_colon, has_quote)` matching scalar scan.
            return unsafe { scan_assignment_delimiters_sse2(bytes) };
        }
    }

    let _ = cpu_caps();
    scan_assignment_delimiters_scalar(bytes)
}

pub(crate) fn scan_assignment_delimiters_scalar(
    bytes: &[u8],
) -> (Option<usize>, Option<usize>, bool) {
    scan_assignment_delimiters_tail(bytes, 0, None, None, false)
}

fn scan_assignment_delimiters_tail(
    tail: &[u8],
    base: usize,
    mut first_eq: Option<usize>,
    mut first_colon: Option<usize>,
    mut has_quote: bool,
) -> (Option<usize>, Option<usize>, bool) {
    for (idx, &byte) in tail.iter().enumerate() {
        match byte {
            b'=' if first_eq.is_none() => first_eq = Some(base + idx),
            b':' if first_colon.is_none() => first_colon = Some(base + idx),
            b'"' | b'\'' => has_quote = true,
            _ => {}
        }
    }
    (first_eq, first_colon, has_quote)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified `avx2` CPU support;
// Invariants: every 32-byte load checks `offset + 32 <= len` before pointer arithmetic;
// Postconditions: returns exact `(first_eq, first_colon, has_quote)` matching scalar scan.
pub(crate) unsafe fn scan_assignment_delimiters_avx2(
    bytes: &[u8],
) -> (Option<usize>, Option<usize>, bool) {
    use std::arch::x86_64::{
        __m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_or_si256,
        _mm256_set1_epi8,
    };

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let mut offset = 0usize;
    let mut first_eq = None;
    let mut first_colon = None;
    let mut has_quote = false;

    let v_eq = _mm256_set1_epi8(b'=' as i8);
    let v_colon = _mm256_set1_epi8(b':' as i8);
    let v_dq = _mm256_set1_epi8(b'"' as i8);
    let v_sq = _mm256_set1_epi8(b'\'' as i8);

    while offset + 32 <= len {
        // SAFETY: Preconditions: `offset + 32 <= len` guarantees 32 readable bytes;
        // Invariants: AVX2 verified by caller;
        // Postconditions: Updates `first_eq`, `first_colon`, `has_quote` across `[offset..offset+32]`.
        unsafe {
            let chunk = _mm256_loadu_si256(ptr.add(offset).cast::<__m256i>());
            if first_eq.is_none() {
                let eq_mask = _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk, v_eq)) as u32;
                if eq_mask != 0 {
                    first_eq = Some(offset + eq_mask.trailing_zeros() as usize);
                }
            }
            if first_colon.is_none() {
                let colon_mask = _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk, v_colon)) as u32;
                if colon_mask != 0 {
                    first_colon = Some(offset + colon_mask.trailing_zeros() as usize);
                }
            }
            if !has_quote {
                let q_cmp = _mm256_or_si256(
                    _mm256_cmpeq_epi8(chunk, v_dq),
                    _mm256_cmpeq_epi8(chunk, v_sq),
                );
                if _mm256_movemask_epi8(q_cmp) != 0 {
                    has_quote = true;
                }
            }
        }
        if first_eq.is_some() && first_colon.is_some() && has_quote {
            return (first_eq, first_colon, true);
        }
        offset += 32;
    }

    scan_assignment_delimiters_tail(&bytes[offset..], offset, first_eq, first_colon, has_quote)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: Preconditions: caller verified `sse2` CPU support;
// Invariants: every 16-byte load checks `offset + 16 <= len` before pointer arithmetic;
// Postconditions: returns exact `(first_eq, first_colon, has_quote)` matching scalar scan.
pub(crate) unsafe fn scan_assignment_delimiters_sse2(
    bytes: &[u8],
) -> (Option<usize>, Option<usize>, bool) {
    use std::arch::x86_64::{
        __m128i, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_or_si128, _mm_set1_epi8,
    };

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let mut offset = 0usize;
    let mut first_eq = None;
    let mut first_colon = None;
    let mut has_quote = false;

    let v_eq = _mm_set1_epi8(b'=' as i8);
    let v_colon = _mm_set1_epi8(b':' as i8);
    let v_dq = _mm_set1_epi8(b'"' as i8);
    let v_sq = _mm_set1_epi8(b'\'' as i8);

    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` guarantees 16 readable bytes;
        // Invariants: SSE2 verified by caller;
        // Postconditions: Updates `first_eq`, `first_colon`, `has_quote` across `[offset..offset+16]`.
        unsafe {
            let chunk = _mm_loadu_si128(ptr.add(offset).cast::<__m128i>());
            if first_eq.is_none() {
                let eq_mask = (_mm_movemask_epi8(_mm_cmpeq_epi8(chunk, v_eq)) as u32) & 0xFFFF;
                if eq_mask != 0 {
                    first_eq = Some(offset + eq_mask.trailing_zeros() as usize);
                }
            }
            if first_colon.is_none() {
                let colon_mask =
                    (_mm_movemask_epi8(_mm_cmpeq_epi8(chunk, v_colon)) as u32) & 0xFFFF;
                if colon_mask != 0 {
                    first_colon = Some(offset + colon_mask.trailing_zeros() as usize);
                }
            }
            if !has_quote {
                let q_cmp = _mm_or_si128(_mm_cmpeq_epi8(chunk, v_dq), _mm_cmpeq_epi8(chunk, v_sq));
                if _mm_movemask_epi8(q_cmp) != 0 {
                    has_quote = true;
                }
            }
        }
        if first_eq.is_some() && first_colon.is_some() && has_quote {
            return (first_eq, first_colon, true);
        }
        offset += 16;
    }

    scan_assignment_delimiters_tail(&bytes[offset..], offset, first_eq, first_colon, has_quote)
}
