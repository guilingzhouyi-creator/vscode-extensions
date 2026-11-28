//! Module: fg-core::simd::fat_teddy — Fat Teddy 16-Bucket SIMD Prefilter & Delimiter Scanner
//! File Path: crates/fg-core/src/simd/fat_teddy.rs
//! Architecture Role: 16-bucket nibble-mask `pshufb` multi-pattern prefilter (`u16` candidate mask)
//!   with Hyperscan second-moment greedy bucket assignment, AVX2 16B simultaneous 16-bucket scan,
//!   SSSE3 two-half 16B scan, scalar fallback, and SIMD assignment-delimiter scanner.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

const FAT_TEDDY_BUCKETS: usize = 16;

/// 2-byte nibble-mask Fat Teddy multi-pattern prefilter supporting up to 16 buckets (`u16` mask).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatTeddyPrefilter {
    lo0: [u8; 32],
    hi0: [u8; 32],
    lo1: [u8; 32],
    hi1: [u8; 32],
}

#[derive(Default)]
struct BucketMomentState {
    lo0_mask: [u16; FAT_TEDDY_BUCKETS],
    hi0_mask: [u16; FAT_TEDDY_BUCKETS],
    lo1_mask: [u16; FAT_TEDDY_BUCKETS],
    hi1_mask: [u16; FAT_TEDDY_BUCKETS],
    counts: [u32; FAT_TEDDY_BUCKETS],
    products: [u32; FAT_TEDDY_BUCKETS],
}

impl BucketMomentState {
    fn select_best_bucket(&self, b0: u8, b1: u8) -> usize {
        let lo0_bit = 1u16 << (b0 & 0x0F);
        let hi0_bit = 1u16 << (b0 >> 4);
        let lo1_bit = 1u16 << (b1 & 0x0F);
        let hi1_bit = 1u16 << (b1 >> 4);

        let mut best_bucket = 0usize;
        let mut best_key = (u32::MAX, u32::MAX, u32::MAX, usize::MAX);

        for bucket in 0..FAT_TEDDY_BUCKETS {
            let new_prod = (self.lo0_mask[bucket] | lo0_bit).count_ones()
                * (self.hi0_mask[bucket] | hi0_bit).count_ones()
                * (self.lo1_mask[bucket] | lo1_bit).count_ones()
                * (self.hi1_mask[bucket] | hi1_bit).count_ones();
            let old_prod = self.products[bucket];
            let delta = new_prod.saturating_sub(old_prod);
            let key = (delta, new_prod, self.counts[bucket], bucket);
            if key < best_key {
                best_key = key;
                best_bucket = bucket;
                if delta == 0 && old_prod <= 1 {
                    break;
                }
            }
        }
        best_bucket
    }

    fn record_assignment(&mut self, bucket: usize, b0: u8, b1: u8) {
        self.lo0_mask[bucket] |= 1u16 << (b0 & 0x0F);
        self.hi0_mask[bucket] |= 1u16 << (b0 >> 4);
        self.lo1_mask[bucket] |= 1u16 << (b1 & 0x0F);
        self.hi1_mask[bucket] |= 1u16 << (b1 >> 4);
        self.counts[bucket] = self.counts[bucket].saturating_add(1);
        self.products[bucket] = self.lo0_mask[bucket].count_ones()
            * self.hi0_mask[bucket].count_ones()
            * self.lo1_mask[bucket].count_ones()
            * self.hi1_mask[bucket].count_ones();
    }
}

impl FatTeddyPrefilter {
    /// Builds a 16-bucket 2-byte nibble-mask prefilter for `patterns`, returning `None` if
    /// `patterns` is empty or any pattern has fewer than 2 bytes.
    #[must_use]
    pub fn build(patterns: &[&[u8]]) -> Option<Self> {
        Self::build_inner(patterns, None)
    }

