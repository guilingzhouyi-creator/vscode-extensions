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
