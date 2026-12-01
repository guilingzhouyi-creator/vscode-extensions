//! Module: fg-storage — Git Commit-Graph Changed-Path Bloom Filters (`BIDX`/`BDAT`)
//! File Path: crates/fg-storage/src/commit_graph_bloom.rs
//! Architecture Role: Implements Git-compatible `BIDX` and `BDAT` changed-path Bloom filter
//!   encoding, validation, and zero-allocation membership probing using Murmur3-32 double hashing.
//! Dependencies & Triggers: Consumed by `commit_graph.rs`, `commit_graph_chain.rs`, `taxis_cmd::log`,
//!   and `taxis_cmd::view_cmd::revset_graph`.
//! Responsibilities: Interoperable `hash_version` 1/2 Murmur3-32 hashing, prefix expansion,
//!   empty/truncated sentinel handling, and $O(k)$ negative pruning with zero false negatives.
//! Exit Semantics & Design Rationale:
//!   - Preserves Git `bloom.c` hash constants and seed values so system Git and Taxis exchange
//!     `commit-graph` files carrying `BIDX`/`BDAT` chunks transparently.
//!   - Probe path performs zero heap allocations by slicing prefixes directly from `&str`.
//!
//! Domain Governance Rules: FGT-STO-001, FGT-ALG-001, FGT-PRF-001.

use std::collections::BTreeSet;

/// Git `bloom.c` default seed 0 for Kirsch-Mitzenmacher double hashing.
pub const BLOOM_SEED_0: u32 = 0x293a_e76f;

/// Git `bloom.c` default seed 1 for Kirsch-Mitzenmacher double hashing.
pub const BLOOM_SEED_1: u32 = 0x7e64_6e2c;

/// Git `bloom.c` default number of hash functions per inserted path.
pub const BLOOM_NUM_HASHES: u32 = 7;

/// Git `bloom.c` default filter density in bits per changed path key.
pub const BLOOM_BITS_PER_ENTRY: u32 = 10;

/// Git `bloom.c` ceiling on unique keys before emitting the `[0xff]` truncated sentinel.
pub const MAX_CHANGED_PATHS: usize = 512;

/// `BDAT` chunk header byte width (`hash_version`, `num_hashes`, `bits_per_entry`).
pub const BDAT_HEADER_LEN: usize = 12;

/// Git Bloom filter encoding version written by Taxis (`2` = unsigned byte Murmur3-32).
pub const BLOOM_HASH_VERSION_UNSIGNED: u32 = 2;

/// Sentinel payload written when a commit introduces zero changed paths relative to first parent.
const SENTINEL_EMPTY: u8 = 0x00;

/// Sentinel payload written when changed keys exceed [`MAX_CHANGED_PATHS`] or cannot be trusted.
pub(crate) const SENTINEL_TRUNCATED: u8 = 0xff;

/// Header parameters extracted from a `commit-graph` `BDAT` chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangedPathBloomSettings {
    /// Hash byte-sign interpretation (`1` = signed `i8` format, `2` = unsigned `u8` format).
    pub hash_version: u32,
    /// Number of hash probes `k` per key (`7` in standard Git).
    pub num_hashes: u32,
    /// Bits allocated per inserted key (`10` in standard Git).
    pub bits_per_entry: u32,
}

impl Default for ChangedPathBloomSettings {
    fn default() -> Self {
        Self {
            hash_version: BLOOM_HASH_VERSION_UNSIGNED,
            num_hashes: BLOOM_NUM_HASHES,
            bits_per_entry: BLOOM_BITS_PER_ENTRY,
        }
    }
}

/// Zero-copy borrowed view over one commit's `BDAT` Bloom filter slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangedPathBloomRef<'a> {
    bytes: &'a [u8],
    settings: ChangedPathBloomSettings,
}

impl<'a> ChangedPathBloomRef<'a> {
    /// Wraps a raw filter slice with validated `BDAT` settings.
    #[must_use]
    pub const fn new(bytes: &'a [u8], settings: ChangedPathBloomSettings) -> Self {
        Self { bytes, settings }
    }

    /// Returns the raw underlying Bloom bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Reports whether this filter represents an empty diff (`[0x00]`).
    #[must_use]
    pub fn is_empty_sentinel(&self) -> bool {
        self.bytes == [SENTINEL_EMPTY]
    }

    /// Reports whether this filter exceeded [`MAX_CHANGED_PATHS`] or cannot prune (`[0xff]`).
    #[must_use]
    pub fn is_truncated_sentinel(&self) -> bool {
        self.bytes.is_empty() || self.bytes == [SENTINEL_TRUNCATED]
    }

