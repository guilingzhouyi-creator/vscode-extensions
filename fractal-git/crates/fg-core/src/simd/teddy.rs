//! Module: fg-core::simd::teddy — Teddy 2-Byte SIMD Multi-Pattern Prefilter
//! File Path: crates/fg-core/src/simd/teddy.rs
//! Architecture Role: 8-bucket nibble-mask `pshufb` multi-pattern prefilter accelerated
//!   with AVX2 32B and SSSE3 16B scans plus scalar fallback.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

/// 2-byte nibble-mask Teddy multi-pattern prefilter supporting up to 8 buckets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeddyPrefilter {
    lo0: [u8; 16],
    hi0: [u8; 16],
    lo1: [u8; 16],
    hi1: [u8; 16],
}

impl TeddyPrefilter {
    /// Builds a 2-byte nibble-mask prefilter for `patterns`, returning `None` if `patterns`
    /// is empty or any pattern has fewer than 2 bytes.
    #[must_use]
    pub fn build(patterns: &[&[u8]]) -> Option<Self> {
        if patterns.is_empty() || patterns.iter().any(|pattern| pattern.len() < 2) {
            return None;
        }
        let mut lo0 = [0u8; 16];
        let mut hi0 = [0u8; 16];
        let mut lo1 = [0u8; 16];
        let mut hi1 = [0u8; 16];

        for (idx, pattern) in patterns.iter().enumerate() {
            let bucket_bit = 1u8 << (idx & 7);
            let b0 = pattern[0];
            let b1 = pattern[1];
            lo0[usize::from(b0 & 0x0F)] |= bucket_bit;
            hi0[usize::from(b0 >> 4)] |= bucket_bit;
            lo1[usize::from(b1 & 0x0F)] |= bucket_bit;
            hi1[usize::from(b1 >> 4)] |= bucket_bit;
        }

        Some(Self { lo0, hi0, lo1, hi1 })
    }

    /// Finds the first candidate offset `>= start` and its non-zero 8-bit bucket mask.
    #[must_use]
    pub fn find_candidate(&self, haystack: &[u8], start: usize) -> Option<(usize, u8)> {
        if haystack.len() < 2 || start >= haystack.len() - 1 {
            return None;
        }

        #[cfg(target_arch = "x86_64")]
        {
            let caps = cpu_caps();
            let remaining = haystack.len() - start;
            if caps.avx2 && remaining >= 33 {
                // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()` and `remaining >= 33`;
                // Invariants: `start < haystack.len() - 1`;
                // Postconditions: Returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
                return unsafe { self.find_candidate_avx2(haystack, start) };
            }
            if caps.ssse3 && remaining >= 17 {
                // SAFETY: Preconditions: `caps.ssse3` verified via runtime `cpu_caps()` and `remaining >= 17`;
                // Invariants: `start < haystack.len() - 1`;
                // Postconditions: Returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
                return unsafe { self.find_candidate_ssse3(haystack, start) };
            }
        }

        let _ = cpu_caps();
        #[cfg(target_arch = "aarch64")]
        if cpu_caps().neon && haystack.len() - start >= 17 {
            // SAFETY: Preconditions: `cpu_caps().neon` verified and `remaining >= 17`;
            // Invariants: `start < haystack.len() - 1`;
            // Postconditions: Returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
            return unsafe { self.find_candidate_neon(haystack, start) };
        }
        self.find_candidate_scalar(haystack, start)
    }

    #[inline]
    fn bucket_mask_at(&self, haystack: &[u8], pos: usize) -> u8 {
        let b0 = haystack[pos];
        let b1 = haystack[pos + 1];
        let m0 = self.lo0[usize::from(b0 & 0x0F)] & self.hi0[usize::from(b0 >> 4)];
        let m1 = self.lo1[usize::from(b1 & 0x0F)] & self.hi1[usize::from(b1 >> 4)];
        m0 & m1
    }

