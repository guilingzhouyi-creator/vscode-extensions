//! Module: fg-algorithms::bp128 — 128-Integer Block Bitpacking (BP128) Codec
//! File Path: crates/fg-algorithms/src/bp128.rs
//! Architecture Role: Pure-safe, auto-vectorizable 128-integer bitpacking codec inspired by
//!   Lemire / Tantivy BP128. Compresses `IdDag` segment bounds, generation numbers, and parent lists
//!   by stripping unused leading bits per 128-integer block.
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

/// Block size for BP128 fixed-width bitpacking.
pub const BP128_BLOCK_LEN: usize = 128;

/// Packs a slice of `u32` integers into compact BP128 blocks (`128` values per block + tail) into `out`.
pub fn pack_u32_slice_into(values: &[u32], out: &mut Vec<u8>) {
    let count = u32::try_from(values.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 0usize;
    while offset < values.len() {
        let take = BP128_BLOCK_LEN.min(values.len() - offset);
        let block = &values[offset..offset + take];
        let bits = block_bit_width(block);
        out.push(bits);
        pack_fixed_width(block, bits, out);
        offset += take;
    }
}

/// Packs a sorted non-decreasing `u32` sequence via delta encoding followed by BP128 compression.
pub fn pack_monotonic_u32_into(values: &[u32], out: &mut Vec<u8>) {
    let mut deltas = Vec::with_capacity(values.len());
    let mut prev = 0u32;
    for &val in values {
        deltas.push(val.saturating_sub(prev));
        prev = val;
    }
    pack_u32_slice_into(&deltas, out);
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
    for slot in out.iter_mut() {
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
    if bits == 0 || block.is_empty() {
        return;
    }
    if bits == 32 {
        for &val in block {
            out.extend_from_slice(&val.to_le_bytes());
        }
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
    if bits == 0 {
        out.resize(out.len() + count, 0);
        return;
    }
    if bits == 32 {
        for &chunk in src.as_chunks::<4>().0.iter().take(count) {
            out.push(u32::from_le_bytes(chunk));
        }
        return;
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

#[cfg(test)]
#[path = "bp128_tests.rs"]
mod tests;
