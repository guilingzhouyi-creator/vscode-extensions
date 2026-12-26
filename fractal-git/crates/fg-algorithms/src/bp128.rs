//! Module: fg-algorithms::bp128 — 128-Integer Block Bitpacking (BP128) Codec
//! File Path: crates/fg-algorithms/src/bp128.rs
//! Architecture Role: Pure-safe, auto-vectorizable 128-integer bitpacking codec inspired by
//!   Lemire / Tantivy BP128. Compresses `IdDag` segment bounds, generation numbers, and parent lists
//!   by stripping unused leading bits per 128-integer block.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

/// Block size for BP128 fixed-width bitpacking.
pub const BP128_BLOCK_LEN: usize = 128;

/// Packs a single block (`<= 128` items) into `out` after computing its minimal bit width.
#[inline]
fn pack_block_into(block: &[u32], out: &mut Vec<u8>) {
    let bits = block_bit_width(block);
    out.push(bits);
    pack_fixed_width(block, bits, out);
}

/// Packs a slice of `u32` integers into compact BP128 blocks (`128` values per block + tail) into `out`.
pub fn pack_u32_slice_into(values: &[u32], out: &mut Vec<u8>) {
    let count = u32::try_from(values.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 0usize;
    while offset < values.len() {
        let take = BP128_BLOCK_LEN.min(values.len() - offset);
        pack_block_into(&values[offset..offset + take], out);
        offset += take;
    }
}

/// Packs a sorted non-decreasing `u32` sequence via delta encoding followed by BP128 compression.
///
/// Uses a fixed `[u32; 128]` stack buffer so monotonic sequence encoding allocates zero transient
/// delta vectors (`FGT-PRF-001`).
pub fn pack_monotonic_u32_into(values: &[u32], out: &mut Vec<u8>) {
    let count = u32::try_from(values.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    let mut delta_block = [0u32; BP128_BLOCK_LEN];
    let mut prev = 0u32;
    let mut offset = 0usize;
    while offset < values.len() {
        let take = BP128_BLOCK_LEN.min(values.len() - offset);
        for (slot, &val) in delta_block[..take]
            .iter_mut()
            .zip(values[offset..offset + take].iter())
        {
            *slot = val.saturating_sub(prev);
            prev = val;
        }
        pack_block_into(&delta_block[..take], out);
        offset += take;
    }
}

/// Decodes BP128-packed bytes back into `out`, returning total input bytes consumed or `None` on corruption.
#[must_use]
pub fn unpack_u32_slice_from(raw: &[u8], out: &mut Vec<u32>) -> Option<usize> {
    if raw.len() < 4 {
        return None;
    }
    let total_count = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    let mut cursor = 4usize;
    out.clear();
    out.reserve(total_count.min(65_536));
    let mut decoded = 0usize;
    while decoded < total_count {
        let bits = *raw.get(cursor)?;
        cursor += 1;
        if bits > 32 {
            return None;
        }
        let block_count = BP128_BLOCK_LEN.min(total_count - decoded);
        let packed_bytes = packed_byte_len(block_count, bits);
        let block_bytes = raw.get(cursor..cursor + packed_bytes)?;
        unpack_fixed_width(block_bytes, (block_count, bits), out);
        cursor += packed_bytes;
        decoded += block_count;
    }
    Some(cursor)
}

/// Decodes delta-encoded BP128 bytes into a sorted non-decreasing `Vec<u32>`.
#[must_use]
pub fn unpack_monotonic_u32_from(raw: &[u8], out: &mut Vec<u32>) -> Option<usize> {
    let consumed = unpack_u32_slice_from(raw, out)?;
    let mut acc = 0u32;
    let (quads, remainder) = out.as_chunks_mut::<4>();
    for quad in quads {
        let s0 = acc.wrapping_add(quad[0]);
        let s1 = s0.wrapping_add(quad[1]);
        let s2 = s1.wrapping_add(quad[2]);
        let s3 = s2.wrapping_add(quad[3]);
        *quad = [s0, s1, s2, s3];
        acc = s3;
    }
    for slot in remainder {
        acc = acc.wrapping_add(*slot);
        *slot = acc;
    }
    Some(consumed)
}

#[inline]
fn block_bit_width(block: &[u32]) -> u8 {
    let mut or_acc = 0u32;
    for &val in block {
        or_acc |= val;
    }
    if or_acc == 0 {
        0
    } else {
        (32 - or_acc.leading_zeros()) as u8
    }
}

#[inline]
const fn packed_byte_len(count: usize, bits: u8) -> usize {
    if bits == 0 || count == 0 {
        0
    } else {
        count.saturating_mul(bits as usize).div_ceil(8)
    }
}

fn pack_fixed_width(block: &[u32], bits: u8, out: &mut Vec<u8>) {
    match bits {
        0 => return,
        8 => {
            out.reserve(block.len());
            for &val in block {
                out.push(val as u8);
            }
            return;
        }
        16 => {
            out.reserve(block.len() * 2);
            for &val in block {
                out.extend_from_slice(&(val as u16).to_le_bytes());
            }
            return;
        }
        32 => {
            out.reserve(block.len() * 4);
            for &val in block {
                out.extend_from_slice(&val.to_le_bytes());
            }
            return;
        }
        _ => {}
    }
    if block.is_empty() {
        return;
    }
    let byte_len = packed_byte_len(block.len(), bits);
    let base = out.len();
    out.resize(base + byte_len, 0);
    let dst = &mut out[base..];
    let mut bit_buf = 0u64;
    let mut bit_cnt = 0u32;
    let mut byte_idx = 0usize;
    let width = u32::from(bits);
    for &val in block {
        bit_buf |= u64::from(val) << bit_cnt;
        bit_cnt += width;
        while bit_cnt >= 8 {
            dst[byte_idx] = (bit_buf & 0xFF) as u8;
            byte_idx += 1;
            bit_buf >>= 8;
            bit_cnt -= 8;
        }
    }
    if bit_cnt > 0 && byte_idx < dst.len() {
        dst[byte_idx] = (bit_buf & 0xFF) as u8;
    }
}

fn unpack_fixed_width(src: &[u8], spec: (usize, u8), out: &mut Vec<u32>) {
    let (count, bits) = spec;
    match bits {
        0 => {
            out.resize(out.len() + count, 0);
            return;
        }
        8 => {
            out.extend(src.iter().take(count).map(|&b| u32::from(b)));
            return;
        }
        16 => {
            for &chunk in src.as_chunks::<2>().0.iter().take(count) {
                out.push(u32::from(u16::from_le_bytes(chunk)));
            }
            return;
        }
        32 => {
            for &chunk in src.as_chunks::<4>().0.iter().take(count) {
                out.push(u32::from_le_bytes(chunk));
            }
            return;
        }
        _ => {}
    }
    let width = u32::from(bits);
    let mask = (1u64 << width) - 1;
    let mut bit_buf = 0u64;
    let mut bit_cnt = 0u32;
    let mut src_idx = 0usize;
    for _ in 0..count {
        while bit_cnt < width && src_idx < src.len() {
            bit_buf |= u64::from(src[src_idx]) << bit_cnt;
            bit_cnt += 8;
            src_idx += 1;
        }
        out.push((bit_buf & mask) as u32);
        bit_buf >>= width;
        bit_cnt = bit_cnt.saturating_sub(width);
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::{
        pack_monotonic_u32_into, pack_u32_slice_into, unpack_monotonic_u32_from,
        unpack_u32_slice_from,
    };

    #[kani::proof]
    #[kani::unwind(8)]
    fn prove_bp128_roundtrip_and_corrupt_safety() {
        let a: u32 = kani::any();
        let b: u32 = kani::any();
        let c: u32 = kani::any();
        let vals = [a, b, c];
        let mut packed = Vec::new();
        pack_u32_slice_into(&vals, &mut packed);
        let mut unpacked = Vec::new();
        assert_eq!(
            unpack_u32_slice_from(&packed, &mut unpacked),
            Some(packed.len())
        );
        assert_eq!(unpacked.as_slice(), &vals);

        let d0: u16 = kani::any();
        let d1: u16 = kani::any();
        let mono = [u32::from(d0), u32::from(d0) + u32::from(d1)];
        let mut m_packed = Vec::new();
        pack_monotonic_u32_into(&mono, &mut m_packed);
        let mut m_unpacked = Vec::new();
        assert_eq!(
            unpack_monotonic_u32_from(&m_packed, &mut m_unpacked),
            Some(m_packed.len())
        );
        assert_eq!(m_unpacked.as_slice(), &mono);
    }
}

#[cfg(test)]
#[path = "bp128_tests.rs"]
mod tests;
