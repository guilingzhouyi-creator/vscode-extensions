//! Module: fg-core::simd::utf8 — Fused SIMD UTF-8 + Interior-NUL Validation
//! File Path: crates/fg-core/src/simd/utf8.rs
//! Architecture Role: Validates borrowed path/record payloads in a single SIMD pass for the
//!   common ASCII-without-NUL case while preserving exact error classification on NUL or UTF-8 failure.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::text::contains_zero_byte_simd;
#[cfg(target_arch = "aarch64")]
use super::token::NeonToken;
use super::token::{dispatch_simd, ScalarToken, SimdDispatch};
#[cfg(target_arch = "x86_64")]
use super::token::{Avx2Token, Sse2Token};

/// Validation failure returned by [`validate_utf8_no_nul_simd`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Utf8NoNulError {
    /// Input contains an embedded `0x00` byte at `index`.
    InteriorNul {
        /// Zero-based byte offset of the first `0x00` byte.
        index: usize,
    },
    /// Input contains invalid UTF-8 starting at `valid_up_to`.
    InvalidUtf8 {
        /// Length of the valid UTF-8 prefix before the first malformed byte sequence.
        valid_up_to: usize,
    },
}

enum FastAsciiOutcome {
    PureAsciiClean,
    InteriorNul(usize),
    HasNonAscii,
}

struct AsciiNulScan<'a>(&'a [u8]);

impl SimdDispatch<FastAsciiOutcome> for AsciiNulScan<'_> {
    #[cfg(target_arch = "x86_64")]
    #[inline]
    fn run_avx2(self, _token: Avx2Token) -> FastAsciiOutcome {
        if self.0.len() < 32 {
            return scan_ascii_no_nul_swar(self.0);
        }
        // SAFETY: Preconditions: `Avx2Token` proves AVX2 support and `self.0` is readable;
        // Invariants: 32B loads check `offset + 32 <= len`;
        // Postconditions: Identifies clean ASCII, exact first NUL offset, or non-ASCII presence.
        unsafe { scan_ascii_no_nul_avx2(self.0) }
    }

    #[cfg(target_arch = "x86_64")]
    #[inline]
    fn run_sse2(self, _token: Sse2Token) -> FastAsciiOutcome {
        if self.0.len() < 16 {
            return scan_ascii_no_nul_swar(self.0);
        }
        // SAFETY: Preconditions: `Sse2Token` proves SSE2 support and `self.0` is readable;
        // Invariants: 16B loads check `offset + 16 <= len`;
        // Postconditions: Identifies clean ASCII, exact first NUL offset, or non-ASCII presence.
        unsafe { scan_ascii_no_nul_sse2(self.0) }
    }

    #[cfg(target_arch = "aarch64")]
    #[inline]
    fn run_neon(self, _token: NeonToken) -> FastAsciiOutcome {
        if self.0.len() < 16 {
            return scan_ascii_no_nul_swar(self.0);
        }
        // SAFETY: Preconditions: `NeonToken` proves NEON support and `self.0` is readable;
        // Invariants: 16B loads check `offset + 16 <= len`;
        // Postconditions: Identifies clean ASCII, exact first NUL offset, or non-ASCII presence.
        unsafe { scan_ascii_no_nul_neon(self.0) }
    }

    #[inline]
    fn run_scalar(self, _token: ScalarToken) -> FastAsciiOutcome {
        scan_ascii_no_nul_swar(self.0)
    }
}

/// Validates that `bytes` is valid UTF-8 and contains no interior `0x00` bytes.
///
/// Uses vectorized single-pass ASCII + NUL detection on `>= 16 B` inputs and exact `from_utf8`
/// validation when non-ASCII bytes are encountered.
///
/// # Errors
///
/// Returns [`Utf8NoNulError::InteriorNul`] if `0x00` appears anywhere in `bytes` (even after
/// non-ASCII bytes), or [`Utf8NoNulError::InvalidUtf8`] when UTF-8 decoding fails.
#[inline]
pub fn validate_utf8_no_nul_simd(bytes: &[u8]) -> Result<&str, Utf8NoNulError> {
    if bytes.is_empty() {
        return Ok("");
    }
    match dispatch_simd(AsciiNulScan(bytes)) {
        FastAsciiOutcome::PureAsciiClean => {
            // SAFETY: Preconditions: `scan_ascii_no_nul_*` proved every byte is in `0x01..=0x7F`;
            // Invariants: Single-byte ASCII `0x01..=0x7F` is always valid UTF-8 without NUL;
            // Postconditions: Returns `&str` borrowing `bytes` directly without re-scanning.
            Ok(unsafe { std::str::from_utf8_unchecked(bytes) })
        }
        FastAsciiOutcome::InteriorNul(index) => Err(Utf8NoNulError::InteriorNul { index }),
        FastAsciiOutcome::HasNonAscii => {
            if contains_zero_byte_simd(bytes) {
                let index = bytes.iter().position(|&b| b == 0).unwrap_or(0);
                return Err(Utf8NoNulError::InteriorNul { index });
            }
            std::str::from_utf8(bytes).map_err(|err| Utf8NoNulError::InvalidUtf8 {
                valid_up_to: err.valid_up_to(),
            })
        }
    }
}

