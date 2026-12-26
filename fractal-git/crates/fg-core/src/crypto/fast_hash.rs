//! Module: fg-core::crypto::fast_hash — Canonical 32-bit & 64-bit FNV-1a Hash Primitives
//! File Path: crates/fg-core/src/crypto/fast_hash.rs
//! Architecture Role: Single source of truth for non-cryptographic FNV-1a 32-bit and 64-bit hashes
//!   used in Bloom filters, clone detection, basename clustering, worktree IDs, and cache keys.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

/// Canonical 32-bit FNV-1a offset basis.
pub const FNV_OFFSET_32: u32 = 0x811c_9dc5;
/// Canonical 32-bit FNV-1a prime multiplier.
pub const FNV_PRIME_32: u32 = 0x0100_0193;
/// Canonical 64-bit FNV-1a offset basis.
pub const FNV_OFFSET_64: u64 = 0xcbf2_9ce4_8422_2325;
/// Canonical 64-bit FNV-1a prime multiplier.
pub const FNV_PRIME_64: u64 = 0x0000_0100_0000_01b3;

/// Advances a 32-bit FNV-1a state by one byte.
#[inline(always)]
#[must_use]
pub const fn fnv1a_32_step(hash: u32, byte: u8) -> u32 {
    (hash ^ (byte as u32)).wrapping_mul(FNV_PRIME_32)
}

/// Computes the 32-bit FNV-1a digest of `bytes`.
#[inline]
#[must_use]
pub const fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut hash = FNV_OFFSET_32;
    let mut idx = 0usize;
    while idx < bytes.len() {
        hash = fnv1a_32_step(hash, bytes[idx]);
        idx += 1;
    }
    hash
}

/// Advances a 64-bit FNV-1a state by one byte.
#[inline(always)]
#[must_use]
pub const fn fnv1a_64_step(hash: u64, byte: u8) -> u64 {
    (hash ^ (byte as u64)).wrapping_mul(FNV_PRIME_64)
}

/// Computes the 64-bit FNV-1a digest of `bytes`.
#[inline]
#[must_use]
pub const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_64;
    let mut idx = 0usize;
    while idx < bytes.len() {
        hash = fnv1a_64_step(hash, bytes[idx]);
        idx += 1;
    }
    hash
}

#[cfg(kani)]
mod kani_proofs {
    use super::{fnv1a_32, fnv1a_32_step, fnv1a_64, fnv1a_64_step, FNV_OFFSET_32, FNV_OFFSET_64};

    #[kani::proof]
    fn prove_fnv1a_step_composition() {
        let b0: u8 = kani::any();
        let b1: u8 = kani::any();
        assert_eq!(
            fnv1a_32(&[b0, b1]),
            fnv1a_32_step(fnv1a_32_step(FNV_OFFSET_32, b0), b1)
        );
        assert_eq!(
            fnv1a_64(&[b0, b1]),
            fnv1a_64_step(fnv1a_64_step(FNV_OFFSET_64, b0), b1)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{fnv1a_32, fnv1a_64};

    #[test]
    fn fnv1a_matches_standard_reference_vectors() {
        assert_eq!(fnv1a_32(b""), 0x811c_9dc5);
        assert_eq!(fnv1a_32(b"foobar"), 0xbf9c_f968);
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
