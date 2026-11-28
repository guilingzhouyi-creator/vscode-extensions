//! Module: fg-core::simd::fat_teddy_simd — x86_64 AVX2 & SSSE3 Kernels for FatTeddyPrefilter
//! File Path: crates/fg-core/src/simd/fat_teddy_simd.rs
//! Architecture Role: Hardware-accelerated 16-bucket `pshufb` candidate scanners for
//!   `FatTeddyPrefilter` (AVX2 simultaneous 16B/16-bucket and SSSE3 two-half 16B/16-bucket).
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

#[cfg(target_arch = "x86_64")]
impl super::FatTeddyPrefilter {
    #[target_feature(enable = "avx2")]
    // SAFETY: Preconditions: caller verified `avx2` CPU support and `pos < haystack.len() - 1`;
    // Invariants: every 16-byte broadcast load checks `pos + 17 <= haystack.len()` before pointer arithmetic;
    // Postconditions: returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
    pub(crate) unsafe fn find_candidate_avx2(
        &self,
        haystack: &[u8],
        mut pos: usize,
    ) -> Option<(usize, u16)> {
        use std::arch::x86_64::{
            __m128i, __m256i, _mm256_and_si256, _mm256_broadcastsi128_si256, _mm256_cmpeq_epi8,
            _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_set1_epi8, _mm256_setzero_si256,
            _mm256_shuffle_epi8, _mm256_srli_epi16, _mm_loadu_si128,
        };

        let ptr = haystack.as_ptr();
        let len = haystack.len();
        // SAFETY: Preconditions: AVX2 verified by caller and each table is 32 readable bytes;
        // Invariants: Low 128-bit lane holds buckets 0..7 and high 128-bit lane holds buckets 8..15;
        // Postconditions: Table vectors initialized for simultaneous 16-bucket `pshufb` lookup.
        let (lo0_v, hi0_v, lo1_v, hi1_v, v_0f, v_zero) = unsafe {
            (
                _mm256_loadu_si256(self.lo0.as_ptr().cast::<__m256i>()),
                _mm256_loadu_si256(self.hi0.as_ptr().cast::<__m256i>()),
                _mm256_loadu_si256(self.lo1.as_ptr().cast::<__m256i>()),
                _mm256_loadu_si256(self.hi1.as_ptr().cast::<__m256i>()),
                _mm256_set1_epi8(0x0F),
                _mm256_setzero_si256(),
            )
        };

        while pos + 17 <= len {
            // SAFETY: Preconditions: `pos + 17 <= len` guarantees `pos..pos+16` and `pos+1..pos+17` are readable;
            // Invariants: AVX2 verified by caller and broadcast replicates identical 16B input to both lanes;
            // Postconditions: `nz_16` has bit `i = 1` iff any bucket 0..15 matched at `pos + i`.
            let nz_16 = unsafe {
                let v0 =
                    _mm256_broadcastsi128_si256(_mm_loadu_si128(ptr.add(pos).cast::<__m128i>()));
                let v1 = _mm256_broadcastsi128_si256(_mm_loadu_si128(
                    ptr.add(pos + 1).cast::<__m128i>(),
                ));
                let m0 = _mm256_and_si256(
                    _mm256_shuffle_epi8(lo0_v, _mm256_and_si256(v0, v_0f)),
                    _mm256_shuffle_epi8(hi0_v, _mm256_and_si256(_mm256_srli_epi16(v0, 4), v_0f)),
                );
                let m1 = _mm256_and_si256(
                    _mm256_shuffle_epi8(lo1_v, _mm256_and_si256(v1, v_0f)),
                    _mm256_shuffle_epi8(hi1_v, _mm256_and_si256(_mm256_srli_epi16(v1, 4), v_0f)),
                );
                let cand = _mm256_and_si256(m0, m1);
                let nz_32 = !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(cand, v_zero)) as u32);
                (nz_32 | (nz_32 >> 16)) & 0xFFFF
            };
            if nz_16 != 0 {
                let hit = pos + nz_16.trailing_zeros() as usize;
                return Some((hit, self.bucket_mask_at(haystack, hit)));
            }
            pos += 16;
        }
        self.find_candidate_scalar(haystack, pos)
    }

    #[target_feature(enable = "ssse3")]
    // SAFETY: Preconditions: caller verified `ssse3` CPU support and `pos < haystack.len() - 1`;
    // Invariants: every 16-byte load checks `pos + 17 <= haystack.len()` before pointer arithmetic;
    // Postconditions: returns earliest `(offset, bucket_mask)` or `None` with zero false negatives.
    pub(crate) unsafe fn find_candidate_ssse3(
        &self,
        haystack: &[u8],
        mut pos: usize,
    ) -> Option<(usize, u16)> {
        use std::arch::x86_64::{
            __m128i, _mm_and_si128, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8,
            _mm_or_si128, _mm_set1_epi8, _mm_setzero_si128, _mm_shuffle_epi8, _mm_srli_epi16,
        };

        let ptr = haystack.as_ptr();
        let len = haystack.len();
        // SAFETY: Preconditions: SSSE3 verified by caller and each 16B half is within 32-byte tables;
        // Invariants: `*_lo` holds buckets 0..7 and `*_hi` holds buckets 8..15;
        // Postconditions: XMM table registers initialized for two-half 16B `pshufb` lookup.
        let (lo0_lo, hi0_lo, lo1_lo, hi1_lo, lo0_hi, hi0_hi, lo1_hi, hi1_hi, v_0f, v_zero) = unsafe {
            (
                _mm_loadu_si128(self.lo0.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.hi0.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.lo1.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.hi1.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.lo0.as_ptr().add(16).cast::<__m128i>()),
                _mm_loadu_si128(self.hi0.as_ptr().add(16).cast::<__m128i>()),
                _mm_loadu_si128(self.lo1.as_ptr().add(16).cast::<__m128i>()),
                _mm_loadu_si128(self.hi1.as_ptr().add(16).cast::<__m128i>()),
                _mm_set1_epi8(0x0F),
                _mm_setzero_si128(),
            )
        };

        while pos + 17 <= len {
            // SAFETY: Preconditions: `pos + 17 <= len` guarantees `pos..pos+16` and `pos+1..pos+17` are readable;
            // Invariants: SSSE3 verified by caller and nibble indices stay within `0..=15`;
            // Postconditions: `nz_16` has bit `i = 1` iff any bucket 0..15 matched at `pos + i`.
            let nz_16 = unsafe {
                let v0 = _mm_loadu_si128(ptr.add(pos).cast::<__m128i>());
                let v1 = _mm_loadu_si128(ptr.add(pos + 1).cast::<__m128i>());
                let v0_lo = _mm_and_si128(v0, v_0f);
                let v0_hi = _mm_and_si128(_mm_srli_epi16(v0, 4), v_0f);
                let v1_lo = _mm_and_si128(v1, v_0f);
                let v1_hi = _mm_and_si128(_mm_srli_epi16(v1, 4), v_0f);

                let m0_lo = _mm_and_si128(
                    _mm_shuffle_epi8(lo0_lo, v0_lo),
                    _mm_shuffle_epi8(hi0_lo, v0_hi),
                );
                let m1_lo = _mm_and_si128(
                    _mm_shuffle_epi8(lo1_lo, v1_lo),
                    _mm_shuffle_epi8(hi1_lo, v1_hi),
                );
                let m0_hi = _mm_and_si128(
                    _mm_shuffle_epi8(lo0_hi, v0_lo),
                    _mm_shuffle_epi8(hi0_hi, v0_hi),
                );
                let m1_hi = _mm_and_si128(
                    _mm_shuffle_epi8(lo1_hi, v1_lo),
                    _mm_shuffle_epi8(hi1_hi, v1_hi),
                );
                let any_cand =
                    _mm_or_si128(_mm_and_si128(m0_lo, m1_lo), _mm_and_si128(m0_hi, m1_hi));
                ((!_mm_movemask_epi8(_mm_cmpeq_epi8(any_cand, v_zero))) as u32) & 0xFFFF
            };
            if nz_16 != 0 {
                let hit = pos + nz_16.trailing_zeros() as usize;
                return Some((hit, self.bucket_mask_at(haystack, hit)));
            }
            pos += 16;
        }
        self.find_candidate_scalar(haystack, pos)
    }
}
