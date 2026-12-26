//! Module: fg-core::simd::cmp_x86 — x86_64 AVX2 & SSE2 Prefix/Suffix Kernels
//! File Path: crates/fg-core/src/simd/cmp_x86.rs
//! Architecture Role: 32B AVX2 and 16B SSE2 kernels for longest common prefix and suffix.
//! Domain Governance Rules: FGT-PRF-001, FGT-SAF-001.

use std::arch::x86_64::{
    __m128i, __m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8, _mm_cmpeq_epi8,
    _mm_loadu_si128, _mm_movemask_epi8,
};

use super::{common_prefix_swar, common_suffix_swar};

/// Computes common prefix length up to `limit` using 32-byte AVX2 comparisons.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime and ensure `limit <= a.len().min(b.len())`.
/// SAFETY: Preconditions: `avx2` verified & `limit <= min`. Invariants: 32B loads stay in bounds;
/// Postconditions: returns exact longest common prefix length up to `limit`.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn common_prefix_avx2(a: &[u8], b: &[u8], limit: usize) -> usize {
    let mut offset = 0usize;
    let ptr_a = a.as_ptr();
    let ptr_b = b.as_ptr();
    while offset + 32 <= limit {
        // SAFETY: Preconditions: `offset + 32 <= limit <= a.len().min(b.len())` and AVX2 verified;
        // Invariants: Unaligned 32-byte loads stay strictly within `a` and `b`;
        // Postconditions: Returns on first mismatching byte or advances `offset` by 32.
        let diff = unsafe {
            let va = _mm256_loadu_si256(ptr_a.add(offset).cast::<__m256i>());
            let vb = _mm256_loadu_si256(ptr_b.add(offset).cast::<__m256i>());
            !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(va, vb)) as u32)
        };
        if diff != 0 {
            return offset + diff.trailing_zeros() as usize;
        }
        offset += 32;
    }
    offset + common_prefix_swar(&a[offset..limit], &b[offset..limit])
}

/// Computes common prefix length up to `limit` using 16-byte SSE2 comparisons.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime and ensure `limit <= a.len().min(b.len())`.
/// SAFETY: Preconditions: `sse2` verified & `limit <= min`. Invariants: 16B loads stay in bounds;
/// Postconditions: returns exact longest common prefix length up to `limit`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn common_prefix_sse2(a: &[u8], b: &[u8], limit: usize) -> usize {
    let mut offset = 0usize;
    let ptr_a = a.as_ptr();
    let ptr_b = b.as_ptr();
    while offset + 16 <= limit {
        // SAFETY: Preconditions: `offset + 16 <= limit <= a.len().min(b.len())` and SSE2 verified;
        // Invariants: Unaligned 16-byte loads stay strictly within `a` and `b`;
        // Postconditions: Returns on first mismatching byte or advances `offset` by 16.
        let diff = unsafe {
            let va = _mm_loadu_si128(ptr_a.add(offset).cast::<__m128i>());
            let vb = _mm_loadu_si128(ptr_b.add(offset).cast::<__m128i>());
            (!_mm_movemask_epi8(_mm_cmpeq_epi8(va, vb))) as u16
        };
        if diff != 0 {
            return offset + diff.trailing_zeros() as usize;
        }
        offset += 16;
    }
    offset + common_prefix_swar(&a[offset..limit], &b[offset..limit])
}

/// Computes common suffix length up to `limit` using 32-byte AVX2 comparisons.
///
/// # Safety
/// Caller must verify `avx2` CPU feature support at runtime and ensure `limit <= a.len().min(b.len())`.
/// SAFETY: Preconditions: `avx2` verified & `limit <= min`. Invariants: rev loads stay in bounds;
/// Postconditions: returns exact longest common suffix length up to `limit`.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn common_suffix_avx2(a: &[u8], b: &[u8], limit: usize) -> usize {
    let mut matched = 0usize;
    let ptr_a = a.as_ptr();
    let ptr_b = b.as_ptr();
    let a_len = a.len();
    let b_len = b.len();
    while matched + 32 <= limit {
        let a_idx = a_len - matched - 32;
        let b_idx = b_len - matched - 32;
        // SAFETY: Preconditions: `matched + 32 <= limit` ensures `a_idx + 32 <= a_len` and `b_idx + 32 <= b_len`;
        // Invariants: AVX2 feature verified by caller and loads stay within slice bounds;
        // Postconditions: Returns exact trailing match count on mismatch or advances `matched` by 32.
        let diff = unsafe {
            let va = _mm256_loadu_si256(ptr_a.add(a_idx).cast::<__m256i>());
            let vb = _mm256_loadu_si256(ptr_b.add(b_idx).cast::<__m256i>());
            !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(va, vb)) as u32)
        };
        if diff != 0 {
            return matched + diff.leading_zeros() as usize;
        }
        matched += 32;
    }
    matched
        + common_suffix_swar(
            &a[a_len - limit..a_len - matched],
            &b[b_len - limit..b_len - matched],
        )
}

/// Computes common suffix length up to `limit` using 16-byte SSE2 comparisons.
///
/// # Safety
/// Caller must verify `sse2` CPU feature support at runtime and ensure `limit <= a.len().min(b.len())`.
/// SAFETY: Preconditions: `sse2` verified & `limit <= min`. Invariants: rev loads stay in bounds;
/// Postconditions: returns exact longest common suffix length up to `limit`.
#[target_feature(enable = "sse2")]
pub(super) unsafe fn common_suffix_sse2(a: &[u8], b: &[u8], limit: usize) -> usize {
    let mut matched = 0usize;
    let ptr_a = a.as_ptr();
    let ptr_b = b.as_ptr();
    let a_len = a.len();
    let b_len = b.len();
    while matched + 16 <= limit {
        let a_idx = a_len - matched - 16;
        let b_idx = b_len - matched - 16;
        // SAFETY: Preconditions: `matched + 16 <= limit` ensures `a_idx + 16 <= a_len` and `b_idx + 16 <= b_len`;
        // Invariants: SSE2 feature verified by caller and loads stay within slice bounds;
        // Postconditions: Returns exact trailing match count on mismatch or advances `matched` by 16.
        let diff = unsafe {
            let va = _mm_loadu_si128(ptr_a.add(a_idx).cast::<__m128i>());
            let vb = _mm_loadu_si128(ptr_b.add(b_idx).cast::<__m128i>());
            (!_mm_movemask_epi8(_mm_cmpeq_epi8(va, vb))) as u16
        };
        if diff != 0 {
            return matched + diff.leading_zeros() as usize;
        }
        matched += 16;
    }
    matched
        + common_suffix_swar(
            &a[a_len - limit..a_len - matched],
            &b[b_len - limit..b_len - matched],
        )
}
