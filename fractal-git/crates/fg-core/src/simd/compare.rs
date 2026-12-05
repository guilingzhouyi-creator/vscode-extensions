//! Module: fg-core::simd::cmp — 32B SIMD Common Prefix & Suffix Length
//! File Path: crates/fg-core/src/simd/cmp.rs
//! Architecture Role: Computes longest common prefix and suffix lengths using AVX2 32B,
//!   SSE2 16B, and 64-bit SWAR fallback.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

#[cfg(target_arch = "x86_64")]
#[path = "compare_intel.rs"]
mod x86;

/// Returns the length in bytes of the longest common prefix of `a` and `b`.
#[must_use]
pub fn common_prefix_len_simd(a: &[u8], b: &[u8]) -> usize {
    let limit = a.len().min(b.len());
    if limit == 0 {
        return 0;
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && limit >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()`;
            // Invariants: `a` and `b` both have at least `limit` readable bytes;
            // Postconditions: Returns exact common prefix length up to `limit`.
            return unsafe { x86::common_prefix_avx2(a, b, limit) };
        }
        if caps.sse2 && limit >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via runtime `cpu_caps()`;
            // Invariants: `a` and `b` both have at least `limit` readable bytes;
            // Postconditions: Returns exact common prefix length up to `limit`.
            return unsafe { x86::common_prefix_sse2(a, b, limit) };
        }
    }

    let _ = cpu_caps();
    #[cfg(target_arch = "aarch64")]
    if cpu_caps().neon && limit >= 16 {
        // SAFETY: Preconditions: `cpu_caps().neon` verified and `a`/`b` have `limit >= 16` bytes;
        // Invariants: 16-byte loads stay strictly within `limit`;
        // Postconditions: Returns exact common prefix length up to `limit`.
        return unsafe { common_prefix_neon(a, b, limit) };
    }
    common_prefix_swar(a, b)
}

/// Returns the length in bytes of the longest common suffix of `a` and `b`.
#[must_use]
pub fn common_suffix_len_simd(a: &[u8], b: &[u8]) -> usize {
    let limit = a.len().min(b.len());
    if limit == 0 {
        return 0;
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && limit >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()`;
            // Invariants: `a` and `b` both have at least `limit` readable bytes;
            // Postconditions: Returns exact common suffix length up to `limit`.
            return unsafe { x86::common_suffix_avx2(a, b, limit) };
        }
        if caps.sse2 && limit >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via runtime `cpu_caps()`;
            // Invariants: `a` and `b` both have at least `limit` readable bytes;
            // Postconditions: Returns exact common suffix length up to `limit`.
            return unsafe { x86::common_suffix_sse2(a, b, limit) };
        }
    }

    let _ = cpu_caps();
    #[cfg(target_arch = "aarch64")]
    if cpu_caps().neon && limit >= 16 {
        // SAFETY: Preconditions: `cpu_caps().neon` verified and `a`/`b` have `limit >= 16` bytes;
        // Invariants: 16-byte loads stay strictly within `limit`;
        // Postconditions: Returns exact common suffix length up to `limit`.
        return unsafe { common_suffix_neon(a, b, limit) };
    }
    common_suffix_swar(a, b)
}

pub(super) fn common_prefix_swar(a: &[u8], b: &[u8]) -> usize {
    let limit = a.len().min(b.len());
    let mut offset = 0usize;
    let (chunks_a, _) = a[..limit].as_chunks::<8>();
    let (chunks_b, _) = b[..limit].as_chunks::<8>();
    for (word_a, word_b) in chunks_a.iter().zip(chunks_b.iter()) {
        let diff = u64::from_le_bytes(*word_a) ^ u64::from_le_bytes(*word_b);
        if diff != 0 {
            return offset + (diff.trailing_zeros() / 8) as usize;
        }
        offset += 8;
    }
    while offset < limit && a[offset] == b[offset] {
        offset += 1;
    }
    offset
}

pub(super) fn common_suffix_swar(a: &[u8], b: &[u8]) -> usize {
    let a_len = a.len();
    let b_len = b.len();
    let limit = a_len.min(b_len);
    let mut matched = 0usize;
    while matched + 8 <= limit {
        let a_idx = a_len - matched - 8;
        let b_idx = b_len - matched - 8;
        let word_a = u64::from_le_bytes(a[a_idx..a_idx + 8].try_into().unwrap_or([0; 8]));
        let word_b = u64::from_le_bytes(b[b_idx..b_idx + 8].try_into().unwrap_or([0; 8]));
        let diff = word_a ^ word_b;
        if diff != 0 {
            return matched + (diff.leading_zeros() / 8) as usize;
        }
        matched += 8;
    }
    while matched < limit && a[a_len - 1 - matched] == b[b_len - 1 - matched] {
        matched += 1;
    }
    matched
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
// SAFETY: Preconditions: caller verified `neon` support and `limit <= a.len().min(b.len())`;
// Invariants: 16-byte loads check `offset + 16 <= limit`;
// Postconditions: returns exact common prefix length up to `limit`.
unsafe fn common_prefix_neon(a: &[u8], b: &[u8], limit: usize) -> usize {
    use std::arch::aarch64::{vceqq_u8, vld1q_u8, vminvq_u8};
    let mut offset = 0usize;
    while offset + 16 <= limit {
        // SAFETY: Preconditions: `offset + 16 <= limit <= a.len().min(b.len())`;
        // Invariants: unaligned 16B loads stay in bounds;
        // Postconditions: detects mismatch inside 16-byte lane.
        let all_equal = unsafe {
            let va = vld1q_u8(a.as_ptr().add(offset));
            let vb = vld1q_u8(b.as_ptr().add(offset));
            vminvq_u8(vceqq_u8(va, vb)) == 0xFF
        };
        if !all_equal {
            break;
        }
        offset += 16;
    }
    offset + common_prefix_swar(&a[offset..limit], &b[offset..limit])
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
// SAFETY: Preconditions: caller verified `neon` support and `limit <= a.len().min(b.len())`;
// Invariants: 16-byte tail loads check `matched + 16 <= limit`;
// Postconditions: returns exact common suffix length up to `limit`.
unsafe fn common_suffix_neon(a: &[u8], b: &[u8], limit: usize) -> usize {
    use std::arch::aarch64::{vceqq_u8, vld1q_u8, vminvq_u8};
    let a_len = a.len();
    let b_len = b.len();
    let mut matched = 0usize;
    while matched + 16 <= limit {
        let a_idx = a_len - matched - 16;
        let b_idx = b_len - matched - 16;
        // SAFETY: Preconditions: `matched + 16 <= limit <= a_len.min(b_len)`;
        // Invariants: unaligned 16B loads stay in bounds;
        // Postconditions: detects suffix mismatch inside 16-byte lane.
        let all_equal = unsafe {
            let va = vld1q_u8(a.as_ptr().add(a_idx));
            let vb = vld1q_u8(b.as_ptr().add(b_idx));
            vminvq_u8(vceqq_u8(va, vb)) == 0xFF
        };
        if !all_equal {
            break;
        }
        matched += 16;
    }
    matched + common_suffix_swar(&a[..a_len - matched], &b[..b_len - matched])
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
