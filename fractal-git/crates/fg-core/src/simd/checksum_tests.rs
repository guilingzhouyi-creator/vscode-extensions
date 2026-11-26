//! Unit tests for Castagnoli CRC32C hardware & slicing-by-8 scalar equivalence.

use super::{crc32c, crc32c_extend, crc32c_scalar_raw, Crc32cHasher};

fn reference_crc32c(init_crc: u32, payload: &[u8]) -> u32 {
    let mut crc = !init_crc;
    for &byte in payload {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0x82F6_3B78
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn fill_pseudo_random(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        out.push((state >> 56) as u8);
    }
    out
}

#[test]
fn matches_standard_castagnoli_test_vectors() {
    assert_eq!(crc32c(b""), 0x0000_0000);
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(crc32c(b"abc"), 0x364B_3FB7);
    assert_eq!(!crc32c_scalar_raw(!0, b"123456789"), 0xE306_9283);
    assert_eq!(!crc32c_scalar_raw(!0, b"abc"), 0x364B_3FB7);
}

#[test]
fn matches_reference_across_boundary_lengths_and_seeds() {
    let max_buf = fill_pseudo_random(0xDEAD_BEEF_CAFE_BABEu64, 8193);
    let mut lengths: Vec<usize> = (0..=513).collect();
    lengths.extend(767..=770);
    lengths.extend(1023..=1026);
    lengths.extend(1535..=1538);
    lengths.extend(2303..=2306);
    lengths.extend(3071..=3075);
    lengths.extend([4095, 4096, 4097, 8192, 8193]);

    for len in lengths {
        let slice = &max_buf[..len];
        let expected = reference_crc32c(0, slice);
        assert_eq!(crc32c(slice), expected, "mismatch at len={len}");
        assert_eq!(
            !crc32c_scalar_raw(!0, slice),
            expected,
            "scalar mismatch at len={len}"
        );

        let seed = (len as u32).wrapping_mul(0x9E37_79B9);
        assert_eq!(
            crc32c_extend(seed, slice),
            reference_crc32c(seed, slice),
            "seeded mismatch at len={len}"
        );
    }
}

#[test]
fn matches_reference_for_unaligned_slices_and_streaming_chunks() {
    let backing = fill_pseudo_random(0x1234_5678_9ABC_DEF0u64, 8224);
    for align_offset in 0..16 {
        let slice = &backing[align_offset..align_offset + 3500];
        assert_eq!(crc32c(slice), reference_crc32c(0, slice));
    }

    let full = &backing[..8193];
    let expected = reference_crc32c(0, full);
    for step in [1usize, 7, 63, 256, 769, 1025, 3073] {
        let mut hasher = Crc32cHasher::new();
        for chunk in full.chunks(step) {
            hasher.update(chunk);
        }
        assert_eq!(
            hasher.finish(),
            expected,
            "streaming mismatch at step={step}"
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn x86_single_and_pclmul_paths_match_bit_for_bit() {
    let caps = crate::simd::cpu_caps();
    let payload = fill_pseudo_random(0xFEED_FACE_1234_5678u64, 8193);
    for len in [0usize, 1, 7, 8, 255, 768, 1024, 1025, 3072, 8193] {
        let slice = &payload[..len];
        let scalar = !crc32c_scalar_raw(!0, slice);
        if caps.sse42 {
            // SAFETY: Preconditions: `caps.sse42` checked directly above;
            // Invariants: `slice` is a valid byte slice;
            // Postconditions: Result compared against scalar reference.
            let sse = !unsafe { super::x86::crc32c_sse42_raw(!0, slice) };
            assert_eq!(sse, scalar, "sse42 mismatch at len={len}");
        }
        if caps.sse42 && caps.pclmulqdq {
            // SAFETY: Preconditions: `caps.sse42 && caps.pclmulqdq` checked directly above;
            // Invariants: `slice` is a valid byte slice;
            // Postconditions: Result compared against scalar reference.
            let pclmul = !unsafe { super::x86::crc32c_pclmul_raw(!0, slice) };
            assert_eq!(pclmul, scalar, "pclmul mismatch at len={len}");
        }
    }
}