    /// Conservatively tests whether `path` (file or directory prefix) may appear in this commit's
    /// first-parent diff.
    ///
    /// A return value of `false` proves zero changes at or beneath `path` when the commit has at
    /// most one parent. Performs zero heap allocations.
    #[must_use]
    pub fn may_contain_path(&self, path: &str) -> bool {
        let normalized = path.trim_start_matches("./").trim_matches('/');
        if normalized.is_empty() {
            return true;
        }
        if self.is_empty_sentinel() {
            return false;
        }
        if self.is_truncated_sentinel() {
            return true;
        }
        let Some(total_bits_usize) = self.bytes.len().checked_mul(8) else {
            return true;
        };
        let Ok(total_bits) = u32::try_from(total_bits_usize) else {
            return true;
        };
        if total_bits == 0 || self.settings.num_hashes == 0 {
            return true;
        }

        let key = normalized.as_bytes();
        let h0 = murmur3_seeded(BLOOM_SEED_0, key, self.settings.hash_version);
        let h1 = murmur3_seeded(BLOOM_SEED_1, key, self.settings.hash_version);
        for probe in 0..self.settings.num_hashes {
            let bit_pos = h0.wrapping_add(probe.wrapping_mul(h1)) % total_bits;
            let byte_idx = (bit_pos >> 3) as usize;
            let bit_mask = 1u8 << (bit_pos & 7);
            if (self.bytes[byte_idx] & bit_mask) == 0 {
                return false;
            }
        }
        true
    }
}

/// Evaluates whether a commit's changed-path Bloom filter could intersect any normalized `pathspecs`.
///
/// Always returns `true` for empty or root `"."` pathspecs. Performs zero heap allocations.
#[must_use]
pub fn pathspecs_may_match_bloom(pathspecs: &[String], bloom: ChangedPathBloomRef<'_>) -> bool {
    if pathspecs.is_empty() {
        return true;
    }
    if bloom.is_empty_sentinel() {
        return false;
    }
    if bloom.is_truncated_sentinel() {
        return true;
    }
    for raw_spec in pathspecs {
        let clean = raw_spec.trim_start_matches("./").trim_matches('/');
        if clean.is_empty() || clean == "." {
            return true;
        }
        if bloom.may_contain_path(clean) {
            return true;
        }
    }
    false
}

/// Encodes normalized changed paths (and all non-empty directory prefixes) into a Git `BDAT` filter.
///
/// Emits `[0x00]` when empty, `[0xff]` when `truncated` or unique keys exceed [`MAX_CHANGED_PATHS`],
/// and a `hash_version == 2` Murmur3-32 filter otherwise.
#[must_use]
pub fn encode_changed_path_bloom(paths: &[String], truncated: bool) -> Vec<u8> {
    if truncated || paths.len() > MAX_CHANGED_PATHS {
        return vec![SENTINEL_TRUNCATED];
    }
    if paths.is_empty() {
        return vec![SENTINEL_EMPTY];
    }

    let mut unique_keys: BTreeSet<&str> = BTreeSet::new();
    let mut overflow = false;
    for raw_path in paths {
        let trimmed = raw_path.trim_start_matches("./").trim_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        if !insert_path_and_prefixes(trimmed, &mut unique_keys) {
            overflow = true;
            break;
        }
    }
    if overflow {
        return vec![SENTINEL_TRUNCATED];
    }

    if unique_keys.is_empty() {
        return vec![SENTINEL_EMPTY];
    }

    let bit_count = unique_keys
        .len()
        .saturating_mul(BLOOM_BITS_PER_ENTRY as usize);
    let byte_len = bit_count.div_ceil(8).max(1);
    let total_bits = (byte_len * 8) as u32;
    let mut bytes = vec![0u8; byte_len];

    for key in unique_keys {
        let raw_key = key.as_bytes();
        let h0 = murmur3_seeded(BLOOM_SEED_0, raw_key, BLOOM_HASH_VERSION_UNSIGNED);
        let h1 = murmur3_seeded(BLOOM_SEED_1, raw_key, BLOOM_HASH_VERSION_UNSIGNED);
        for probe in 0..BLOOM_NUM_HASHES {
            let bit_pos = h0.wrapping_add(probe.wrapping_mul(h1)) % total_bits;
            bytes[(bit_pos >> 3) as usize] |= 1u8 << (bit_pos & 7);
        }
    }
    bytes
}

