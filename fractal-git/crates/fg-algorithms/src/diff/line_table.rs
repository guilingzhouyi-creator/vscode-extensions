//! Module: fg-algorithms::diff::line_table — SoA Line Table & Edge Trimmer
//! File Path: crates/fg-algorithms/src/diff/line_table.rs
//! Architecture Role: Stores line byte boundaries and 64-bit hashes in Structure-of-Arrays
//!   layout (16 bytes per line without lifetime coupling) and trims common line-aligned
//!   prefix/suffix regions before splitting large files.

use fg_core::simd::{common_prefix_len_simd, common_suffix_len_simd, find_newlines_into};

const FX_MIX_KEY: u64 = 0x517cc1b727220a95;

/// Compact Structure-of-Arrays table of line byte spans and 64-bit FxHash digests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineTable {
    /// Inclusive start byte offset per line.
    pub starts: Vec<u32>,
    /// Exclusive end byte offset per line (includes trailing `\n` when present).
    pub ends: Vec<u32>,
    /// 64-bit FxHash digest per line.
    pub hashes: Vec<u64>,
}

impl LineTable {
    /// Builds a `LineTable` in a single pass over `bytes`, offsetting positions by `base_offset`.
    pub fn from_slice(bytes: &[u8], base_offset: u32) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        let estimated_lines = (bytes.len() / 32).max(4);
        let mut starts = Vec::with_capacity(estimated_lines);
        let mut ends = Vec::with_capacity(estimated_lines);
        let mut hashes = Vec::with_capacity(estimated_lines);
        let mut nl_offsets = Vec::with_capacity(estimated_lines);
        find_newlines_into(bytes, &mut nl_offsets);

        let mut cursor = 0usize;
        for &nl_pos in &nl_offsets {
            let end = nl_pos as usize + 1;
            starts.push(base_offset.saturating_add(cursor as u32));
            ends.push(base_offset.saturating_add(end as u32));
            hashes.push(fx_hash_bytes(&bytes[cursor..end]));
            cursor = end;
        }

        if cursor < bytes.len() {
            starts.push(base_offset.saturating_add(cursor as u32));
            ends.push(base_offset.saturating_add(bytes.len() as u32));
            hashes.push(fx_hash_bytes(&bytes[cursor..]));
        }

        Self {
            starts,
            ends,
            hashes,
        }
    }

    /// Builds a `LineTable` with line byte spans only, skipping per-line FxHash computation.
    pub fn from_slice_spans_only(bytes: &[u8], base_offset: u32) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        let estimated_lines = (bytes.len() / 32).max(4);
        let mut starts = Vec::with_capacity(estimated_lines);
        let mut ends = Vec::with_capacity(estimated_lines);
        let mut nl_offsets = Vec::with_capacity(estimated_lines);
        find_newlines_into(bytes, &mut nl_offsets);

        let mut cursor = 0usize;
        for &nl_pos in &nl_offsets {
            let end = nl_pos as usize + 1;
            starts.push(base_offset.saturating_add(cursor as u32));
            ends.push(base_offset.saturating_add(end as u32));
            cursor = end;
        }

        if cursor < bytes.len() {
            starts.push(base_offset.saturating_add(cursor as u32));
            ends.push(base_offset.saturating_add(bytes.len() as u32));
        }

        Self {
            starts,
            ends,
            hashes: Vec::new(),
        }
    }

    /// Number of lines indexed in this table.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// Returns `true` when the table contains zero lines.
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// Borrows the raw bytes of line `idx` from `src`, returning empty slice if out of bounds.
    pub fn line_bytes<'a>(&self, src: &'a [u8], idx: usize) -> &'a [u8] {
        let Some(&start) = self.starts.get(idx) else {
            return &[];
        };
        let Some(&end) = self.ends.get(idx) else {
            return &[];
        };
        src.get(start as usize..end as usize).unwrap_or(&[])
    }

    /// Borrows the UTF-8 slice of line `idx` from `src`, returning `""` if out of bounds.
    pub fn line_str<'a>(&self, src: &'a str, idx: usize) -> &'a str {
        let Some(&start) = self.starts.get(idx) else {
            return "";
        };
        let Some(&end) = self.ends.get(idx) else {
            return "";
        };
        src.get(start as usize..end as usize).unwrap_or("")
    }
}