    pub(crate) fn find_candidate_scalar(
        &self,
        haystack: &[u8],
        start: usize,
    ) -> Option<(usize, u8)> {
        let end = haystack.len().saturating_sub(1);
        for pos in start..end {
            let mask = self.bucket_mask_at(haystack, pos);
            if mask != 0 {
                return Some((pos, mask));
            }
        }
        None
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    // SAFETY: Preconditions: caller verified `avx2` CPU support and `pos < haystack.len() - 1`;
    // Invariants: every 32-byte load checks `pos + 33 <= haystack.len()` before pointer arithmetic;
    // Postconditions: returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
    unsafe fn find_candidate_avx2(&self, haystack: &[u8], mut pos: usize) -> Option<(usize, u8)> {
        use std::arch::x86_64::{
            __m128i, __m256i, _mm256_and_si256, _mm256_broadcastsi128_si256, _mm256_cmpeq_epi8,
            _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_set1_epi8, _mm256_setzero_si256,
            _mm256_shuffle_epi8, _mm256_srli_epi16, _mm_loadu_si128,
        };

        let ptr = haystack.as_ptr();
        let len = haystack.len();
        // SAFETY: Preconditions: AVX2 verified by caller and each table is 16 readable bytes;
        // Invariants: Broadcasts each 16-byte nibble mask into both 128-bit lanes;
        // Postconditions: Table vectors initialized for 32B `pshufb` lookup.
        let (lo0_v, hi0_v, lo1_v, hi1_v, v_0f, v_zero) = unsafe {
            (
                _mm256_broadcastsi128_si256(_mm_loadu_si128(self.lo0.as_ptr().cast::<__m128i>())),
                _mm256_broadcastsi128_si256(_mm_loadu_si128(self.hi0.as_ptr().cast::<__m128i>())),
                _mm256_broadcastsi128_si256(_mm_loadu_si128(self.lo1.as_ptr().cast::<__m128i>())),
                _mm256_broadcastsi128_si256(_mm_loadu_si128(self.hi1.as_ptr().cast::<__m128i>())),
                _mm256_set1_epi8(0x0F),
                _mm256_setzero_si256(),
            )
        };

        while pos + 33 <= len {
            // SAFETY: Preconditions: `pos + 33 <= len` guarantees `pos..pos+32` and `pos+1..pos+33` are readable;
            // Invariants: AVX2 verified by caller and nibble indices stay within `0..=15`;
            // Postconditions: `nz_mask` has bit `i = 1` iff candidate bucket mask at `pos + i` is non-zero.
            let nz_mask = unsafe {
                let v0 = _mm256_loadu_si256(ptr.add(pos).cast::<__m256i>());
                let v1 = _mm256_loadu_si256(ptr.add(pos + 1).cast::<__m256i>());
                let m0 = _mm256_and_si256(
                    _mm256_shuffle_epi8(lo0_v, _mm256_and_si256(v0, v_0f)),
                    _mm256_shuffle_epi8(hi0_v, _mm256_and_si256(_mm256_srli_epi16(v0, 4), v_0f)),
                );
                let m1 = _mm256_and_si256(
                    _mm256_shuffle_epi8(lo1_v, _mm256_and_si256(v1, v_0f)),
                    _mm256_shuffle_epi8(hi1_v, _mm256_and_si256(_mm256_srli_epi16(v1, 4), v_0f)),
                );
                let cand = _mm256_and_si256(m0, m1);
                !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(cand, v_zero)) as u32)
            };
            if nz_mask != 0 {
                let hit = pos + nz_mask.trailing_zeros() as usize;
                return Some((hit, self.bucket_mask_at(haystack, hit)));
            }
            pos += 32;
        }
        self.find_candidate_scalar(haystack, pos)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "ssse3")]
    // SAFETY: Preconditions: caller verified `ssse3` CPU support and `pos < haystack.len() - 1`;
    // Invariants: every 16-byte load checks `pos + 17 <= haystack.len()` before pointer arithmetic;
    // Postconditions: returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
    unsafe fn find_candidate_ssse3(&self, haystack: &[u8], mut pos: usize) -> Option<(usize, u8)> {
        use std::arch::x86_64::{
            __m128i, _mm_and_si128, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8,
            _mm_set1_epi8, _mm_setzero_si128, _mm_shuffle_epi8, _mm_srli_epi16,
        };

        let ptr = haystack.as_ptr();
        let len = haystack.len();
        // SAFETY: Preconditions: SSSE3 verified by caller and each table is 16 readable bytes;
        // Invariants: Loads 16-byte nibble mask tables into XMM registers;
        // Postconditions: Table vectors initialized for 16B `pshufb` lookup.
        let (lo0_v, hi0_v, lo1_v, hi1_v, v_0f, v_zero) = unsafe {
            (
                _mm_loadu_si128(self.lo0.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.hi0.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.lo1.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.hi1.as_ptr().cast::<__m128i>()),
                _mm_set1_epi8(0x0F),
                _mm_setzero_si128(),
            )
        };

        while pos + 17 <= len {
            // SAFETY: Preconditions: `pos + 17 <= len` guarantees `pos..pos+16` and `pos+1..pos+17` are readable;
            // Invariants: SSSE3 verified by caller and nibble indices stay within `0..=15`;
            // Postconditions: `nz_mask` has bit `i = 1` iff candidate bucket mask at `pos + i` is non-zero.
            let nz_mask = unsafe {
                let v0 = _mm_loadu_si128(ptr.add(pos).cast::<__m128i>());
                let v1 = _mm_loadu_si128(ptr.add(pos + 1).cast::<__m128i>());
                let m0 = _mm_and_si128(
                    _mm_shuffle_epi8(lo0_v, _mm_and_si128(v0, v_0f)),
                    _mm_shuffle_epi8(hi0_v, _mm_and_si128(_mm_srli_epi16(v0, 4), v_0f)),
                );
                let m1 = _mm_and_si128(
                    _mm_shuffle_epi8(lo1_v, _mm_and_si128(v1, v_0f)),
                    _mm_shuffle_epi8(hi1_v, _mm_and_si128(_mm_srli_epi16(v1, 4), v_0f)),
                );
                let cand = _mm_and_si128(m0, m1);
                ((!_mm_movemask_epi8(_mm_cmpeq_epi8(cand, v_zero))) as u32) & 0xFFFF
            };
            if nz_mask != 0 {
                let hit = pos + nz_mask.trailing_zeros() as usize;
                return Some((hit, self.bucket_mask_at(haystack, hit)));
            }
            pos += 16;
        }
        self.find_candidate_scalar(haystack, pos)
    }

    #[cfg(target_arch = "aarch64")]
    #[target_feature(enable = "neon")]
    // SAFETY: Preconditions: caller verified `neon` support and `pos < haystack.len() - 1`;
    // Invariants: every 16B load checks `pos + 17 <= len`;
    // Postconditions: returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
    unsafe fn find_candidate_neon(&self, haystack: &[u8], mut pos: usize) -> Option<(usize, u8)> {
        use std::arch::aarch64::{
            vandq_u8, vdupq_n_u8, vld1q_u8, vmaxvq_u8, vqtbl1q_u8, vshrq_n_u8,
        };

        let ptr = haystack.as_ptr();
        let len = haystack.len();
        // SAFETY: Preconditions: NEON verified and LUT arrays are 16 readable bytes;
        // Invariants: 16B table loads stay inside `lo0/hi0/lo1/hi1`;
        // Postconditions: LUT vectors loaded for nibble lookups.
        let (lo0_v, hi0_v, lo1_v, hi1_v, v_0f) = unsafe {
            (
                vld1q_u8(self.lo0.as_ptr()),
                vld1q_u8(self.hi0.as_ptr()),
                vld1q_u8(self.lo1.as_ptr()),
                vld1q_u8(self.hi1.as_ptr()),
                vdupq_n_u8(0x0F),
            )
        };
        while pos + 17 <= len {
            // SAFETY: Preconditions: `pos + 17 <= len` keeps both `pos` and `pos + 1` loads in bounds;
            // Invariants: nibble indices stay within `0..=15`;
            // Postconditions: checks if any lane in `[pos..pos+16]` produced non-zero candidate mask.
            let any_hit = unsafe {
                let v0 = vld1q_u8(ptr.add(pos));
                let v1 = vld1q_u8(ptr.add(pos + 1));
                let m0 = vandq_u8(
                    vqtbl1q_u8(lo0_v, vandq_u8(v0, v_0f)),
                    vqtbl1q_u8(hi0_v, vshrq_n_u8::<4>(v0)),
                );
                let m1 = vandq_u8(
                    vqtbl1q_u8(lo1_v, vandq_u8(v1, v_0f)),
                    vqtbl1q_u8(hi1_v, vshrq_n_u8::<4>(v1)),
                );
                vmaxvq_u8(vandq_u8(m0, m1)) != 0
            };
            if any_hit {
                for offset in pos..(pos + 16) {
                    let mask = self.bucket_mask_at(haystack, offset);
                    if mask != 0 {
                        return Some((offset, mask));
                    }
                }
            }
            pos += 16;
        }
        self.find_candidate_scalar(haystack, pos)
    }
}

#[cfg(test)]
#[path = "teddy_tests.rs"]
mod tests;
