//! Module: fg-core::simd — Zero-Dependency Runtime CPU Dispatch & SIMD Primitives
//! File Path: crates/fg-core/src/simd/mod.rs
//! Architecture Role: Provides pure-Rust `std::arch` hardware acceleration for CRC32C,
//!   byte comparison, text/newline/NUL scanning, and Teddy multi-pattern prefiltering.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

#[cfg(not(kani))]
use std::sync::OnceLock;

pub mod assignment_scan;
pub mod bit_parallel;
pub mod blake3_simd;
#[path = "compare.rs"]
pub mod cmp;
#[path = "checksum.rs"]
pub mod crc32c;
pub mod fat_teddy;
pub mod hex;
pub mod teddy;
pub mod text;
pub mod token;
pub mod utf8;

pub use assignment_scan::scan_assignment_delimiters;
pub use bit_parallel::{
    advance_column_256_scalar, advance_column_256_simd, advance_columns_256_into,
    run_columns_256_simd,
};
pub use blake3_simd::{
    compress_block_scalar, compress_full_chunk_scalar, hash_many_chunks_simd, BlockCompressMeta,
    BLAKE3_IV,
};
pub use cmp::{common_prefix_len_simd, common_suffix_len_simd};
pub use crc32c::{crc32c, crc32c_extend, fossil_rolling_hash_16_simd, Crc32cHasher};
pub use fat_teddy::FatTeddyPrefilter;
pub use hex::{
    decode_hex_into_simd, encode_hex_20_simd, encode_hex_32_simd, encode_hex_into_simd,
    encode_hex_string_simd,
};
pub use teddy::TeddyPrefilter;
pub use text::{
    contains_zero_byte_simd, find_byte_simd, find_newlines_into, rfind_byte_simd,
    scan_text_stats_simd, SimdTextChunkStats,
};
pub use token::{dispatch_simd, ScalarToken, SimdDispatch};
pub use utf8::{validate_utf8_no_nul_simd, Utf8NoNulError};

/// Runtime-detected hardware SIMD feature capabilities for the active CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuCaps {
    /// x86_64 SSE2 baseline 128-bit integer SIMD.
    pub sse2: bool,
    /// x86_64 SSSE3 byte-shuffle (`pshufb`) support.
    pub ssse3: bool,
    /// x86_64 SSE4.2 hardware CRC32C instruction support.
    pub sse42: bool,
    /// x86_64 PCLMULQDQ carry-less multiplication for parallel CRC folding.
    pub pclmulqdq: bool,
    /// x86_64 AVX2 256-bit integer SIMD support.
    pub avx2: bool,
    /// x86_64 AVX-512 Foundation instruction support.
    pub avx512f: bool,
    /// x86_64 AVX-512 Byte/Word (`avx512bw`) instruction support.
    pub avx512bw: bool,
    /// AArch64 NEON 128-bit SIMD support.
    pub neon: bool,
}

#[cfg(not(kani))]
static CAPS: OnceLock<CpuCaps> = OnceLock::new();

/// Returns the cached runtime CPU capability flags for the current host processor.
#[cfg(kani)]
#[must_use]
pub const fn cpu_caps() -> CpuCaps {
    CpuCaps {
        sse2: false,
        ssse3: false,
        sse42: false,
        pclmulqdq: false,
        avx2: false,
        avx512f: false,
        avx512bw: false,
        neon: false,
    }
}

/// Returns the cached runtime CPU capability flags for the current host processor.
#[cfg(not(kani))]
#[must_use]
pub fn cpu_caps() -> CpuCaps {
    *CAPS.get_or_init(detect_cpu_caps)
}

#[cfg(not(kani))]
fn detect_cpu_caps() -> CpuCaps {
    #[cfg(target_arch = "x86_64")]
    {
        CpuCaps {
            sse2: std::arch::is_x86_feature_detected!("sse2"),
            ssse3: std::arch::is_x86_feature_detected!("ssse3"),
            sse42: std::arch::is_x86_feature_detected!("sse4.2"),
            pclmulqdq: std::arch::is_x86_feature_detected!("pclmulqdq"),
            avx2: std::arch::is_x86_feature_detected!("avx2"),
            avx512f: std::arch::is_x86_feature_detected!("avx512f"),
            avx512bw: std::arch::is_x86_feature_detected!("avx512bw"),
            neon: false,
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        CpuCaps {
            sse2: false,
            ssse3: false,
            sse42: false,
            pclmulqdq: false,
            avx2: false,
            avx512f: false,
            avx512bw: false,
            neon: std::arch::is_aarch64_feature_detected!("neon"),
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        CpuCaps {
            sse2: false,
            ssse3: false,
            sse42: false,
            pclmulqdq: false,
            avx2: false,
            avx512f: false,
            avx512bw: false,
            neon: false,
        }
    }
}
