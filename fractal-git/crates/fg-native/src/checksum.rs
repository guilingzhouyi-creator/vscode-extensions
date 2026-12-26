//! Module: fg-native — CRC32C (Castagnoli) Checksum Primitive
//! File Path: crates/fg-native/src/checksum.rs
//! Architecture Role: Re-exports the hardware-accelerated Castagnoli CRC32C implementation
//!   (`fg_core::simd::{crc32c, Crc32cHasher}`) used by every TAXC section and by the binary WAL
//!   frame codec.
//! Dependencies & Triggers: Consumed by container.rs, sections/*, and the binary WAL frame codec.
//! Responsibilities: Unified Castagnoli CRC32C checksum over a byte slice or streaming slices.

pub use fg_core::simd::{crc32c, Crc32cHasher};

#[cfg(test)]
mod tests {
    use super::{crc32c, Crc32cHasher};

    #[test]
    fn matches_published_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn empty_input_yields_zero() {
        assert_eq!(crc32c(b""), 0x0000_0000);
    }

    #[test]
    fn known_vector_abc() {
        assert_eq!(crc32c(b"abc"), 0x364B_3FB7);
    }

    #[test]
    fn streaming_matches_one_shot() {
        let payload = b"the quick brown fox jumps over the lazy dog";
        let mut hasher = Crc32cHasher::new();
        hasher.update(&payload[..10]);
        hasher.update(&payload[10..25]);
        hasher.update(&payload[25..]);
        assert_eq!(hasher.finish(), crc32c(payload));
    }

    #[test]
    fn single_bit_flip_changes_checksum() {
        let mut mutated = *b"123456789";
        mutated[4] ^= 0x01;
        assert_ne!(crc32c(&mutated), crc32c(b"123456789"));
    }

    /// Reference implementation: the bit-at-a-time Castagnoli recurrence.
    ///
    /// Deliberately the slowest possible correct form. It shares no table with the shipping code,
    /// so agreement between the two is a real cross-check rather than a self-consistency check.
    fn reference_crc32c(payload: &[u8]) -> u32 {
        const POLY: u32 = 0x82F6_3B78;
        let mut register = 0xFFFF_FFFFu32;
        for &byte in payload {
            register ^= u32::from(byte);
            let mut bit = 0;
            while bit < 8 {
                register = if register & 1 != 0 {
                    (register >> 1) ^ POLY
                } else {
                    register >> 1
                };
                bit += 1;
            }
        }
        !register
    }

    /// Slicing-by-8 must equal the bit-at-a-time reference at every length across the 8-byte
    /// boundary. Lengths 0..=40 deliberately straddle 8, 16, 24, 32 and 40 so the bulk loop, the
    /// byte tail, and the "shorter than one block" path are all exercised.
    #[test]
    fn slicing_by_eight_agrees_with_the_bitwise_reference_across_the_block_boundary() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for len in 0..=40usize {
            let mut payload = Vec::with_capacity(len);
            for _ in 0..len {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                payload.push((state >> 33) as u8);
            }
            assert_eq!(
                crc32c(&payload),
                reference_crc32c(&payload),
                "disagreement at len {len}"
            );
        }
    }

    /// Streaming splits must be transparent: any partition of the same bytes yields one checksum.
    #[test]
    fn every_split_point_yields_the_same_streaming_checksum() {
        let payload: Vec<u8> = (0..37u8).collect();
        let expected = reference_crc32c(&payload);
        for split in 0..=payload.len() {
            let mut hasher = Crc32cHasher::new();
            hasher.update(&payload[..split]);
            hasher.update(&payload[split..]);
            assert_eq!(hasher.finish(), expected, "disagreement at split {split}");
        }
    }
}
