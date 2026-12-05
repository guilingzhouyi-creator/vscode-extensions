//! Module: fg-core::simd::crc32c_x86 — x86_64 SSE4.2 + 3-Way PCLMULQDQ CRC32C Kernel
//! File Path: crates/fg-core/src/simd/crc32c_x86.rs
//! Architecture Role: Hardware-accelerated Castagnoli CRC32C using single-stream SSE4.2
//!   and 3-way parallel PCLMULQDQ folding for payloads >= 1024 bytes.
//! Domain Governance Rules: FGT-PRF-001, FGT-SAF-001.

use std::arch::x86_64::{
    _mm_clmulepi64_si128, _mm_crc32_u64, _mm_crc32_u8, _mm_cvtsi128_si64, _mm_cvtsi64_si128,
    _mm_xor_si128,
};

const CRC32C_POLY_REFL: u32 = 0x82F6_3B78;
const STREAM_BLOCK_BYTES: usize = 256;
const ROUND_BYTES: usize = STREAM_BLOCK_BYTES * 3;

const fn gf2_mul_mod(mut lhs: u32, mut rhs: u32) -> u32 {
    let mut acc = 0u32;
    let mut bit_idx = 0;
    while bit_idx < 32 {
        if (rhs & 0x8000_0000) != 0 {
            acc ^= lhs;
        }
        rhs <<= 1;
        lhs = if (lhs & 1) != 0 {
            (lhs >> 1) ^ CRC32C_POLY_REFL
        } else {
            lhs >> 1
        };
        bit_idx += 1;
    }
    acc
}

const fn gf2_pow_t(mut exp: usize) -> u32 {
    let mut result = 0x8000_0000u32;
    let mut base = 0x4000_0000u32;
    while exp > 0 {
        if (exp & 1) != 0 {
            result = gf2_mul_mod(result, base);
        }
        base = gf2_mul_mod(base, base);
        exp >>= 1;
    }
    result
}

const K_1BLOCK: u32 = gf2_pow_t(STREAM_BLOCK_BYTES * 8 - 33);
const K_2BLOCK: u32 = gf2_pow_t(STREAM_BLOCK_BYTES * 2 * 8 - 33);

/// Computes raw (un-inverted) CRC32C using single-stream SSE4.2 instructions.
///
/// # Safety
/// Caller must verify `sse4.2` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: caller verified `sse4.2` CPU support;
/// Invariants: `payload` slice is valid for the duration of the call;
/// Postconditions: returns raw un-inverted CRC32C without out-of-bounds reads.
#[target_feature(enable = "sse4.2")]
pub(super) unsafe fn crc32c_sse42_raw(init_raw: u32, payload: &[u8]) -> u32 {
    let mut crc = u64::from(init_raw);
    let mut offset = 0usize;
    let ptr = payload.as_ptr();
    let len = payload.len();

    while offset + 8 <= len {
        // SAFETY: Preconditions: `offset + 8 <= len` guarantees 8 readable bytes at `ptr.add(offset)`;
        // Invariants: SSE4.2 verified by caller and `offset` advances by 8 within `len`;
        // Postconditions: `word` holds the next little-endian `u64` and `crc` updates via `_mm_crc32_u64`.
        unsafe {
            let word = ptr.add(offset).cast::<u64>().read_unaligned().to_le();
            crc = _mm_crc32_u64(crc, word);
        }
        offset += 8;
    }

    let mut crc32 = crc as u32;
    while offset < len {
        // SAFETY: Preconditions: `offset < len` guarantees 1 readable byte at `ptr.add(offset)`;
        // Invariants: SSE4.2 verified by caller and `offset` increments strictly below `len`;
        // Postconditions: `crc32` updates via `_mm_crc32_u8` for the trailing byte.
        unsafe {
            crc32 = _mm_crc32_u8(crc32, *ptr.add(offset));
        }
        offset += 1;
    }
    crc32
}