fn insert_path_and_prefixes<'a>(path: &'a str, out: &mut BTreeSet<&'a str>) -> bool {
    for (idx, byte) in path.bytes().enumerate() {
        if byte == b'/' && idx > 0 {
            out.insert(&path[..idx]);
            if out.len() > MAX_CHANGED_PATHS {
                return false;
            }
        }
    }
    out.insert(path);
    out.len() <= MAX_CHANGED_PATHS
}

/// Computes Git `bloom.c` compatible Murmur3-32 hash for `hash_version` `1` or `2`.
#[must_use]
pub fn murmur3_seeded(seed: u32, data: &[u8], hash_version: u32) -> u32 {
    const C1: u32 = 0xcc9e_2d51;
    const C2: u32 = 0x1b87_3593;
    const R1: u32 = 15;
    const R2: u32 = 13;
    const M: u32 = 5;
    const N: u32 = 0xe654_6b64;

    let mut hash = seed;
    let block_count = data.len() / 4;
    for block_idx in 0..block_count {
        let base = block_idx * 4;
        let b0 = bloom_byte(data[base], hash_version);
        let b1 = bloom_byte(data[base + 1], hash_version);
        let b2 = bloom_byte(data[base + 2], hash_version);
        let b3 = bloom_byte(data[base + 3], hash_version);
        let k = b0 | (b1 << 8) | (b2 << 16) | (b3 << 24);
        let k = k.wrapping_mul(C1).rotate_left(R1).wrapping_mul(C2);
        hash ^= k;
        hash = hash.rotate_left(R2).wrapping_mul(M).wrapping_add(N);
    }

    let tail = &data[block_count * 4..];
    if !tail.is_empty() {
        let mut k = 0u32;
        if tail.len() >= 3 {
            k ^= bloom_byte(tail[2], hash_version) << 16;
        }
        if tail.len() >= 2 {
            k ^= bloom_byte(tail[1], hash_version) << 8;
        }
        k ^= bloom_byte(tail[0], hash_version);
        k = k.wrapping_mul(C1).rotate_left(R1).wrapping_mul(C2);
        hash ^= k;
    }

    hash ^= data.len() as u32;
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2_ae35);
    hash ^= hash >> 16;
    hash
}

#[inline]
fn bloom_byte(byte: u8, hash_version: u32) -> u32 {
    if hash_version == 1 {
        (byte as i8) as i32 as u32
    } else {
        u32::from(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_truncated_sentinels_behave_soundly() {
        let settings = ChangedPathBloomSettings::default();
        let empty = encode_changed_path_bloom(&[], false);
        assert_eq!(empty, vec![0x00]);
        let empty_ref = ChangedPathBloomRef::new(&empty, settings);
        assert!(empty_ref.is_empty_sentinel());
        assert!(!empty_ref.may_contain_path("src/lib.rs"));
        assert!(empty_ref.may_contain_path(""));

        let truncated = encode_changed_path_bloom(&[], true);
        assert_eq!(truncated, vec![0xff]);
        let trunc_ref = ChangedPathBloomRef::new(&truncated, settings);
        assert!(trunc_ref.is_truncated_sentinel());
        assert!(trunc_ref.may_contain_path("anything/at/all.rs"));
    }

    #[test]
    fn prefix_expansion_matches_all_ancestors_without_false_negatives() {
        let paths = vec![
            "crates/fg-storage/src/commit_graph.rs".to_owned(),
            "docs/README.md".to_owned(),
        ];
        let encoded = encode_changed_path_bloom(&paths, false);
        let bloom = ChangedPathBloomRef::new(&encoded, ChangedPathBloomSettings::default());
        for expected in [
            "crates",
            "crates/fg-storage",
            "crates/fg-storage/src",
            "crates/fg-storage/src/commit_graph.rs",
            "docs",
            "docs/README.md",
        ] {
            assert!(bloom.may_contain_path(expected), "must match {expected}");
        }
        assert!(pathspecs_may_match_bloom(
            &["crates/fg-storage".to_owned()],
            bloom
        ));
        assert!(!pathspecs_may_match_bloom(
            &["completely-unrelated-dir-xyz/file.txt".to_owned()],
            bloom
        ));
    }

    #[test]
    fn exceeds_max_changed_paths_emits_truncated_sentinel() {
        let many: Vec<String> = (0..=MAX_CHANGED_PATHS)
            .map(|idx| format!("f_{idx}.rs"))
            .collect();
        let encoded = encode_changed_path_bloom(&many, false);
        assert_eq!(encoded, vec![SENTINEL_TRUNCATED]);
    }
}
