//! Module: fg-core::simd::crc32c — Hardware-Accelerated Castagnoli CRC32C
//! File Path: crates/fg-core/src/simd/crc32c.rs
//! Architecture Role: Computes Castagnoli CRC32C (`0x82F6_3B78`) with runtime dispatch to
//!   3-way PCLMULQDQ + SSE4.2, single-stream SSE4.2, AArch64 CRC, or slicing-by-8 scalar fallback.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

#[cfg(all(target_arch = "x86_64", not(kani)))]
#[path = "checksum_intel.rs"]
mod x86;

const CRC32C_POLY_REFL: u32 = 0x82F6_3B78;
#[cfg(all(target_arch = "x86_64", not(kani)))]
const PARALLEL_THRESHOLD_BYTES: usize = 1024;
const CRC32C_TABLES: [[u32; 256]; 8] = build_crc32c_tables();

const fn build_crc32c_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut entry = 0usize;
    while entry < 256 {
        let mut crc = entry as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ CRC32C_POLY_REFL
            } else {
                crc >> 1
            };
            bit += 1;
        }
        tables[0][entry] = crc;
        entry += 1;
    }

    let mut slice_idx = 1usize;
    while slice_idx < 8 {
        let mut byte_idx = 0usize;
        while byte_idx < 256 {
            let prev = tables[slice_idx - 1][byte_idx];
            tables[slice_idx][byte_idx] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            byte_idx += 1;
        }
        slice_idx += 1;
    }
    tables
}

/// Computes the Castagnoli CRC32C checksum of `payload`.
#[must_use]
pub fn crc32c(payload: &[u8]) -> u32 {
    crc32c_extend(0, payload)
}

/// Extends an existing Castagnoli CRC32C checksum `init_crc` with additional `payload` bytes.
#[must_use]
pub fn crc32c_extend(init_crc: u32, payload: &[u8]) -> u32 {
    if payload.is_empty() {
        return init_crc;
    }
    let init_raw = !init_crc;

    #[cfg(all(target_arch = "x86_64", not(kani)))]
    {
        let caps = cpu_caps();
        if caps.sse42 && caps.pclmulqdq && payload.len() >= PARALLEL_THRESHOLD_BYTES {
            // SAFETY: Preconditions: `caps.sse42 && caps.pclmulqdq` verified via runtime `cpu_caps()`;
            // Invariants: `payload` is a valid immutable slice;
            // Postconditions: Returns exact bit-for-bit Castagnoli CRC32C of `payload`.
            return !unsafe { x86::crc32c_pclmul_raw(init_raw, payload) };
        }
        if caps.sse42 {
            // SAFETY: Preconditions: `caps.sse42` verified via runtime `cpu_caps()`;
            // Invariants: `payload` is a valid immutable slice;
            // Postconditions: Returns exact bit-for-bit Castagnoli CRC32C of `payload`.
            return !unsafe { x86::crc32c_sse42_raw(init_raw, payload) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    {
        let _ = cpu_caps();
        if std::arch::is_aarch64_feature_detected!("crc") {
            // SAFETY: Preconditions: `crc` feature verified via `is_aarch64_feature_detected!("crc")`;
            // Invariants: `payload` is a valid immutable slice;
            // Postconditions: Returns exact bit-for-bit Castagnoli CRC32C of `payload`.
            return !unsafe { crc32c_aarch64_raw(init_raw, payload) };
        }
    }

    let _ = cpu_caps();
    !crc32c_scalar_raw(init_raw, payload)
}

/// Computes raw (un-inverted) CRC32C using portable slicing-by-8 lookup tables.
pub(crate) fn crc32c_scalar_raw(init_raw: u32, payload: &[u8]) -> u32 {
    let mut crc = init_raw;
    let (chunks, remainder) = payload.as_chunks::<8>();
    for chunk in chunks {
        let low = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) ^ crc;
        let high = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        crc = CRC32C_TABLES[7][(low & 0xFF) as usize]
            ^ CRC32C_TABLES[6][((low >> 8) & 0xFF) as usize]
            ^ CRC32C_TABLES[5][((low >> 16) & 0xFF) as usize]
            ^ CRC32C_TABLES[4][((low >> 24) & 0xFF) as usize]
            ^ CRC32C_TABLES[3][(high & 0xFF) as usize]
            ^ CRC32C_TABLES[2][((high >> 8) & 0xFF) as usize]
            ^ CRC32C_TABLES[1][((high >> 16) & 0xFF) as usize]
            ^ CRC32C_TABLES[0][((high >> 24) & 0xFF) as usize];
    }
    for &byte in remainder {
        crc = (crc >> 8) ^ CRC32C_TABLES[0][((crc as u8) ^ byte) as usize];
    }
    crc
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "crc")]
// SAFETY: Preconditions: caller verified AArch64 `crc` feature via `is_aarch64_feature_detected!`;
// Invariants: `payload` is a valid immutable byte slice processed in 8-byte chunks and remainder;
// Postconditions: returns exact raw Castagnoli CRC32C matching the scalar fallback.
unsafe fn crc32c_aarch64_raw(init_raw: u32, payload: &[u8]) -> u32 {
    use std::arch::aarch64::{__crc32cb, __crc32cd};
    let mut crc = init_raw;
    let mut chunks = payload.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        // SAFETY: Preconditions: `crc` feature verified by caller;
        // Invariants: `word` is an 8-byte little-endian value;
        // Postconditions: `crc` advances by 8 bytes using `__crc32cd`.
        unsafe {
            crc = __crc32cd(crc, word);
        }
    }
    for &byte in chunks.remainder() {
        // SAFETY: Preconditions: `crc` feature verified by caller;
        // Invariants: `byte` is a single trailing input byte;
        // Postconditions: `crc` advances by 1 byte using `__crc32cb`.
        unsafe {
            crc = __crc32cb(crc, byte);
        }
    }
    crc
}