/// Computes a fast 64-bit FxHash digest over an arbitrary byte slice.
#[inline]
pub fn fx_hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0u64;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for &word in chunks {
        let val = u64::from_le_bytes(word);
        hash = (hash.rotate_left(5) ^ val).wrapping_mul(FX_MIX_KEY);
    }
    if !remainder.is_empty() {
        let mut tail = 0u64;
        for (offset, &byte_val) in remainder.iter().enumerate() {
            tail |= (byte_val as u64) << (offset * 8);
        }
        hash = (hash.rotate_left(5) ^ tail).wrapping_mul(FX_MIX_KEY);
    }
    hash ^ (bytes.len() as u64).wrapping_mul(FX_MIX_KEY)
}

/// Finds `(prefix_bytes, suffix_bytes)` strictly aligned to `\n` line boundaries so unchanged
/// head and tail sections are skipped before line splitting.
pub fn common_line_edges(old: &[u8], new: &[u8]) -> (usize, usize) {
    let lcp = common_prefix_len_simd(old, new);
    if lcp == old.len() && lcp == new.len() {
        return (old.len(), 0);
    }

    let prefix_bytes = match old[..lcp].iter().rposition(|&byte_val| byte_val == b'\n') {
        Some(nl_pos) => nl_pos + 1,
        None => 0,
    };

    let old_rem = &old[prefix_bytes..];
    let new_rem = &new[prefix_bytes..];
    let lcs = common_suffix_len_simd(old_rem, new_rem);
    if lcs == 0 {
        return (prefix_bytes, 0);
    }

    let old_boundary_ok = lcs == old_rem.len() || old_rem[old_rem.len() - lcs - 1] == b'\n';
    let new_boundary_ok = lcs == new_rem.len() || new_rem[new_rem.len() - lcs - 1] == b'\n';
    if old_boundary_ok && new_boundary_ok {
        return (prefix_bytes, lcs);
    }

    let common_tail = &old_rem[old_rem.len() - lcs..];
    let suffix_bytes = match common_tail.iter().position(|&byte_val| byte_val == b'\n') {
        Some(nl_pos) => lcs - (nl_pos + 1),
        None => 0,
    };

    (prefix_bytes, suffix_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_line_edges_handles_boundaries_and_missing_newlines() {
        assert_eq!(common_line_edges(b"a\nb\nc\n", b"a\nb\nc\n"), (6, 0));
        assert_eq!(common_line_edges(b"a\nb\nc\n", b"a\nx\nc\n"), (2, 2));
        assert_eq!(common_line_edges(b"foo\nbar", b"foo\nbar\nbaz"), (4, 0));
        assert_eq!(common_line_edges(b"b\n", b"xb\n"), (0, 0));
        assert_eq!(common_line_edges(b"a\nb\n", b"a\nx\nb\n"), (2, 2));
        assert_eq!(common_line_edges(b"x\nb", b"y\nb"), (0, 1));
        assert_eq!(common_line_edges(b"a\n", b"a"), (0, 0));
    }

    #[test]
    fn line_table_round_trips_with_base_offset() {
        let full = "head\nalpha\nbeta\ntail\n";
        let core = &full[5..16];
        let table = LineTable::from_slice(core.as_bytes(), 5);
        assert_eq!(table.len(), 2);
        assert_eq!(table.line_str(full, 0), "alpha\n");
        assert_eq!(table.line_str(full, 1), "beta\n");
        assert_eq!(table.line_bytes(full.as_bytes(), 99), b"");
    }
}
