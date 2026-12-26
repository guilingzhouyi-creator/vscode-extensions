//! Module: Native Acceleration Kernel — 2-Byte 16-Bucket Teddy Prefilter (`PreflightTeddy16`)
//! Crate: ops-pattern
//! Architecture Role: Hyperscan second-moment bucket dispersion + AVX2/SSSE3/scalar 16-bucket
//!   2-byte nibble-mask multi-pattern prefilter consumed by `ops-pattern` literal matchers.

use super::{has_avx2, has_ssse3};

#[derive(Clone, Copy, Default)]
struct BucketStats {
    lo0: u16,
    hi0: u16,
    lo1: u16,
    hi1: u16,
    count: usize,
}

impl BucketStats {
    #[inline]
    fn current_cost(self) -> u64 {
        u64::from(self.lo0.count_ones())
            * u64::from(self.hi0.count_ones())
            * u64::from(self.lo1.count_ones())
            * u64::from(self.hi1.count_ones())
    }

    #[inline]
    fn cost_with(self, b0: u8, b1: u8) -> u64 {
        let l0 = u64::from((self.lo0 | (1u16 << (b0 & 0x0F))).count_ones());
        let h0 = u64::from((self.hi0 | (1u16 << (b0 >> 4))).count_ones());
        let l1 = u64::from((self.lo1 | (1u16 << (b1 & 0x0F))).count_ones());
        let h1 = u64::from((self.hi1 | (1u16 << (b1 >> 4))).count_ones());
        l0 * h0 * l1 * h1
    }

    #[inline]
    fn add(&mut self, b0: u8, b1: u8) {
        self.lo0 |= 1u16 << (b0 & 0x0F);
        self.hi0 |= 1u16 << (b0 >> 4);
        self.lo1 |= 1u16 << (b1 & 0x0F);
        self.hi1 |= 1u16 << (b1 >> 4);
        self.count += 1;
    }
}

fn select_hs_bucket(stats: &[BucketStats; 16], b0: u8, b1: u8) -> usize {
    let mut best_bucket = 0usize;
    let mut best_key = (u64::MAX, u64::MAX, usize::MAX, usize::MAX);
    for (bucket, &st) in stats.iter().enumerate() {
        let new_cost = st.cost_with(b0, b1);
        let delta = new_cost - st.current_cost();
        let key = (delta, new_cost, st.count, bucket);
        if key < best_key {
            best_key = key;
            best_bucket = bucket;
        }
    }
    best_bucket
}

/// 2-byte 16-bucket Teddy multi-pattern prefilter with HS collision-minimized bucket
/// assignment (`> 16` patterns) and AVX2 / SSSE3 / scalar execution paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightTeddy16 {
    lo0: [u8; 32],
    hi0: [u8; 32],
    lo1: [u8; 32],
    hi1: [u8; 32],
    bucket_offsets: [usize; 17],
    bucket_patterns: Vec<usize>,
}