#[inline]
fn scan_ascii_no_nul_swar(bytes: &[u8]) -> FastAsciiOutcome {
    const LO_ONES: u64 = 0x0101_0101_0101_0101;
    const HI_BITS: u64 = 0x8080_8080_8080_8080;
    let mut offset = 0usize;
    let (chunks, tail) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_le_bytes(*chunk);
        let zero_mask = word.wrapping_sub(LO_ONES) & !word & HI_BITS;
        let has_high = (word & HI_BITS) != 0;
        if zero_mask != 0 {
            return FastAsciiOutcome::InteriorNul(
                offset + ((zero_mask.trailing_zeros() as usize) >> 3),
            );
        }
        if has_high {
            return FastAsciiOutcome::HasNonAscii;
        }
        offset += 8;
    }
    for (idx, &byte) in tail.iter().enumerate() {
        if byte == 0 {
            return FastAsciiOutcome::InteriorNul(offset + idx);
        }
        if byte >= 0x80 {
            return FastAsciiOutcome::HasNonAscii;
        }
    }
    FastAsciiOutcome::PureAsciiClean
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller holds `Avx2Token` proving runtime AVX2 support;
// Invariants: `offset + 32 <= len` checked before every unaligned load;
// Postconditions: returns exact ASCII/NUL status for `bytes`.
unsafe fn scan_ascii_no_nul_avx2(bytes: &[u8]) -> FastAsciiOutcome {
    use std::arch::x86_64::{
        __m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8, _mm256_setzero_si256,
    };

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let v_zero = _mm256_setzero_si256();
    let mut offset = 0usize;
    while offset + 32 <= len {
        // SAFETY: Preconditions: `offset + 32 <= len` and AVX2 verified;
        // Invariants: 32-byte unaligned load inside `bytes`;
        // Postconditions: extracts zero-byte and sign-bit masks for `[offset..offset+32]`.
        let (zero_mask, high_mask) = unsafe {
            let chunk = _mm256_loadu_si256(ptr.add(offset).cast::<__m256i>());
            let z = _mm256_movemask_epi8(_mm256_cmpeq_epi8(chunk, v_zero)) as u32;
            let h = _mm256_movemask_epi8(chunk) as u32;
            (z, h)
        };
        if zero_mask != 0 {
            return FastAsciiOutcome::InteriorNul(offset + zero_mask.trailing_zeros() as usize);
        }
        if high_mask != 0 {
            return FastAsciiOutcome::HasNonAscii;
        }
        offset += 32;
    }
    match scan_ascii_no_nul_swar(&bytes[offset..]) {
        FastAsciiOutcome::InteriorNul(rel) => FastAsciiOutcome::InteriorNul(offset + rel),
        other => other,
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: Preconditions: caller holds `Sse2Token` proving runtime SSE2 support;
// Invariants: `offset + 16 <= len` checked before every unaligned load;
// Postconditions: returns exact ASCII/NUL status for `bytes`.
unsafe fn scan_ascii_no_nul_sse2(bytes: &[u8]) -> FastAsciiOutcome {
    use std::arch::x86_64::{
        __m128i, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_setzero_si128,
    };

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let v_zero = _mm_setzero_si128();
    let mut offset = 0usize;
    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` and SSE2 verified;
        // Invariants: 16-byte unaligned load inside `bytes`;
        // Postconditions: extracts zero-byte and sign-bit masks for `[offset..offset+16]`.
        let (zero_mask, high_mask) = unsafe {
            let chunk = _mm_loadu_si128(ptr.add(offset).cast::<__m128i>());
            let z = _mm_movemask_epi8(_mm_cmpeq_epi8(chunk, v_zero)) as u32;
            let h = _mm_movemask_epi8(chunk) as u32;
            (z, h)
        };
        if zero_mask != 0 {
            return FastAsciiOutcome::InteriorNul(offset + zero_mask.trailing_zeros() as usize);
        }
        if high_mask != 0 {
            return FastAsciiOutcome::HasNonAscii;
        }
        offset += 16;
    }
    match scan_ascii_no_nul_swar(&bytes[offset..]) {
        FastAsciiOutcome::InteriorNul(rel) => FastAsciiOutcome::InteriorNul(offset + rel),
        other => other,
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
// SAFETY: Preconditions: caller holds `NeonToken` proving runtime NEON support;
// Invariants: `offset + 16 <= len` checked before every unaligned 16-byte load;
// Postconditions: returns exact ASCII/NUL status for `bytes`.
unsafe fn scan_ascii_no_nul_neon(bytes: &[u8]) -> FastAsciiOutcome {
    use std::arch::aarch64::{vld1q_u8, vmaxvq_u8, vminvq_u8};

    let ptr = bytes.as_ptr();
    let len = bytes.len();
    let mut offset = 0usize;
    while offset + 16 <= len {
        // SAFETY: Preconditions: `offset + 16 <= len` and NEON verified;
        // Invariants: 16-byte load stays within `bytes`;
        // Postconditions: checks min/max lanes for zero and non-ASCII bytes.
        let (min_b, max_b) = unsafe {
            let chunk = vld1q_u8(ptr.add(offset));
            (vminvq_u8(chunk), vmaxvq_u8(chunk))
        };
        if min_b == 0 {
            for idx in 0..16 {
                if bytes[offset + idx] == 0 {
                    return FastAsciiOutcome::InteriorNul(offset + idx);
                }
            }
        }
        if max_b >= 0x80 {
            return FastAsciiOutcome::HasNonAscii;
        }
        offset += 16;
    }
    match scan_ascii_no_nul_swar(&bytes[offset..]) {
        FastAsciiOutcome::InteriorNul(rel) => FastAsciiOutcome::InteriorNul(offset + rel),
        other => other,
    }
}

#[cfg(test)]
#[path = "utf8_tests.rs"]
mod tests;
