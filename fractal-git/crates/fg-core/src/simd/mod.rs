//! Module: fg-core::simd — Zero-Dependency Runtime CPU Dispatch & SIMD Primitives
//! File Path: crates/fg-core/src/simd/mod.rs
//! Architecture Role: Provides pure-Rust `std::arch` hardware acceleration for CRC32C,
//!   byte comparison, text/newline/NUL scanning, and Teddy multi-pattern prefiltering.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use std::sync::OnceLock;

pub mod assignment_scan;
#[path = "compare.rs"]
pub mod cmp;
#[path = "checksum.rs"]
pub mod crc32c;
pub mod fat_teddy;
pub mod teddy;
pub mod text;

pub use assignment_scan::scan_assignment_delimiters;
pub use cmp::{common_prefix_len_simd, common_suffix_len_simd};
pub use crc32c::{crc32c, crc32c_extend, Crc32cHasher};
pub use fat_teddy::FatTeddyPrefilter;
pub use teddy::TeddyPrefilter;
pub use text::{
    contains_zero_byte_simd, find_newlines_into, scan_text_stats_simd, SimdTextChunkStats,
};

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
    /// AArch64 NEON 128-bit SIMD support.
    pub neon: bool,
}

static CAPS: OnceLock<CpuCaps> = OnceLock::new();

/// Returns the cached runtime CPU capability flags for the current host processor.
#[must_use]
pub fn cpu_caps() -> CpuCaps {
    *CAPS.get_or_init(detect_cpu_caps)
}

fn detect_cpu_caps() -> CpuCaps {
    #[cfg(target_arch = "x86_64")]
    {
        CpuCaps {
            sse2: std::arch::is_x86_feature_detected!("sse2"),
            ssse3: std::arch::is_x86_feature_detected!("ssse3"),
            sse42: std::arch::is_x86_feature_detected!("sse4.2"),
            pclmulqdq: std::arch::is_x86_feature_detected!("pclmulqdq"),
            avx2: std::arch::is_x86_feature_detected!("avx2"),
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
            neon: false,
        }
    }
}