impl PreflightTeddy16 {
    /// Builds a 16-bucket 2-byte nibble-mask prefilter for `patterns`.
    /// Returns `None` if `patterns` is empty or any pattern has fewer than 2 bytes.
    #[must_use]
    pub fn build(patterns: &[&[u8]]) -> Option<Self> {
        if patterns.is_empty() || patterns.iter().any(|p| p.len() < 2) {
            return None;
        }

        let mut lo0 = [0u8; 32];
        let mut hi0 = [0u8; 32];
        let mut lo1 = [0u8; 32];
        let mut hi1 = [0u8; 32];
        let mut stats = [BucketStats::default(); 16];
        let mut assigned = Vec::with_capacity(patterns.len());
        let mut bucket_counts = [0usize; 16];

        let direct_singletons = patterns.len() <= 16;
        for (idx, pattern) in patterns.iter().enumerate() {
            let b0 = pattern[0];
            let b1 = pattern[1];
            let bucket = if direct_singletons {
                idx
            } else {
                select_hs_bucket(&stats, b0, b1)
            };
            stats[bucket].add(b0, b1);
            bucket_counts[bucket] += 1;
            assigned.push((bucket, idx));

            let half_offset = (bucket >> 3) * 16;
            let bit = 1u8 << (bucket & 7);
            lo0[half_offset + usize::from(b0 & 0x0F)] |= bit;
            hi0[half_offset + usize::from(b0 >> 4)] |= bit;
            lo1[half_offset + usize::from(b1 & 0x0F)] |= bit;
            hi1[half_offset + usize::from(b1 >> 4)] |= bit;
        }

        let mut bucket_offsets = [0usize; 17];
        for b in 0..16 {
            bucket_offsets[b + 1] = bucket_offsets[b] + bucket_counts[b];
        }
        let mut cursors = [0usize; 16];
        cursors.copy_from_slice(&bucket_offsets[..16]);
        let mut bucket_patterns = vec![0usize; patterns.len()];
        for (bucket, pat_idx) in assigned {
            bucket_patterns[cursors[bucket]] = pat_idx;
            cursors[bucket] += 1;
        }

        Some(Self {
            lo0,
            hi0,
            lo1,
            hi1,
            bucket_offsets,
            bucket_patterns,
        })
    }

    /// Returns pattern indices assigned to `bucket` (`0..16`).
    #[inline]
    pub fn bucket_patterns(&self, bucket: usize) -> &[usize] {
        if bucket >= 16 {
            return &[];
        }
        &self.bucket_patterns[self.bucket_offsets[bucket]..self.bucket_offsets[bucket + 1]]
    }

    /// Finds the earliest candidate offset `>= start` and its 16-bit bucket mask.
    #[must_use]
    pub fn find_candidate(&self, haystack: &[u8], start: usize) -> Option<(usize, u16)> {
        if haystack.len() < 2 || start >= haystack.len() - 1 {
            return None;
        }

        #[cfg(target_arch = "x86_64")]
        {
            let remaining = haystack.len() - start;
            if remaining >= 17 {
                if has_avx2() {
                    // SAFETY: Preconditions: `has_avx2()` verified CPU support and `remaining >= 17`;
                    // Invariants: `start < haystack.len() - 1`;
                    // Postconditions: Returns earliest `(offset, u16_bucket_mask)` or `None`.
                    return unsafe { self.find_candidate_avx2(haystack, start) };
                }
                if has_ssse3() {
                    // SAFETY: Preconditions: `has_ssse3()` verified CPU support and `remaining >= 17`;
                    // Invariants: `start < haystack.len() - 1`;
                    // Postconditions: Returns earliest `(offset, u16_bucket_mask)` or `None`.
                    return unsafe { self.find_candidate_ssse3(haystack, start) };
                }
            }
        }

        self.find_candidate_scalar(haystack, start)
    }

    #[inline]
    pub(crate) fn bucket_mask_at(&self, haystack: &[u8], pos: usize) -> u16 {
        let b0 = haystack[pos];
        let b1 = haystack[pos + 1];
        let lo_0 = usize::from(b0 & 0x0F);
        let hi_0 = usize::from(b0 >> 4);
        let lo_1 = usize::from(b1 & 0x0F);
        let hi_1 = usize::from(b1 >> 4);
        let mask_low = self.lo0[lo_0] & self.hi0[hi_0] & self.lo1[lo_1] & self.hi1[hi_1];
        let mask_high =
            self.lo0[16 + lo_0] & self.hi0[16 + hi_0] & self.lo1[16 + lo_1] & self.hi1[16 + hi_1];
        u16::from(mask_low) | (u16::from(mask_high) << 8)
    }

    pub(crate) fn find_candidate_scalar(
        &self,
        haystack: &[u8],
        start: usize,
    ) -> Option<(usize, u16)> {
        let end = haystack.len().saturating_sub(1);
        for pos in start..end {
            let mask = self.bucket_mask_at(haystack, pos);
            if mask != 0 {
                return Some((pos, mask));
            }
        }
        None
    }
}

#[path = "teddy16_simd.rs"]
mod teddy16_simd;
