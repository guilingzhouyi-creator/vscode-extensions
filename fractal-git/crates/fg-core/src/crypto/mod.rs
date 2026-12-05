//! Module: fg-core::crypto — Sovereign Cryptographic Algorithms
//! File Path: crates/fg-core/src/crypto/mod.rs
//! Architecture Role: Domain cryptography primitives supporting domestic national standards.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

pub mod blake3;
pub mod fast_hash;
pub mod hmac;
pub mod sm3;

pub use blake3::{blake3_hash, Blake3Hasher, BLAKE3_CHUNK_LEN, BLAKE3_DIGEST_SIZE_BYTES};
pub use fast_hash::{
    fnv1a_32, fnv1a_32_step, fnv1a_64, fnv1a_64_step, FNV_OFFSET_32, FNV_OFFSET_64, FNV_PRIME_32,
    FNV_PRIME_64,
};
pub use hmac::hmac_sm3;
pub use sm3::{sm3_hash, Sm3Hasher, SM3_BLOCK_SIZE_BYTES, SM3_DIGEST_SIZE_BYTES};
