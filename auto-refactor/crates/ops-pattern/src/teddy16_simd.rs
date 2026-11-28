//! Module: Native Acceleration Kernel — AVX2 & SSSE3 Kernels for `PreflightTeddy16`
//! Crate: ops-pattern
//! Architecture Role: Hardware-vectorized 16-bucket `pshufb` candidate scanners for
//!   `PreflightTeddy16`.

#[cfg(target_arch = "x86_64")]
impl super::PreflightTeddy16 {
    #[target_feature(enable = "avx2")]
    // SAFETY: Preconditions: caller verified AVX2 CPU support and `pos < haystack.len() - 1`;
    // Invariants: 16-byte loads only happen while `pos + 17 <= haystack.len()`;
    // Postconditions: Returns earliest `(offset, u16_bucket_mask)` or `None` with zero false negatives.
    pub(super) unsafe fn find_candidate_avx2(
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
        // SAFETY: Preconditions: each table is 32 readable bytes and AVX2 is enabled;
        // Invariants: Low 16B lane holds buckets `0..8`, high 16B lane holds buckets `8..16`;
        // Postconditions: Table vectors initialized for simultaneous 16-bucket lookup.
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
            // SAFETY: Preconditions: `pos + 17 <= len` ensures `pos..pos+16` and `pos+1..pos+17` are readable;
            // Invariants: Broadcasts 16 input bytes into both 128-bit lanes for parallel 16-bucket `pshufb`;
            // Postconditions: `nz_16` has bit `i` set iff any bucket `0..16` is non-zero at `pos + i`.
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
                let nz = !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(cand, v_zero)) as u32);
                (nz & 0xFFFF) | (nz >> 16)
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
    // SAFETY: Preconditions: caller verified SSSE3 CPU support and `pos < haystack.len() - 1`;
    // Invariants: 16-byte loads only happen while `pos + 17 <= haystack.len()`;
    // Postconditions: Returns earliest `(offset, u16_bucket_mask)` or `None` with zero false negatives.
    pub(super) unsafe fn find_candidate_ssse3(
        &self,
        haystack: &[u8],
        mut pos: usize,
    ) -> Option<(usize, u16)> {
        use std::arch::x86_64::{
            __m128i, _mm_and_si128, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8,
            _mm_set1_epi8, _mm_setzero_si128, _mm_shuffle_epi8, _mm_srli_epi16,
        };

        let ptr = haystack.as_ptr();
        let len = haystack.len();
        // SAFETY: Preconditions: each table half is 16 readable bytes and SSSE3 is enabled;
        // Invariants: Low/high halves hold buckets `0..8` and `8..16` respectively;
        // Postconditions: Table vectors initialized for 16B SSSE3 lookup.
        let (lo0_l, lo0_h, hi0_l, hi0_h, lo1_l, lo1_h, hi1_l, hi1_h, v_0f, v_zero) = unsafe {
            (
                _mm_loadu_si128(self.lo0.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.lo0.as_ptr().add(16).cast::<__m128i>()),
                _mm_loadu_si128(self.hi0.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.hi0.as_ptr().add(16).cast::<__m128i>()),
                _mm_loadu_si128(self.lo1.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.lo1.as_ptr().add(16).cast::<__m128i>()),
                _mm_loadu_si128(self.hi1.as_ptr().cast::<__m128i>()),
                _mm_loadu_si128(self.hi1.as_ptr().add(16).cast::<__m128i>()),
                _mm_set1_epi8(0x0F),
                _mm_setzero_si128(),
            )
        };

        while pos + 17 <= len {
            // SAFETY: Preconditions: `pos + 17 <= len` ensures `pos..pos+16` and `pos+1..pos+17` are readable;
            // Invariants: Evaluates buckets `0..8` and `8..16` across 16 bytes;
            // Postconditions: `nz_16` has bit `i` set iff any bucket is non-zero at `pos + i`.
            let nz_16 = unsafe {
                let v0 = _mm_loadu_si128(ptr.add(pos).cast::<__m128i>());
                let v1 = _mm_loadu_si128(ptr.add(pos + 1).cast::<__m128i>());
                let v0_lo = _mm_and_si128(v0, v_0f);
                let v0_hi = _mm_and_si128(_mm_srli_epi16(v0, 4), v_0f);
                let v1_lo = _mm_and_si128(v1, v_0f);
                let v1_hi = _mm_and_si128(_mm_srli_epi16(v1, 4), v_0f);

                let m0_l = _mm_and_si128(
                    _mm_shuffle_epi8(lo0_l, v0_lo),
                    _mm_shuffle_epi8(hi0_l, v0_hi),
                );
                let m1_l = _mm_and_si128(
                    _mm_shuffle_epi8(lo1_l, v1_lo),
                    _mm_shuffle_epi8(hi1_l, v1_hi),
                );
                let cand_l = _mm_and_si128(m0_l, m1_l);
                let nz_l = (!_mm_movemask_epi8(_mm_cmpeq_epi8(cand_l, v_zero))) & 0xFFFF;

                let m0_h = _mm_and_si128(
                    _mm_shuffle_epi8(lo0_h, v0_lo),
                    _mm_shuffle_epi8(hi0_h, v0_hi),
                );
                let m1_h = _mm_and_si128(
                    _mm_shuffle_epi8(lo1_h, v1_lo),
                    _mm_shuffle_epi8(hi1_h, v1_hi),
                );
                let cand_h = _mm_and_si128(m0_h, m1_h);
                let nz_h = (!_mm_movemask_epi8(_mm_cmpeq_epi8(cand_h, v_zero))) & 0xFFFF;

                (nz_l | nz_h) as u32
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
