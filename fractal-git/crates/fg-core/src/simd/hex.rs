//! Module: fg-core::simd::hex — Vectorized Lowercase Hexadecimal Encoder
//! File Path: crates/fg-core/src/simd/hex.rs
//! Architecture Role: Encodes raw binary digests (SHA-1 20B, SHA-256/SM3/BLAKE3 32B, or
//!   arbitrary slices) into lowercase ASCII hex using SSSE3/AVX2 `pshufb` or AArch64 NEON
//!   `vqtbl1q_u8` lookup with zero heap allocations on fixed-width stack targets.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Encodes raw `bytes` into `out[..bytes.len() * 2]` and returns the validated UTF-8 `&str`.
///
/// # Panics
///
/// Never panics: if `out.len() < bytes.len() * 2`, encodes up to `out.len() / 2` bytes.
#[inline]
pub fn encode_hex_into_simd<'a>(bytes: &[u8], out: &'a mut [u8]) -> &'a str {
    let max_in = bytes.len().min(out.len() / 2);
    let src = &bytes[..max_in];
    let dst = &mut out[..max_in * 2];

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && max_in >= 16 {
            // SAFETY: Preconditions: `caps.avx2` verified via `cpu_caps()` and `max_in >= 16`;
            // Invariants: `dst.len() == src.len() * 2`;
            // Postconditions: Fills `dst` exclusively with ASCII bytes from `HEX_DIGITS`.
            unsafe { encode_hex_avx2_and_tail(src, dst) };
            // SAFETY: Preconditions: Every byte written into `dst` originates from `HEX_DIGITS`;
            // Invariants: All 16 ASCII hex digits are valid single-byte UTF-8;
            // Postconditions: Returns `&str` over `dst` without re-scanning.
            return unsafe { std::str::from_utf8_unchecked(dst) };
        }
        if caps.ssse3 && max_in >= 16 {
            // SAFETY: Preconditions: `caps.ssse3` verified via `cpu_caps()` and `max_in >= 16`;
            // Invariants: `dst.len() == src.len() * 2`;
            // Postconditions: Fills `dst` exclusively with ASCII bytes from `HEX_DIGITS`.
            unsafe { encode_hex_ssse3_and_tail(src, dst) };
            // SAFETY: Preconditions: Every byte written into `dst` originates from `HEX_DIGITS`;
            // Invariants: All 16 ASCII hex digits are valid single-byte UTF-8;
            // Postconditions: Returns `&str` over `dst` without re-scanning.
            return unsafe { std::str::from_utf8_unchecked(dst) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    {
        if cpu_caps().neon && max_in >= 16 {
            // SAFETY: Preconditions: `cpu_caps().neon` verified and `max_in >= 16`;
            // Invariants: `dst.len() == src.len() * 2`;
            // Postconditions: Fills `dst` exclusively with ASCII bytes from `HEX_DIGITS`.
            unsafe { encode_hex_neon_and_tail(src, dst) };
            // SAFETY: Preconditions: Every byte written into `dst` originates from `HEX_DIGITS`;
            // Invariants: All 16 ASCII hex digits are valid single-byte UTF-8;
            // Postconditions: Returns `&str` over `dst` without re-scanning.
            return unsafe { std::str::from_utf8_unchecked(dst) };
        }
    }

    let _ = cpu_caps();
    encode_hex_scalar(src, dst);
    // SAFETY: Preconditions: `encode_hex_scalar` writes strictly from `HEX_DIGITS` into `dst`;
    // Invariants: `HEX_DIGITS` holds only ASCII `0-9` and `a-f`;
    // Postconditions: Returns `&str` over `dst`.
    unsafe { std::str::from_utf8_unchecked(dst) }
}

/// Encodes a 20-byte digest (SHA-1) into a caller-provided 40-byte stack buffer.
#[inline]
pub fn encode_hex_20_simd<'a>(raw: &[u8; 20], out: &'a mut [u8; 40]) -> &'a str {
    encode_hex_into_simd(raw.as_slice(), out.as_mut_slice())
}