/// Computes raw (un-inverted) CRC32C using 3-way parallel SSE4.2 chains and PCLMULQDQ folding.
///
/// # Safety
/// Caller must verify both `sse4.2` and `pclmulqdq` CPU feature support at runtime before calling.
/// SAFETY: Preconditions: caller verified `sse4.2` and `pclmulqdq` CPU support;
/// Invariants: 3-way 256-byte lanes stay strictly within `payload` bounds;
/// Postconditions: returns raw un-inverted CRC32C across `payload`.
#[target_feature(enable = "sse4.2,pclmulqdq")]
pub(super) unsafe fn crc32c_pclmul_raw(init_raw: u32, payload: &[u8]) -> u32 {
    let mut crc0 = u64::from(init_raw);
    let mut offset = 0usize;
    let ptr = payload.as_ptr();
    let len = payload.len();

    while offset + ROUND_BYTES <= len {
        let mut crc1 = 0u64;
        let mut crc2 = 0u64;
        let mut step = 0usize;
        while step < STREAM_BLOCK_BYTES {
            // SAFETY: Preconditions: `offset + ROUND_BYTES <= len` and `step + 8 <= STREAM_BLOCK_BYTES`
            // guarantee all three 8-byte unaligned loads lie within `payload`;
            // Invariants: SSE4.2 verified by caller and all three streams remain disjoint;
            // Postconditions: `crc0`, `crc1`, and `crc2` advance independently by 8 bytes each.
            unsafe {
                let base0 = ptr.add(offset + step);
                let base1 = base0.add(STREAM_BLOCK_BYTES);
                let base2 = base1.add(STREAM_BLOCK_BYTES);
                crc0 = _mm_crc32_u64(crc0, base0.cast::<u64>().read_unaligned().to_le());
                crc1 = _mm_crc32_u64(crc1, base1.cast::<u64>().read_unaligned().to_le());
                crc2 = _mm_crc32_u64(crc2, base2.cast::<u64>().read_unaligned().to_le());
            }
            step += 8;
        }

        let fold0 = _mm_clmulepi64_si128(
            _mm_cvtsi64_si128(i64::from(crc0 as u32)),
            _mm_cvtsi64_si128(i64::from(K_2BLOCK)),
            0,
        );
        let fold1 = _mm_clmulepi64_si128(
            _mm_cvtsi64_si128(i64::from(crc1 as u32)),
            _mm_cvtsi64_si128(i64::from(K_1BLOCK)),
            0,
        );
        let combined = _mm_cvtsi128_si64(_mm_xor_si128(fold0, fold1)) as u64;
        crc0 = _mm_crc32_u64(0, combined) ^ crc2;
        offset += ROUND_BYTES;
    }

    // SAFETY: Preconditions: `sse4.2` is enabled by this function's target_feature contract;
    // Invariants: `offset <= len` so `&payload[offset..]` is a valid tail slice;
    // Postconditions: Returns the final raw CRC32C across the full payload.
    unsafe { crc32c_sse42_raw(crc0 as u32, &payload[offset..]) }
}

/// Computes Fossil's 16-byte `(sum_bytes, weighted_sum)` rolling hash using SSSE3 instructions.
///
/// Each pairwise `u8 * weight` product is bounded by `255 * (16 + 15) = 7905 < i16::MAX`, so
/// `_mm_maddubs_epi16` never saturates; `_mm_madd_epi16` sums pairwise in 32-bit lanes before
/// modulo-`2^16` reduction.
///
/// # Safety
/// Caller must verify `ssse3` CPU feature support at runtime before calling.
#[target_feature(enable = "ssse3")]
pub(super) unsafe fn fossil_rolling_hash_16_ssse3(window: &[u8; 16]) -> (u16, u16) {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi32, _mm_add_epi64, _mm_cvtsi128_si32, _mm_cvtsi128_si64,
        _mm_loadu_si128, _mm_madd_epi16, _mm_maddubs_epi16, _mm_sad_epu8, _mm_set1_epi16,
        _mm_setr_epi8, _mm_setzero_si128, _mm_srli_si128,
    };

    // SAFETY: Preconditions: `window` is a 16-byte array and caller verified `ssse3`;
    // Invariants: 128-bit load and SSSE3 horizontal sums match scalar arithmetic mod 2^16;
    // Postconditions: returns exact `(sum_bytes, weighted_sum)` over all 16 bytes.
    unsafe {
        let w = _mm_loadu_si128(window.as_ptr().cast::<__m128i>());
        let sad = _mm_sad_epu8(w, _mm_setzero_si128());
        let sum_vec = _mm_add_epi64(sad, _mm_srli_si128::<8>(sad));
        let sum_bytes = _mm_cvtsi128_si64(sum_vec) as u16;

        let weights = _mm_setr_epi8(16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1);
        let pairs = _mm_maddubs_epi16(w, weights);
        let sum32 = _mm_madd_epi16(pairs, _mm_set1_epi16(1));
        let r1 = _mm_add_epi32(sum32, _mm_srli_si128::<8>(sum32));
        let r2 = _mm_add_epi32(r1, _mm_srli_si128::<4>(r1));
        let weighted_sum = _mm_cvtsi128_si32(r2) as u16;
        (sum_bytes, weighted_sum)
    }
}