/// Incremental streaming Castagnoli CRC32C hasher.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Crc32cHasher {
    digest: u32,
}

impl Crc32cHasher {
    /// Creates a new CRC32C hasher initialized to zero.
    #[must_use]
    pub const fn new() -> Self {
        Self { digest: 0 }
    }

    /// Feeds `payload` bytes into the running CRC32C checksum.
    pub fn update(&mut self, payload: &[u8]) {
        self.digest = crc32c_extend(self.digest, payload);
    }

    /// Returns the finalized Castagnoli CRC32C checksum.
    #[must_use]
    pub const fn finish(&self) -> u32 {
        self.digest
    }
}

/// Computes Fossil's 16-byte rolling hash checksum words `(sum_bytes, weighted_sum)`.
#[must_use]
pub fn fossil_rolling_hash_16_simd(window: &[u8; 16]) -> (u16, u16) {
    #[cfg(all(target_arch = "x86_64", not(kani)))]
    if cpu_caps().ssse3 {
        // SAFETY: Preconditions: `cpu_caps().ssse3` verified at runtime;
        // Invariants: `window` has 16 valid bytes;
        // Postconditions: returns exact `(sum_bytes, weighted_sum)` modulo `2^16`.
        return unsafe { x86::fossil_rolling_hash_16_ssse3(window) };
    }

    let _ = cpu_caps();
    let mut sum_bytes: u16 = 0;
    let mut weighted_sum: u16 = 0;
    let mut idx = 0usize;
    while idx < 16 {
        let byte = window[idx] as u16;
        sum_bytes = sum_bytes.wrapping_add(byte);
        weighted_sum = weighted_sum.wrapping_add(((16 - idx) as u16).wrapping_mul(byte));
        idx += 1;
    }
    (sum_bytes, weighted_sum)
}

#[cfg(test)]
#[path = "checksum_tests.rs"]
mod tests;