/// Encodes a 32-byte digest (SHA-256 / SM3 / BLAKE3) into a caller-provided 64-byte stack buffer.
#[inline]
pub fn encode_hex_32_simd<'a>(raw: &[u8; 32], out: &'a mut [u8; 64]) -> &'a str {
    encode_hex_into_simd(raw.as_slice(), out.as_mut_slice())
}

/// Encodes `bytes` into an owned lowercase hexadecimal `String` using SIMD when beneficial.
#[inline]
#[must_use]
pub fn encode_hex_string_simd(bytes: &[u8]) -> String {
    let mut buf = vec![0u8; bytes.len() * 2];
    let _ = encode_hex_into_simd(bytes, &mut buf);
    // SAFETY: Preconditions: `encode_hex_into_simd` fills all `bytes.len() * 2` bytes from `HEX_DIGITS`;
    // Invariants: Every byte in `HEX_DIGITS` is single-byte ASCII UTF-8;
    // Postconditions: Owns valid lowercase hexadecimal `String` without double allocation or rescan.
    unsafe { String::from_utf8_unchecked(buf) }
}

#[inline]
pub(crate) fn encode_hex_scalar(src: &[u8], dst: &mut [u8]) {
    for (idx, &byte) in src.iter().enumerate() {
        let base = idx * 2;
        dst[base] = HEX_DIGITS[usize::from(byte >> 4)];
        dst[base + 1] = HEX_DIGITS[usize::from(byte & 0x0F)];
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified `avx2` support and `dst.len() == src.len() * 2`;
// Invariants: loads 16B at `offset + 16 <= src.len()` and stores 32B into `dst[offset*2..offset*2+32]`;
// Postconditions: fills all `dst` bytes strictly with lowercase ASCII hex characters.
unsafe fn encode_hex_avx2_and_tail(src: &[u8], dst: &mut [u8]) {
    use std::arch::x86_64::{
        __m128i, __m256i, _mm256_and_si256, _mm256_broadcastsi128_si256, _mm256_loadu_si256,
        _mm256_set1_epi8, _mm256_shuffle_epi8, _mm256_srli_epi16, _mm256_storeu_si256,
        _mm256_unpackhi_epi8, _mm256_unpacklo_epi8, _mm_and_si128, _mm_loadu_si128, _mm_set1_epi8,
        _mm_shuffle_epi8, _mm_srli_epi16, _mm_storeu_si128, _mm_unpackhi_epi8, _mm_unpacklo_epi8,
    };

    // SAFETY: Preconditions: AVX2 verified and `HEX_DIGITS` is 16 bytes;
    // Invariants: `lut_128` holds `b"0123456789abcdef"`;
    // Postconditions: 256-bit and 128-bit LUT vectors ready for nibble lookup.
    let (lut_256, mask_256, lut_128, mask_128) = unsafe {
        let l128 = _mm_loadu_si128(HEX_DIGITS.as_ptr().cast::<__m128i>());
        (
            _mm256_broadcastsi128_si256(l128),
            _mm256_set1_epi8(0x0F),
            l128,
            _mm_set1_epi8(0x0F),
        )
    };

    let mut offset = 0usize;
    while offset + 32 <= src.len() {
        // SAFETY: Preconditions: `offset + 32 <= src.len()` and `dst.len() == src.len() * 2`;
        // Invariants: 32B load from `src` produces 64B across two lane-preserving unpack stores;
        // Postconditions: encodes `[offset..offset+32]` in ascending order into `dst`.
        unsafe {
            let v = _mm256_loadu_si256(src.as_ptr().add(offset).cast::<__m256i>());
            let hi = _mm256_and_si256(_mm256_srli_epi16::<4>(v), mask_256);
            let lo = _mm256_and_si256(v, mask_256);
            let inter_lo = _mm256_unpacklo_epi8(hi, lo);
            let inter_hi = _mm256_unpackhi_epi8(hi, lo);
            // unpacklo_epi8(v) places bytes 0..7 in low 128b lane and bytes 16..23 in high 128b lane.
            let enc_lo = _mm256_shuffle_epi8(lut_256, inter_lo);
            let enc_hi = _mm256_shuffle_epi8(lut_256, inter_hi);
            let out_base = offset * 2;
            // Re-assemble linear 16-byte chunks: [lo_lane0(0..8), hi_lane0(8..16), lo_lane1(16..24), hi_lane1(24..32)]
            use std::arch::x86_64::_mm256_permute2x128_si256;
            let first32 = _mm256_permute2x128_si256::<0x20>(enc_lo, enc_hi);
            let second32 = _mm256_permute2x128_si256::<0x31>(enc_lo, enc_hi);
            _mm256_storeu_si256(dst.as_mut_ptr().add(out_base).cast::<__m256i>(), first32);
            _mm256_storeu_si256(
                dst.as_mut_ptr().add(out_base + 32).cast::<__m256i>(),
                second32,
            );
        }
        offset += 32;
    }

    if offset + 16 <= src.len() {
        // SAFETY: Preconditions: `offset + 16 <= src.len()` and `dst.len() == src.len() * 2`;
        // Invariants: 16B load writes exact 32B hex pairs into `dst`;
        // Postconditions: advances `offset` by 16.
        unsafe {
            let v = _mm_loadu_si128(src.as_ptr().add(offset).cast::<__m128i>());
            let hi = _mm_and_si128(_mm_srli_epi16::<4>(v), mask_128);
            let lo = _mm_and_si128(v, mask_128);
            let enc0 = _mm_shuffle_epi8(lut_128, _mm_unpacklo_epi8(hi, lo));
            let enc1 = _mm_shuffle_epi8(lut_128, _mm_unpackhi_epi8(hi, lo));
            let out_base = offset * 2;
            _mm_storeu_si128(dst.as_mut_ptr().add(out_base).cast::<__m128i>(), enc0);
            _mm_storeu_si128(dst.as_mut_ptr().add(out_base + 16).cast::<__m128i>(), enc1);
        }
        offset += 16;
    }

    if offset < src.len() {
        encode_hex_scalar(&src[offset..], &mut dst[offset * 2..]);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
// SAFETY: Preconditions: caller verified `ssse3` support and `dst.len() == src.len() * 2`;
// Invariants: loads 16B at `offset + 16 <= src.len()` and stores 32B into `dst[offset*2..offset*2+32]`;
// Postconditions: fills all `dst` bytes strictly with lowercase ASCII hex characters.
unsafe fn encode_hex_ssse3_and_tail(src: &[u8], dst: &mut [u8]) {
    use std::arch::x86_64::{
        __m128i, _mm_and_si128, _mm_loadu_si128, _mm_set1_epi8, _mm_shuffle_epi8, _mm_srli_epi16,
        _mm_storeu_si128, _mm_unpackhi_epi8, _mm_unpacklo_epi8,
    };

    // SAFETY: Preconditions: SSSE3 verified and `HEX_DIGITS` is 16 bytes;
    // Invariants: 16B LUT load stays inside `HEX_DIGITS`;
    // Postconditions: `lut` and `mask` initialized.
    let (lut, mask) = unsafe {
        (
            _mm_loadu_si128(HEX_DIGITS.as_ptr().cast::<__m128i>()),
            _mm_set1_epi8(0x0F),
        )
    };
    let mut offset = 0usize;
    while offset + 16 <= src.len() {
        // SAFETY: Preconditions: `offset + 16 <= src.len()` and `dst.len() == src.len() * 2`;
        // Invariants: 16B load writes exact 32B hex pairs into `dst`;
        // Postconditions: advances `offset` by 16.
        unsafe {
            let v = _mm_loadu_si128(src.as_ptr().add(offset).cast::<__m128i>());
            let hi = _mm_and_si128(_mm_srli_epi16::<4>(v), mask);
            let lo = _mm_and_si128(v, mask);
            let enc0 = _mm_shuffle_epi8(lut, _mm_unpacklo_epi8(hi, lo));
            let enc1 = _mm_shuffle_epi8(lut, _mm_unpackhi_epi8(hi, lo));
            let out_base = offset * 2;
            _mm_storeu_si128(dst.as_mut_ptr().add(out_base).cast::<__m128i>(), enc0);
            _mm_storeu_si128(dst.as_mut_ptr().add(out_base + 16).cast::<__m128i>(), enc1);
        }
        offset += 16;
    }
    if offset < src.len() {
        encode_hex_scalar(&src[offset..], &mut dst[offset * 2..]);
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
// SAFETY: Preconditions: caller verified `neon` support and `dst.len() == src.len() * 2`;
// Invariants: loads 16B at `offset + 16 <= src.len()` and stores 32B into `dst[offset*2..offset*2+32]`;
// Postconditions: fills all `dst` bytes strictly with lowercase ASCII hex characters.
unsafe fn encode_hex_neon_and_tail(src: &[u8], dst: &mut [u8]) {
    use std::arch::aarch64::{
        vandq_u8, vdupq_n_u8, vld1q_u8, vqtbl1q_u8, vshrq_n_u8, vst1q_u8, vzip1q_u8, vzip2q_u8,
    };

    // SAFETY: Preconditions: NEON verified and `HEX_DIGITS` is 16 bytes;
    // Invariants: `lut` holds `HEX_DIGITS`;
    // Postconditions: vectors ready for 16B nibble lookup.
    let (lut, mask) = unsafe { (vld1q_u8(HEX_DIGITS.as_ptr()), vdupq_n_u8(0x0F)) };
    let mut offset = 0usize;
    while offset + 16 <= src.len() {
        // SAFETY: Preconditions: `offset + 16 <= src.len()` and `dst.len() == src.len() * 2`;
        // Invariants: 16B load writes exact 32B hex pairs into `dst`;
        // Postconditions: advances `offset` by 16.
        unsafe {
            let v = vld1q_u8(src.as_ptr().add(offset));
            let hi = vshrq_n_u8::<4>(v);
            let lo = vandq_u8(v, mask);
            let enc_hi = vqtbl1q_u8(lut, hi);
            let enc_lo = vqtbl1q_u8(lut, lo);
            let p0 = vzip1q_u8(enc_hi, enc_lo);
            let p1 = vzip2q_u8(enc_hi, enc_lo);
            let out_base = offset * 2;
            vst1q_u8(dst.as_mut_ptr().add(out_base), p0);
            vst1q_u8(dst.as_mut_ptr().add(out_base + 16), p1);
        }
        offset += 16;
    }
    if offset < src.len() {
        encode_hex_scalar(&src[offset..], &mut dst[offset * 2..]);
    }
}

/// Decodes ASCII hexadecimal bytes `hex` into `out[..hex.len() / 2]` using AVX2/SSSE3 or LUT.
///
/// Returns `true` if `hex` has an even byte count fitting in `out` and every byte is in
/// `0-9`, `a-f`, or `A-F`; returns `false` cleanly without partial panics otherwise.
#[must_use]
pub fn decode_hex_into_simd(hex: &[u8], out: &mut [u8]) -> bool {
    if !hex.len().is_multiple_of(2) || out.len() < hex.len() / 2 {
        return false;
    }
    let dst = &mut out[..hex.len() / 2];

    #[cfg(all(target_arch = "x86_64", not(kani)))]
    {
        let caps = cpu_caps();
        if caps.avx2 && hex.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified, `hex.len()` is even, and `dst.len() == hex.len() / 2`;
            // Invariants: reads 32B hex blocks and stores 16B packed bytes strictly in bounds;
            // Postconditions: returns `true` iff every input byte is valid ASCII hex.
            return unsafe { decode_hex_avx2_and_tail(hex, dst) };
        }
        if caps.ssse3 && hex.len() >= 16 {
            // SAFETY: Preconditions: `caps.ssse3` verified, `hex.len()` is even, and `dst.len() == hex.len() / 2`;
            // Invariants: reads 16B hex blocks and stores 8B packed bytes strictly in bounds;
            // Postconditions: returns `true` iff every input byte is valid ASCII hex.
            return unsafe { decode_hex_ssse3_and_tail(hex, dst) };
        }
    }

    let _ = cpu_caps();
    decode_hex_scalar(hex, dst)
}

pub(crate) fn decode_hex_scalar(hex: &[u8], dst: &mut [u8]) -> bool {
    let mut invalid = 0u8;
    for (slot, pair) in dst.iter_mut().zip(hex.as_chunks::<2>().0) {
        let high = HEX_NIBBLE_LUT[usize::from(pair[0])];
        let low = HEX_NIBBLE_LUT[usize::from(pair[1])];
        invalid |= high | low;
        *slot = (high << 4) | low;
    }
    invalid != 0xFF
}

#[cfg(all(target_arch = "x86_64", not(kani)))]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified `avx2` support, `hex.len()` is even, and `dst.len() == hex.len() / 2`;
// Invariants: reads 32B at `offset + 32 <= hex.len()` and stores 16B into `dst[offset / 2..offset / 2 + 16]`;
// Postconditions: returns `true` iff every ASCII byte in `hex` is a valid hexadecimal digit.
unsafe fn decode_hex_avx2_and_tail(hex: &[u8], dst: &mut [u8]) -> bool {
    use std::arch::x86_64::{
        __m128i, __m256i, _mm256_add_epi8, _mm256_and_si256, _mm256_castsi256_si128,
        _mm256_cmpgt_epi8, _mm256_loadu_si256, _mm256_maddubs_epi16, _mm256_movemask_epi8,
        _mm256_or_si256, _mm256_packus_epi16, _mm256_permute4x64_epi64, _mm256_set1_epi16,
        _mm256_set1_epi8, _mm256_setzero_si256, _mm256_xor_si256, _mm_storeu_si128,
    };

    let bias = _mm256_set1_epi8(-128i8);
    let dig_lo = _mm256_set1_epi8((b'0' ^ 0x80).wrapping_sub(1) as i8);
    let dig_hi = _mm256_set1_epi8((b'9' ^ 0x80).wrapping_add(1) as i8);
    let alp_lo = _mm256_set1_epi8((b'a' ^ 0x80).wrapping_sub(1) as i8);
    let alp_hi = _mm256_set1_epi8((b'f' ^ 0x80).wrapping_add(1) as i8);
    let case_bit = _mm256_set1_epi8(0x20);
    let nine_thresh = _mm256_set1_epi8(b'9' as i8);
    let nine_add = _mm256_set1_epi8(9);
    let low_mask = _mm256_set1_epi8(0x0F);
    let pack_weights = _mm256_set1_epi16(0x0110);

    let mut offset = 0usize;
    while offset + 32 <= hex.len() {
        // SAFETY: Preconditions: `offset + 32 <= hex.len()`, `dst.len() == hex.len() / 2`, AVX2 verified;
        // Invariants: reads 32 ASCII bytes and stores 16 packed bytes at `dst[offset / 2..offset / 2 + 16]`;
        // Postconditions: aborts immediately with `false` if any lane is non-hex.
        let ok = unsafe {
            let v = _mm256_loadu_si256(hex.as_ptr().add(offset).cast::<__m256i>());
            let sv = _mm256_xor_si256(v, bias);
            let sv_lo = _mm256_xor_si256(_mm256_or_si256(v, case_bit), bias);
            let is_digit =
                _mm256_and_si256(_mm256_cmpgt_epi8(sv, dig_lo), _mm256_cmpgt_epi8(dig_hi, sv));
            let is_alpha = _mm256_and_si256(
                _mm256_cmpgt_epi8(sv_lo, alp_lo),
                _mm256_cmpgt_epi8(alp_hi, sv_lo),
            );
            if _mm256_movemask_epi8(_mm256_or_si256(is_digit, is_alpha)) != -1 {
                false
            } else {
                let is_gt9 = _mm256_cmpgt_epi8(v, nine_thresh);
                let nibbles = _mm256_add_epi8(
                    _mm256_and_si256(v, low_mask),
                    _mm256_and_si256(is_gt9, nine_add),
                );
                let pairs16 = _mm256_maddubs_epi16(nibbles, pack_weights);
                let packed = _mm256_packus_epi16(pairs16, _mm256_setzero_si256());
                let linear = _mm256_permute4x64_epi64::<0xD8>(packed);
                _mm_storeu_si128(
                    dst.as_mut_ptr().add(offset / 2).cast::<__m128i>(),
                    _mm256_castsi256_si128(linear),
                );
                true
            }
        };
        if !ok {
            return false;
        }
        offset += 32;
    }
    decode_hex_scalar(&hex[offset..], &mut dst[offset / 2..])
}

#[cfg(all(target_arch = "x86_64", not(kani)))]
#[target_feature(enable = "ssse3")]
// SAFETY: Preconditions: caller verified `ssse3` support, `hex.len()` is even, and `dst.len() == hex.len() / 2`;
// Invariants: reads 16B at `offset + 16 <= hex.len()` and stores 8B into `dst[offset / 2..offset / 2 + 8]`;
// Postconditions: returns `true` iff every ASCII byte in `hex` is a valid hexadecimal digit.
unsafe fn decode_hex_ssse3_and_tail(hex: &[u8], dst: &mut [u8]) -> bool {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi8, _mm_and_si128, _mm_cmpgt_epi8, _mm_loadu_si128, _mm_maddubs_epi16,
        _mm_movemask_epi8, _mm_or_si128, _mm_packus_epi16, _mm_set1_epi16, _mm_set1_epi8,
        _mm_setzero_si128, _mm_storel_epi64, _mm_xor_si128,
    };

    let bias = _mm_set1_epi8(-128i8);
    let dig_lo = _mm_set1_epi8((b'0' ^ 0x80).wrapping_sub(1) as i8);
    let dig_hi = _mm_set1_epi8((b'9' ^ 0x80).wrapping_add(1) as i8);
    let alp_lo = _mm_set1_epi8((b'a' ^ 0x80).wrapping_sub(1) as i8);
    let alp_hi = _mm_set1_epi8((b'f' ^ 0x80).wrapping_add(1) as i8);
    let case_bit = _mm_set1_epi8(0x20);
    let nine_thresh = _mm_set1_epi8(b'9' as i8);
    let nine_add = _mm_set1_epi8(9);
    let low_mask = _mm_set1_epi8(0x0F);
    let pack_weights = _mm_set1_epi16(0x0110);

    let mut offset = 0usize;
    while offset + 16 <= hex.len() {
        // SAFETY: Preconditions: `offset + 16 <= hex.len()`, `dst.len() == hex.len() / 2`, SSSE3 verified;
        // Invariants: reads 16 ASCII bytes and stores 8 packed bytes at `dst[offset / 2..offset / 2 + 8]`;
        // Postconditions: aborts immediately with `false` if any lane is non-hex.
        let ok = unsafe {
            let v = _mm_loadu_si128(hex.as_ptr().add(offset).cast::<__m128i>());
            let sv = _mm_xor_si128(v, bias);
            let sv_lo = _mm_xor_si128(_mm_or_si128(v, case_bit), bias);
            let is_digit = _mm_and_si128(_mm_cmpgt_epi8(sv, dig_lo), _mm_cmpgt_epi8(dig_hi, sv));
            let is_alpha =
                _mm_and_si128(_mm_cmpgt_epi8(sv_lo, alp_lo), _mm_cmpgt_epi8(alp_hi, sv_lo));
            if _mm_movemask_epi8(_mm_or_si128(is_digit, is_alpha)) != 0xFFFF {
                false
            } else {
                let is_gt9 = _mm_cmpgt_epi8(v, nine_thresh);
                let nibbles =
                    _mm_add_epi8(_mm_and_si128(v, low_mask), _mm_and_si128(is_gt9, nine_add));
                let pairs16 = _mm_maddubs_epi16(nibbles, pack_weights);
                let packed = _mm_packus_epi16(pairs16, _mm_setzero_si128());
                _mm_storel_epi64(dst.as_mut_ptr().add(offset / 2).cast::<__m128i>(), packed);
                true
            }
        };
        if !ok {
            return false;
        }
        offset += 16;
    }
    decode_hex_scalar(&hex[offset..], &mut dst[offset / 2..])
}

static HEX_NIBBLE_LUT: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut d = 0usize;
    while d < 10 {
        table[b'0' as usize + d] = d as u8;
        d += 1;
    }
    let mut l = 0usize;
    while l < 6 {
        table[b'a' as usize + l] = (l + 10) as u8;
        table[b'A' as usize + l] = (l + 10) as u8;
        l += 1;
    }
    table
};

#[cfg(test)]
#[path = "hex_tests.rs"]
mod tests;