    /// Builds a 16-bucket prefilter and records each pattern's assigned bucket (`0..16`).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn build_with_buckets(patterns: &[&[u8]]) -> Option<(Self, Vec<u8>)> {
        let mut buckets = Vec::with_capacity(patterns.len());
        let prefilter = Self::build_inner(patterns, Some(&mut buckets))?;
        Some((prefilter, buckets))
    }

    fn build_inner(patterns: &[&[u8]], mut out_buckets: Option<&mut Vec<u8>>) -> Option<Self> {
        if patterns.is_empty() || patterns.iter().any(|pattern| pattern.len() < 2) {
            return None;
        }
        let mut lo0 = [0u8; 32];
        let mut hi0 = [0u8; 32];
        let mut lo1 = [0u8; 32];
        let mut hi1 = [0u8; 32];

        if patterns.len() <= FAT_TEDDY_BUCKETS {
            for (bucket, pattern) in patterns.iter().enumerate() {
                Self::insert_into_bucket(
                    &mut lo0, &mut hi0, &mut lo1, &mut hi1, bucket, pattern[0], pattern[1],
                );
                if let Some(ref mut out) = out_buckets {
                    out.push(u8::try_from(bucket).unwrap_or(0));
                }
            }
            return Some(Self { lo0, hi0, lo1, hi1 });
        }

        let mut moment = BucketMomentState::default();
        for pattern in patterns {
            let b0 = pattern[0];
            let b1 = pattern[1];
            let bucket = moment.select_best_bucket(b0, b1);
            moment.record_assignment(bucket, b0, b1);
            Self::insert_into_bucket(&mut lo0, &mut hi0, &mut lo1, &mut hi1, bucket, b0, b1);
            if let Some(ref mut out) = out_buckets {
                out.push(u8::try_from(bucket).unwrap_or(0));
            }
        }

        Some(Self { lo0, hi0, lo1, hi1 })
    }

    #[inline]
    fn insert_into_bucket(
        lo0: &mut [u8; 32],
        hi0: &mut [u8; 32],
        lo1: &mut [u8; 32],
        hi1: &mut [u8; 32],
        bucket: usize,
        b0: u8,
        b1: u8,
    ) {
        let half_offset = if bucket < 8 { 0usize } else { 16usize };
        let bit = 1u8 << (bucket & 7);
        lo0[half_offset + usize::from(b0 & 0x0F)] |= bit;
        hi0[half_offset + usize::from(b0 >> 4)] |= bit;
        lo1[half_offset + usize::from(b1 & 0x0F)] |= bit;
        hi1[half_offset + usize::from(b1 >> 4)] |= bit;
    }

    /// Finds the earliest candidate offset `>= start` and its non-zero 16-bit bucket mask.
    #[must_use]
    pub fn find_candidate(&self, haystack: &[u8], start: usize) -> Option<(usize, u16)> {
        if haystack.len() < 2 || start >= haystack.len() - 1 {
            return None;
        }

        #[cfg(target_arch = "x86_64")]
        {
            let caps = cpu_caps();
            let remaining = haystack.len() - start;
            if caps.avx2 && remaining >= 17 {
                // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()` and `remaining >= 17`;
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
        self.find_candidate_scalar(haystack, start)
    }

    #[inline]
    fn bucket_mask_at(&self, haystack: &[u8], pos: usize) -> u16 {
        let b0 = haystack[pos];
        let b1 = haystack[pos + 1];
        let b0_lo = usize::from(b0 & 0x0F);
        let b0_hi = usize::from(b0 >> 4);
        let b1_lo = usize::from(b1 & 0x0F);
        let b1_hi = usize::from(b1 >> 4);

        let m_low = self.lo0[b0_lo] & self.hi0[b0_hi] & self.lo1[b1_lo] & self.hi1[b1_hi];
        let m_high = self.lo0[16 + b0_lo]
            & self.hi0[16 + b0_hi]
            & self.lo1[16 + b1_lo]
            & self.hi1[16 + b1_hi];
        u16::from(m_low) | (u16::from(m_high) << 8)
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

#[path = "fat_teddy_simd.rs"]
mod simd_kernels;

pub use super::assignment_scan::scan_assignment_delimiters;

#[cfg(test)]
pub(crate) use super::assignment_scan::{
    scan_assignment_delimiters_avx2, scan_assignment_delimiters_scalar,
    scan_assignment_delimiters_sse2,
};

#[cfg(test)]
#[path = "fat_teddy_tests.rs"]
mod tests;
