//! Module: fg-core::simd::text — 32B SIMD Text Census, NUL Sniff & Newline Scanner
//! File Path: crates/fg-core/src/simd/text.rs
//! Architecture Role: High-throughput Git text/binary census matching `convert.c`,
//!   newline offset extraction, and NUL-byte sniffing.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

#[cfg(target_arch = "x86_64")]
#[path = "text_intel.rs"]
mod x86;
#[cfg(target_arch = "x86_64")]
#[path = "text_scan_intel.rs"]
mod x86_scan;

/// Line-ending and byte-class summary produced by [`scan_text_stats_simd`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SimdTextChunkStats {
    /// Count of NUL (`0x00`) bytes observed in the chunk.
    pub nul: u64,
    /// Total count of carriage-return (`0x0d`) bytes observed in the chunk.
    pub cr: u64,
    /// Total count of line-feed (`0x0a`) bytes observed in the chunk.
    pub lf: u64,
    /// Count of `\r\n` pairs completed in the chunk (including across `prev_cr` boundary).
    pub crlf: u64,
    /// Count of printable bytes according to Git's `gather_stats` classification.
    pub printable: u64,
    /// Count of non-printable bytes (control `< 0x20` outside `{0x08,0x09,0x0a,0x0c,0x0d,0x1b}` and `0x7f`).
    pub nonprintable: u64,
    /// Whether the chunk ends on an unresolved `0x0d` byte (or `prev_cr` if `chunk` is empty).
    pub ends_with_cr: bool,
}

/// Scans `chunk` for Git text/binary statistics, carrying `prev_cr` across chunk boundaries.
#[must_use]
pub fn scan_text_stats_simd(chunk: &[u8], prev_cr: bool) -> SimdTextChunkStats {
    if chunk.is_empty() {
        return SimdTextChunkStats {
            ends_with_cr: prev_cr,
            ..SimdTextChunkStats::default()
        };
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && chunk.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()`;
            // Invariants: `chunk` is a valid immutable slice;
            // Postconditions: Returns exact byte census matching scalar `gather_stats`.
            return unsafe { x86::scan_text_stats_avx2(chunk, prev_cr) };
        }
        if caps.sse2 && chunk.len() >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via runtime `cpu_caps()`;
            // Invariants: `chunk` is a valid immutable slice;
            // Postconditions: Returns exact byte census matching scalar `gather_stats`.
            return unsafe { x86::scan_text_stats_sse2(chunk, prev_cr) };
        }
    }

    let _ = cpu_caps();
    let mut stats = SimdTextChunkStats::default();
    scan_text_stats_tail(chunk, prev_cr, &mut stats);
    stats
}

pub(super) fn scan_text_stats_tail(
    tail: &[u8],
    mut carry_cr: bool,
    stats: &mut SimdTextChunkStats,
) {
    for &byte in tail {
        match byte {
            b'\r' => {
                stats.cr += 1;
                carry_cr = true;
            }
            b'\n' => {
                stats.lf += 1;
                if carry_cr {
                    stats.crlf += 1;
                }
                carry_cr = false;
            }
            0x7f => {
                stats.nonprintable += 1;
                carry_cr = false;
            }
            b'\x08' | b'\t' | 0x1b | 0x0c => {
                stats.printable += 1;
                carry_cr = false;
            }
            _ if byte < 0x20 => {
                stats.nul += u64::from(byte == 0);
                stats.nonprintable += 1;
                carry_cr = false;
            }
            _ => {
                stats.printable += 1;
                carry_cr = false;
            }
        }
    }
    stats.ends_with_cr = carry_cr;
}

/// Pushes the byte offset of every `b'\n'` in `bytes` into `out_offsets` (clamped at `u32::MAX`).
pub fn find_newlines_into(bytes: &[u8], out_offsets: &mut Vec<u32>) {
    if bytes.is_empty() {
        return;
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && bytes.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()`;
            // Invariants: `bytes` is valid for reading;
            // Postconditions: Appends all newline byte offsets in ascending order.
            unsafe { x86_scan::find_newlines_avx2(bytes, out_offsets) };
            return;
        }
        if caps.sse2 && bytes.len() >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via runtime `cpu_caps()`;
            // Invariants: `bytes` is valid for reading;
            // Postconditions: Appends all newline byte offsets in ascending order.
            unsafe { x86_scan::find_newlines_sse2(bytes, out_offsets) };
            return;
        }
    }

    let _ = cpu_caps();
    find_newlines_scalar(bytes, 0, out_offsets);
}

#[inline]
pub(super) fn push_newline_mask(base: usize, mut mask: u32, out_offsets: &mut Vec<u32>) {
    while mask != 0 {
        let lane = mask.trailing_zeros() as usize;
        let clamped = u32::try_from(base + lane).unwrap_or(u32::MAX);
        out_offsets.push(clamped);
        mask &= mask - 1;
    }
}

pub(super) fn find_newlines_scalar(bytes: &[u8], base: usize, out_offsets: &mut Vec<u32>) {
    for (idx, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            let clamped = u32::try_from(base + idx).unwrap_or(u32::MAX);
            out_offsets.push(clamped);
        }
    }
}

/// Returns `true` if `bytes` contains at least one NUL (`0x00`) byte.
#[must_use]
pub fn contains_zero_byte_simd(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && bytes.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via runtime `cpu_caps()`;
            // Invariants: `bytes` is valid for reading;
            // Postconditions: Returns `true` iff `0x00` occurs in `bytes`.
            return unsafe { x86_scan::contains_zero_avx2(bytes) };
        }
        if caps.sse2 && bytes.len() >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via runtime `cpu_caps()`;
            // Invariants: `bytes` is valid for reading;
            // Postconditions: Returns `true` iff `0x00` occurs in `bytes`.
            return unsafe { x86_scan::contains_zero_sse2(bytes) };
        }
    }

    let _ = cpu_caps();
    #[cfg(target_arch = "aarch64")]
    if cpu_caps().neon && bytes.len() >= 16 {
        // SAFETY: Preconditions: `cpu_caps().neon` verified and `bytes.len() >= 16`;
        // Invariants: 16-byte loads check `offset + 16 <= bytes.len()`;
        // Postconditions: returns `true` iff `bytes` contains `0x00`.
        return unsafe { contains_zero_neon(bytes) };
    }
    contains_zero_swar(bytes)
}

pub(super) fn contains_zero_swar(bytes: &[u8]) -> bool {
    const LO_ONES: u64 = 0x0101_0101_0101_0101;
    const HI_BITS: u64 = 0x8080_8080_8080_8080;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_ne_bytes(*chunk);
        if (word.wrapping_sub(LO_ONES) & !word & HI_BITS) != 0 {
            return true;
        }
    }
    remainder.contains(&0)
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
// SAFETY: Preconditions: caller verified `neon` support;
// Invariants: 16-byte loads check `offset + 16 <= bytes.len()`;
// Postconditions: returns `true` iff any byte in `bytes` equals `0x00`.
unsafe fn contains_zero_neon(bytes: &[u8]) -> bool {
    use std::arch::aarch64::{vld1q_u8, vminvq_u8};
    let mut offset = 0usize;
    while offset + 16 <= bytes.len() {
        // SAFETY: Preconditions: `offset + 16 <= bytes.len()` and NEON verified;
        // Invariants: 16-byte load stays within `bytes`;
        // Postconditions: detects minimum byte equal to 0 in lane.
        let min_val = unsafe { vminvq_u8(vld1q_u8(bytes.as_ptr().add(offset))) };
        if min_val == 0 {
            return true;
        }
        offset += 16;
    }
    contains_zero_swar(&bytes[offset..])
}

/// Returns the first byte offset equal to `needle` using SIMD or 64-bit SWAR.
#[must_use]
pub fn find_byte_simd(bytes: &[u8], needle: u8) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && bytes.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via `cpu_caps()`;
            // Invariants: `bytes` is a valid immutable slice;
            // Postconditions: returns exact first index matching `needle`.
            return unsafe { x86_scan::find_byte_avx2(bytes, needle) };
        }
        if caps.sse2 && bytes.len() >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via `cpu_caps()`;
            // Invariants: `bytes` is a valid immutable slice;
            // Postconditions: returns exact first index matching `needle`.
            return unsafe { x86_scan::find_byte_sse2(bytes, needle) };
        }
    }

    let _ = cpu_caps();
    find_byte_swar(bytes, needle)
}

/// Returns the last byte offset equal to `needle` using reverse SIMD or 64-bit SWAR.
#[must_use]
pub fn rfind_byte_simd(bytes: &[u8], needle: u8) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }

    #[cfg(target_arch = "x86_64")]
    {
        let caps = cpu_caps();
        if caps.avx2 && bytes.len() >= 32 {
            // SAFETY: Preconditions: `caps.avx2` verified via `cpu_caps()`;
            // Invariants: `bytes` is a valid immutable slice;
            // Postconditions: returns exact last index matching `needle`.
            return unsafe { x86_scan::rfind_byte_avx2(bytes, needle) };
        }
        if caps.sse2 && bytes.len() >= 16 {
            // SAFETY: Preconditions: `caps.sse2` verified via `cpu_caps()`;
            // Invariants: `bytes` is a valid immutable slice;
            // Postconditions: returns exact last index matching `needle`.
            return unsafe { x86_scan::rfind_byte_sse2(bytes, needle) };
        }
    }

    let _ = cpu_caps();
    rfind_byte_swar(bytes, needle)
}

#[inline]
pub(super) fn find_byte_swar(bytes: &[u8], needle: u8) -> Option<usize> {
    const LO_ONES: u64 = 0x0101_0101_0101_0101;
    const HI_BITS: u64 = 0x8080_8080_8080_8080;
    let spread = LO_ONES * u64::from(needle);
    let mut offset = 0usize;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let xored = u64::from_le_bytes(*chunk) ^ spread;
        let match_hi = xored.wrapping_sub(LO_ONES) & !xored & HI_BITS;
        if match_hi != 0 {
            return Some(offset + (match_hi.trailing_zeros() as usize >> 3));
        }
        offset += 8;
    }
    remainder
        .iter()
        .position(|&byte| byte == needle)
        .map(|rel| offset + rel)
}

#[inline]
pub(super) fn rfind_byte_swar(bytes: &[u8], needle: u8) -> Option<usize> {
    const LO_ONES: u64 = 0x0101_0101_0101_0101;
    const HI_BITS: u64 = 0x8080_8080_8080_8080;
    let spread = LO_ONES * u64::from(needle);
    let mut pos = bytes.len();
    while pos >= 8 {
        pos -= 8;
        let chunk = <[u8; 8]>::try_from(&bytes[pos..pos + 8]).unwrap_or([0; 8]);
        let xored = u64::from_le_bytes(chunk) ^ spread;
        let match_hi = xored.wrapping_sub(LO_ONES) & !xored & HI_BITS;
        if match_hi != 0 {
            return Some(pos + 7 - (match_hi.leading_zeros() as usize >> 3));
        }
    }
    bytes[..pos].iter().rposition(|&byte| byte == needle)
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
