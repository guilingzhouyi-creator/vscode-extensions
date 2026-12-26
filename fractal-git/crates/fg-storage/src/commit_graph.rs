//! Module: fg-storage — Git Commit-Graph Binary Codec & Fast Traversal Index
//! File Path: crates/fg-storage/src/commit_graph.rs
//! Architecture Role: Implements official Git Commit-Graph binary format
//!   (`.git/objects/info/commit-graph`), enabling O(1) fanout commit lookups, O(log N) binary
//!   search, and instant topological ordering.
//! Dependencies & Triggers: Utilized by loose/pack storage layers, DAG walker, and Taxis CLI.
//! Responsibilities: Generation number indexing, binary serialization, and integrity verification.
//! Exit Semantics & Design Rationale: fully interoperable with Git `commit-graph.c` chunk layout
//!   (CGPH magic, OIDF, OIDL, and CDAT chunks) eliminating commit object traversal latency.

use crate::backends::fanout::{binary_search_oid_table, fanout_range, OID_LEN};
use crate::commit_graph_bloom::{
    ChangedPathBloomRef, ChangedPathBloomSettings, BDAT_HEADER_LEN, BLOOM_BITS_PER_ENTRY,
    BLOOM_HASH_VERSION_UNSIGNED, BLOOM_NUM_HASHES, SENTINEL_TRUNCATED,
};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FastOidMap, Oid};
use fg_core::write_file_atomic;
pub use fg_object::SmallParentList;
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::Path;

const COMMIT_GRAPH_MAGIC: &[u8; 4] = b"CGPH";
const COMMIT_GRAPH_VERSION: u8 = 1;
const COMMIT_GRAPH_HASH_SHA1: u8 = 1;
const CHUNK_ID_OIDF: &[u8; 4] = b"OIDF";
const CHUNK_ID_OIDL: &[u8; 4] = b"OIDL";
const CHUNK_ID_CDAT: &[u8; 4] = b"CDAT";
const CHUNK_ID_EDGE: &[u8; 4] = b"EDGE";
const CHUNK_ID_BASE: &[u8; 4] = b"BASE";
const CHUNK_ID_BIDX: &[u8; 4] = b"BIDX";
const CHUNK_ID_BDAT: &[u8; 4] = b"BDAT";
const NO_PARENT_MARKER: u32 = 0x7000_0000;
const OCTOPUS_EDGE_BIT: u32 = 0x8000_0000;
/// Saturated commit-graph v1 generation sentinel (`2^30 - 1`), which cannot prune ancestry.
pub const MAX_COMMIT_GRAPH_GENERATION: u32 = 0x3fff_ffff;

/// Normalized in-memory record for a commit indexed inside the commit-graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitGraphEntry {
    pub commit_oid: Oid,
    pub tree_oid: Oid,
    pub parent_oids: Vec<Oid>,
    pub generation: u32,
    pub timestamp_sec: u64,
}

/// Compact commit metadata from commit-graph keeping up to 2 parents inline on stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitGraphMeta {
    pub tree_oid: Oid,
    pub parents: SmallParentList,
    pub generation: u32,
    pub timestamp_sec: u64,
}

/// Binary serializer constructing official Git Commit-Graph (`CGPH`) files.
#[derive(Debug, Default)]
pub struct CommitGraphWriter {
    entries: Vec<(CommitGraphEntry, Option<Vec<u8>>)>,
}

impl CommitGraphWriter {
    /// Creates an empty commit-graph writer.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Appends a commit record for commit-graph compilation without a precomputed Bloom filter.
    pub fn add_commit(&mut self, entry: CommitGraphEntry) {
        self.entries.push((entry, None));
    }

    /// Appends a commit record alongside an optional encoded `BDAT` changed-path Bloom filter.
    pub fn add_commit_with_bloom(&mut self, entry: CommitGraphEntry, bloom: Option<Vec<u8>>) {
        self.entries.push((entry, bloom));
    }

    /// Compiles all registered commit entries into standard Git Commit-Graph binary bytes.
    pub fn build_bytes(&mut self) -> FractalResult<Vec<u8>> {
        // Sort commits lexicographically by OID as required by Git commit-graph specification
        self.entries.sort_by_key(|(entry, _)| entry.commit_oid);

        let num_commits = self.entries.len();
        let total_edge_words: usize = self
            .entries
            .iter()
            .filter(|(entry, _)| entry.parent_oids.len() > 2)
            .map(|(entry, _)| entry.parent_oids.len() - 1)
            .sum();
        if total_edge_words >= OCTOPUS_EDGE_BIT as usize {
            return Err(FractalError::ObjectCodec(
                "Commit-graph extra edge list overflows 31-bit index".to_string(),
            ));
        }
        let has_edge_chunk = total_edge_words > 0;
        let has_bloom_chunks = self.entries.iter().any(|(_, bloom)| bloom.is_some());
        let chunk_count = 3u8 + u8::from(has_edge_chunk) + if has_bloom_chunks { 2u8 } else { 0u8 };

        // Header: 8 bytes
        // Chunk Table: (chunk_count + 1 terminator) * 12 bytes
        let header_and_table_size = 8 + (usize::from(chunk_count) + 1) * 12;
        let oidf_offset = header_and_table_size as u64;
        let oidf_size = 256 * 4;
        let oidl_offset = oidf_offset + oidf_size as u64;
        let oidl_size = (num_commits * 20) as u64;
        let cdat_offset = oidl_offset + oidl_size;
        let cdat_size = (num_commits * 36) as u64;
        let edge_offset = cdat_offset + cdat_size;
        let edge_size = (total_edge_words * 4) as u64;
        let bidx_offset = edge_offset + edge_size;
        let bidx_size = if has_bloom_chunks {
            (num_commits * 4) as u64
        } else {
            0
        };
        let bdat_offset = bidx_offset + bidx_size;
        let bdat_payload_bytes: usize = if has_bloom_chunks {
            self.entries
                .iter()
                .map(|(_, bloom)| bloom.as_ref().map_or(1, Vec::len))
                .sum()
        } else {
            0
        };
        let bdat_size = if has_bloom_chunks {
            (BDAT_HEADER_LEN + bdat_payload_bytes) as u64
        } else {
            0
        };
        let file_data_end = bdat_offset + bdat_size;

        let total_file_size = (file_data_end + 20) as usize;
        let mut buffer = Vec::with_capacity(total_file_size);

        // 1. Header (8 bytes)
        buffer.extend_from_slice(COMMIT_GRAPH_MAGIC);
        buffer.push(COMMIT_GRAPH_VERSION);
        buffer.push(COMMIT_GRAPH_HASH_SHA1);
        buffer.push(chunk_count);
        buffer.push(0); // Base graph count = 0

        // 2. Chunk Table ((chunk_count + 1) * 12 bytes)
        buffer.extend_from_slice(CHUNK_ID_OIDF);
        buffer.extend_from_slice(&oidf_offset.to_be_bytes());

        buffer.extend_from_slice(CHUNK_ID_OIDL);
        buffer.extend_from_slice(&oidl_offset.to_be_bytes());

        buffer.extend_from_slice(CHUNK_ID_CDAT);
        buffer.extend_from_slice(&cdat_offset.to_be_bytes());

        if has_edge_chunk {
            buffer.extend_from_slice(CHUNK_ID_EDGE);
            buffer.extend_from_slice(&edge_offset.to_be_bytes());
        }
        if has_bloom_chunks {
            buffer.extend_from_slice(CHUNK_ID_BIDX);
            buffer.extend_from_slice(&bidx_offset.to_be_bytes());
            buffer.extend_from_slice(CHUNK_ID_BDAT);
            buffer.extend_from_slice(&bdat_offset.to_be_bytes());
        }

        // Terminator entry
        buffer.extend_from_slice(&[0u8; 4]);
        buffer.extend_from_slice(&file_data_end.to_be_bytes());

        // 3. OIDF (OID Fanout table, 256 * 4 bytes)
        let mut cumulative_count = 0u32;
        let mut commit_cursor = 0usize;
        for fanout_byte in 0..=255u8 {
            while commit_cursor < num_commits {
                let first_byte = self.entries[commit_cursor].0.commit_oid.as_bytes()[0];
                if first_byte <= fanout_byte {
                    cumulative_count += 1;
                    commit_cursor += 1;
                } else {
                    break;
                }
            }
            buffer.extend_from_slice(&cumulative_count.to_be_bytes());
        }

        // 4. OIDL (OID Lookup table, num_commits * 20 bytes)
        for (entry, _) in &self.entries {
            buffer.extend_from_slice(entry.commit_oid.as_bytes());
        }

        // Helper map to lookup commit position for parent encoding
        let mut position_map: FastOidMap<u32> =
            HashMap::with_capacity_and_hasher(num_commits, Default::default());
        for (pos_index, (entry, _)) in self.entries.iter().enumerate() {
            position_map.insert(entry.commit_oid, pos_index as u32);
        }

        let mut edge_words: Vec<u32> = Vec::with_capacity(total_edge_words);

        // 5. CDAT (Commit Data table, num_commits * 36 bytes)
        for (entry, _) in &self.entries {
            // 20 bytes: Tree OID
            buffer.extend_from_slice(entry.tree_oid.as_bytes());

            // 4 bytes: First parent position
            let first_parent_pos = entry
                .parent_oids
                .first()
                .and_then(|parent_oid| position_map.get(parent_oid).copied())
                .unwrap_or(NO_PARENT_MARKER);
            buffer.extend_from_slice(&first_parent_pos.to_be_bytes());

            // 4 bytes: Second parent position (or octopus EDGE index with MSB set)
            let second_parent_pos = if entry.parent_oids.len() <= 1 {
                NO_PARENT_MARKER
            } else if entry.parent_oids.len() == 2 {
                position_map
                    .get(&entry.parent_oids[1])
                    .copied()
                    .unwrap_or(NO_PARENT_MARKER)
            } else {
                let edge_start = u32::try_from(edge_words.len()).map_err(|_| {
                    FractalError::ObjectCodec("Commit-graph EDGE index overflow".to_string())
                })?;
                let remaining = &entry.parent_oids[1..];
                for (idx, parent_oid) in remaining.iter().enumerate() {
                    let pos = position_map
                        .get(parent_oid)
                        .copied()
                        .unwrap_or(NO_PARENT_MARKER);
                    let word = if idx + 1 == remaining.len() {
                        pos | OCTOPUS_EDGE_BIT
                    } else {
                        pos
                    };
                    edge_words.push(word);
                }
                OCTOPUS_EDGE_BIT | edge_start
            };
            buffer.extend_from_slice(&second_parent_pos.to_be_bytes());

            // 4 bytes: Top 30 bits = topological generation, low 2 bits = timestamp bits 32..33
            let generation_clamped = entry.generation.min(MAX_COMMIT_GRAPH_GENERATION);
            let high_timestamp_bits = ((entry.timestamp_sec >> 32) & 0x3) as u32;
            let generation_and_high_ts = (generation_clamped << 2) | high_timestamp_bits;
            buffer.extend_from_slice(&generation_and_high_ts.to_be_bytes());

            // 4 bytes: Low 32 bits of Unix commit timestamp
            let timestamp_low32 = (entry.timestamp_sec & 0xffff_ffff) as u32;
            buffer.extend_from_slice(&timestamp_low32.to_be_bytes());
        }

        // 6. Optional EDGE (Extra Edge List for 3+ parent octopus merges)
        for word in edge_words {
            buffer.extend_from_slice(&word.to_be_bytes());
        }

        // 7. Optional BIDX + BDAT (Changed-Path Bloom Filters)
        if has_bloom_chunks {
            let mut end_offset = 0u32;
            for (_, bloom) in &self.entries {
                let len = bloom.as_ref().map_or(1, Vec::len);
                let len_u32 = u32::try_from(len).map_err(|_| {
                    FractalError::ObjectCodec("Commit-graph BDAT filter overflows u32".into())
                })?;
                end_offset = end_offset.checked_add(len_u32).ok_or_else(|| {
                    FractalError::ObjectCodec("Commit-graph BIDX cumulative offset overflow".into())
                })?;
                buffer.extend_from_slice(&end_offset.to_be_bytes());
            }

            buffer.extend_from_slice(&BLOOM_HASH_VERSION_UNSIGNED.to_be_bytes());
            buffer.extend_from_slice(&BLOOM_NUM_HASHES.to_be_bytes());
            buffer.extend_from_slice(&BLOOM_BITS_PER_ENTRY.to_be_bytes());
            let truncated = [SENTINEL_TRUNCATED];
            for (_, bloom) in &self.entries {
                let slice = bloom.as_deref().unwrap_or(&truncated);
                buffer.extend_from_slice(slice);
            }
        }

        // 8. Trailing SHA-1 Checksum (20 bytes)
        let mut hasher = Sha1::new();
        hasher.update(&buffer);
        let checksum: [u8; 20] = hasher.finalize().into();
        buffer.extend_from_slice(&checksum);

        Ok(buffer)
    }

    /// Atomically persists the commit-graph to disk.
    pub fn write_to_file(&mut self, target_path: &Path) -> FractalResult<()> {
        let graph_bytes = self.build_bytes()?;
        write_file_atomic(target_path, &graph_bytes, true)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
struct BloomIndexMeta {
    bidx_offset: usize,
    bdat_data_offset: usize,
    bdat_data_len: usize,
    settings: ChangedPathBloomSettings,
}

/// Zero-copy reader & validator for Git Commit-Graph (`CGPH`) files.
///
/// A graph may be written as a chain: each file lists only its own commits, and a parent that lives
/// in an earlier file is recorded by position in that earlier file. The parent position therefore is
/// not always usable as an index into this file's own table, so [`Self::base_graph_count`] reports
/// whether a chain exists and [`Self::get_entry`] omits parents whose position lies outside the
/// local table instead of reading an unrelated slot.
#[derive(Debug, Clone)]
pub struct CommitGraphReader {
    binary_buffer: Vec<u8>,
    oidf_offset: usize,
    oidl_offset: usize,
    cdat_offset: usize,
    edge_offset: Option<usize>,
    edge_count: usize,
    base_offset: Option<usize>,
    base_chunk_count: usize,
    bloom: Option<BloomIndexMeta>,
    num_commits: usize,
    base_graph_count: u8,
}

impl CommitGraphReader {
    /// Sentinel value encoded in parent slots when no parent is present.
    pub(crate) const PARENT_ABSENT_MARKER: u32 = NO_PARENT_MARKER;

    /// Loads and validates a Commit-Graph binary from disk (including full SHA-1 verification).
    pub fn open(path: &Path) -> FractalResult<Self> {
        let file_bytes = std::fs::read(path)?;
        Self::from_bytes(file_bytes)
    }

    /// Loads a Commit-Graph binary for ancestry queries, validating header/chunk geometry without
    /// rehashing the entire file trailer.
    pub fn open_fast(path: &Path) -> FractalResult<Self> {
        let file_bytes = std::fs::read(path)?;
        Self::from_bytes_with_verify(file_bytes, false)
    }

    /// Parses and verifies a Commit-Graph binary from memory.
    pub fn from_bytes(raw_bytes: Vec<u8>) -> FractalResult<Self> {
        Self::from_bytes_with_verify(raw_bytes, true)
    }

    /// Parses and optionally checksum-verifies a Commit-Graph binary from memory.
    pub(crate) fn from_bytes_with_verify(
        raw_bytes: Vec<u8>,
        verify_checksum: bool,
    ) -> FractalResult<Self> {
        if raw_bytes.len() < 8 + 48 + 20 {
            return Err(FractalError::ObjectCodec(
                "Commit-graph data is too short for minimal header and chunks".to_string(),
            ));
        }

        // 1. Verify Magic and Version
        if &raw_bytes[0..4] != COMMIT_GRAPH_MAGIC {
            return Err(FractalError::ObjectCodec(
                "Invalid commit-graph magic header".to_string(),
            ));
        }
        if raw_bytes[4] != COMMIT_GRAPH_VERSION {
            return Err(FractalError::ObjectCodec(format!(
                "Unsupported commit-graph version: {}",
                raw_bytes[4]
            )));
        }
        if raw_bytes[5] != COMMIT_GRAPH_HASH_SHA1 {
            return Err(FractalError::ObjectCodec(format!(
                "Unsupported hash version: {}",
                raw_bytes[5]
            )));
        }

        // 2. Verify Trailing Checksum when strict verification is enabled
        let payload_len = raw_bytes.len() - 20;
        if verify_checksum {
            let mut hasher = Sha1::new();
            hasher.update(&raw_bytes[..payload_len]);
            let expected_checksum: [u8; 20] = hasher.finalize().into();
            if raw_bytes[payload_len..] != expected_checksum[..] {
                return Err(FractalError::ObjectCodec(
                    "Commit-graph checksum mismatch; corrupt file".to_string(),
                ));
            }
        }

        let chunk_count = raw_bytes[6] as usize;
        let base_graph_count_byte = raw_bytes[7];
        let mut oidf_offset = None;
        let mut oidl_offset = None;
        let mut cdat_offset = None;
        let mut edge_entry: Option<(usize, usize)> = None;
        let mut base_entry: Option<(usize, usize)> = None;
        let mut bidx_entry: Option<(usize, usize)> = None;
        let mut bdat_entry: Option<(usize, usize)> = None;
        let mut chunk_offsets: Vec<usize> = Vec::with_capacity(chunk_count.saturating_add(1));

        let mut cursor = 8usize;
        for chunk_idx in 0..chunk_count {
            let next_cursor = cursor
                .checked_add(12)
                .ok_or_else(|| codec_err("Commit-graph chunk directory offset overflow"))?;
            if next_cursor > payload_len {
                return Err(codec_err(
                    "Commit-graph chunk directory exceeds file bounds",
                ));
            }
            let chunk_id = &raw_bytes[cursor..cursor + 4];
            let offset_bytes: [u8; 8] = raw_bytes[cursor + 4..next_cursor]
                .try_into()
                .map_err(|_| codec_err("Slice conversion error"))?;
            let raw_chunk_offset = u64::from_be_bytes(offset_bytes);
            let chunk_offset = usize::try_from(raw_chunk_offset)
                .map_err(|_| codec_err("Commit-graph chunk offset overflows usize"))?;
            if chunk_offset >= payload_len {
                return Err(codec_err(
                    "Commit-graph chunk offset lies outside payload bounds",
                ));
            }

            chunk_offsets.push(chunk_offset);
            if chunk_id == CHUNK_ID_OIDF {
                oidf_offset = Some(chunk_offset);
            } else if chunk_id == CHUNK_ID_OIDL {
                oidl_offset = Some(chunk_offset);
            } else if chunk_id == CHUNK_ID_CDAT {
                cdat_offset = Some(chunk_offset);
            } else if chunk_id == CHUNK_ID_EDGE {
                edge_entry = Some((chunk_idx, chunk_offset));
            } else if chunk_id == CHUNK_ID_BASE {
                base_entry = Some((chunk_idx, chunk_offset));
            } else if chunk_id == CHUNK_ID_BIDX {
                bidx_entry = Some((chunk_idx, chunk_offset));
            } else if chunk_id == CHUNK_ID_BDAT {
                bdat_entry = Some((chunk_idx, chunk_offset));
            }
            cursor = next_cursor;
        }

        if let Some(term_end) = cursor.checked_add(12) {
            if term_end <= payload_len && raw_bytes[cursor..cursor + 4] == [0u8; 4] {
                let term_bytes: [u8; 8] = raw_bytes[cursor + 4..term_end]
                    .try_into()
                    .map_err(|_| FractalError::ObjectCodec("Slice conversion error".to_string()))?;
                let term_offset =
                    usize::try_from(u64::from_be_bytes(term_bytes)).map_err(|_| {
                        FractalError::ObjectCodec(
                            "Commit-graph terminator offset overflows usize".to_string(),
                        )
                    })?;
                if term_offset > payload_len {
                    return Err(FractalError::ObjectCodec(
                        "Commit-graph terminator offset exceeds payload bounds".to_string(),
                    ));
                }
                chunk_offsets.push(term_offset);
            }
        }

        let oidf_off = oidf_offset.ok_or_else(|| {
            FractalError::ObjectCodec("Missing OIDF chunk in commit-graph".to_string())
        })?;
        let oidl_off = oidl_offset.ok_or_else(|| {
            FractalError::ObjectCodec("Missing OIDL chunk in commit-graph".to_string())
        })?;
        let cdat_off = cdat_offset.ok_or_else(|| {
            FractalError::ObjectCodec("Missing CDAT chunk in commit-graph".to_string())
        })?;

        // Number of commits is fanout[255]
        let fanout_end = oidf_off.checked_add(256 * 4).ok_or_else(|| {
            FractalError::ObjectCodec("Commit-graph OIDF chunk offset overflow".to_string())
        })?;
        if fanout_end > payload_len {
            return Err(FractalError::ObjectCodec(
                "Commit-graph OIDF chunk exceeds file bounds".to_string(),
            ));
        }
        let fanout_last_slice = raw_bytes.get(fanout_end - 4..fanout_end).ok_or_else(|| {
            FractalError::ObjectCodec("Commit-graph OIDF slice out of bounds".to_string())
        })?;
        let last_fanout_bytes: [u8; 4] = fanout_last_slice
            .try_into()
            .map_err(|_| FractalError::ObjectCodec("Slice error".to_string()))?;
        let num_commits = u32::from_be_bytes(last_fanout_bytes) as usize;

        let oidl_span = num_commits.checked_mul(20).ok_or_else(|| {
            FractalError::ObjectCodec("Commit-graph OIDL span overflow".to_string())
        })?;
        let oidl_end = oidl_off.checked_add(oidl_span).ok_or_else(|| {
            FractalError::ObjectCodec("Commit-graph OIDL end offset overflow".to_string())
        })?;
        if oidl_end > payload_len {
            return Err(FractalError::ObjectCodec(
                "Commit-graph OIDL chunk exceeds file bounds".to_string(),
            ));
        }

        let cdat_span = num_commits.checked_mul(36).ok_or_else(|| {
            FractalError::ObjectCodec("Commit-graph CDAT span overflow".to_string())
        })?;
        let cdat_end = cdat_off.checked_add(cdat_span).ok_or_else(|| {
            FractalError::ObjectCodec("Commit-graph CDAT end offset overflow".to_string())
        })?;
        if cdat_end > payload_len {
            return Err(FractalError::ObjectCodec(
                "Commit-graph CDAT chunk exceeds file bounds".to_string(),
            ));
        }

        let (edge_offset, edge_count) = resolve_aligned_chunk_span(
            edge_entry,
            &chunk_offsets,
            payload_len,
            4,
            "Commit-graph EDGE chunk length is not 4-byte aligned",
        )?;
        let (base_offset, base_chunk_count) = resolve_aligned_chunk_span(
            base_entry,
            &chunk_offsets,
            payload_len,
            20,
            "Commit-graph BASE chunk length is not 20-byte aligned",
        )?;
        let bloom = resolve_bloom_index_meta(
            &raw_bytes,
            (bidx_entry, bdat_entry),
            &chunk_offsets,
            payload_len,
            num_commits,
        )?;

        Ok(Self {
            binary_buffer: raw_bytes,
            oidf_offset: oidf_off,
            oidl_offset: oidl_off,
            cdat_offset: cdat_off,
            edge_offset,
            edge_count,
            base_offset,
            base_chunk_count,
            bloom,
            num_commits,
            base_graph_count: base_graph_count_byte,
        })
    }

    /// Total number of commits indexed inside this commit-graph.
    pub fn num_commits(&self) -> usize {
        self.num_commits
    }

    /// Number of earlier graph files this one chains onto.
    ///
    /// A non-zero value means some parent positions index an earlier file's table rather than this
    /// one's, so a caller walking parents must consult the earlier file for those positions.
    pub fn base_graph_count(&self) -> u8 {
        self.base_graph_count
    }

    /// Trailing 20-byte SHA-1 file checksum.
    pub(crate) fn file_checksum(&self) -> Option<[u8; 20]> {
        let len = self.binary_buffer.len();
        let slice = self.binary_buffer.get(len.checked_sub(20)?..len)?;
        slice.try_into().ok()
    }

    /// Reads 20-byte predecessor graph checksums stored in the `BASE` chunk, if present.
    pub(crate) fn base_graph_hashes(&self) -> Option<Vec<[u8; 20]>> {
        let base_off = self.base_offset?;
        let mut hashes = Vec::with_capacity(self.base_chunk_count);
        for idx in 0..self.base_chunk_count {
            let off = base_off.checked_add(idx.checked_mul(20)?)?;
            let end = off.checked_add(20)?;
            let hash: [u8; 20] = self.binary_buffer.get(off..end)?.try_into().ok()?;
            hashes.push(hash);
        }
        Some(hashes)
    }

    /// Reads the commit OID stored in `OIDL` at local table `position`.
    pub(crate) fn oid_at(&self, position: usize) -> Option<Oid> {
        if position >= self.num_commits {
            return None;
        }
        let oid_off = self.oidl_offset.checked_add(position.checked_mul(20)?)?;
        let oid_end = oid_off.checked_add(20)?;
        let bytes: [u8; 20] = self.binary_buffer.get(oid_off..oid_end)?.try_into().ok()?;
        Some(Oid::from_bytes(bytes))
    }

    /// Reports whether a parent position addresses a slot in this file's own table.
    fn is_local_position(&self, position: u32) -> bool {
        position != NO_PARENT_MARKER && (position as usize) < self.num_commits
    }

    /// Reads the object id at a parent position when it is local to this file.
    fn local_parent_oid(&self, position: u32) -> Option<Oid> {
        self.is_local_position(position)
            .then(|| self.oid_at(position as usize))
            .flatten()
    }

    /// Fast O(1) + O(log N) lookup finding commit position inside the graph.
    pub fn find_position(&self, target_oid: &Oid) -> Option<usize> {
        if self.num_commits == 0 {
            return None;
        }
        let target = target_oid.as_bytes();
        let (low, high) = fanout_range(&self.binary_buffer, self.oidf_offset, target[0]);
        binary_search_oid_table(
            &self.binary_buffer,
            self.oidl_offset,
            OID_LEN,
            low,
            high,
            target,
        )
    }

    /// Reads the raw 36-byte `CDAT` record slice for `position`, preserving checked bounds.
    pub(crate) fn cdat_record_at(&self, position: usize) -> Option<&[u8]> {
        self.cdat_record(position)
    }

    fn cdat_record(&self, position: usize) -> Option<&[u8]> {
        if position >= self.num_commits {
            return None;
        }
        let cdat_off = self.cdat_offset.checked_add(position.checked_mul(36)?)?;
        let cdat_end = cdat_off.checked_add(36)?;
        self.binary_buffer.get(cdat_off..cdat_end)
    }

    /// Reads a 4-byte entry from the `EDGE` chunk at `edge_index`.
    fn read_edge_word(&self, edge_offset: usize, edge_index: usize) -> Option<u32> {
        if edge_index >= self.edge_count {
            return None;
        }
        let word_offset = edge_offset.checked_add(edge_index.checked_mul(4)?)?;
        let word_end = word_offset.checked_add(4)?;
        let bytes: [u8; 4] = self
            .binary_buffer
            .get(word_offset..word_end)?
            .try_into()
            .ok()?;
        Some(u32::from_be_bytes(bytes))
    }

    /// Extracts parent OIDs from a `CDAT` record (and `EDGE` for 3+ parents) using `resolve_parent`.
    pub(crate) fn extract_parents_with<F>(
        &self,
        cdat_record: &[u8],
        mut resolve_parent: F,
    ) -> Option<SmallParentList>
    where
        F: FnMut(u32) -> Option<Oid>,
    {
        let parent_1_bytes: [u8; 4] = cdat_record.get(20..24)?.try_into().ok()?;
        let parent_1_pos = u32::from_be_bytes(parent_1_bytes);

        let parent_2_bytes: [u8; 4] = cdat_record.get(24..28)?.try_into().ok()?;
        let parent_2_pos = u32::from_be_bytes(parent_2_bytes);

        let mut parents = SmallParentList::new();
        if parent_1_pos != NO_PARENT_MARKER {
            if let Some(parent_oid) = resolve_parent(parent_1_pos) {
                parents.push(parent_oid);
            }
        }

        if (parent_2_pos & OCTOPUS_EDGE_BIT) != 0 {
            let edge_offset = self.edge_offset?;
            let mut edge_index = (parent_2_pos & !OCTOPUS_EDGE_BIT) as usize;
            if edge_index >= self.edge_count {
                return None;
            }
            while edge_index < self.edge_count {
                let raw = self.read_edge_word(edge_offset, edge_index)?;
                let raw_pos = raw & !OCTOPUS_EDGE_BIT;
                if raw_pos != NO_PARENT_MARKER {
                    if let Some(parent_oid) = resolve_parent(raw_pos) {
                        parents.push(parent_oid);
                    }
                }
                if (raw & OCTOPUS_EDGE_BIT) != 0 {
                    return Some(parents);
                }
                edge_index += 1;
            }
            return None;
        }

        if parent_2_pos != NO_PARENT_MARKER {
            if let Some(parent_oid) = resolve_parent(parent_2_pos) {
                parents.push(parent_oid);
            }
        }
        Some(parents)
    }

    fn extract_parents(&self, cdat_record: &[u8]) -> Option<SmallParentList> {
        self.extract_parents_with(cdat_record, |pos| self.local_parent_oid(pos))
    }

    /// Returns the parents of the commit at `position` without allocating on the heap for <= 2 parents.
    pub fn get_parents(&self, position: usize) -> Option<SmallParentList> {
        let cdat_record = self.cdat_record(position)?;
        self.extract_parents(cdat_record)
    }

    /// Returns `(generation, parents)` for the commit at `position` without allocating on the heap
    /// for standard 0..=2 parent commits.
    pub fn get_generation_and_parents(&self, position: usize) -> Option<(u32, SmallParentList)> {
        let cdat_record = self.cdat_record(position)?;
        let (generation, _timestamp_sec) = decode_cdat_gen_and_timestamp(cdat_record)?;
        let parents = self.extract_parents(cdat_record)?;
        Some((generation, parents))
    }

    /// Returns compact metadata (`tree_oid`, `parents`, `generation`, `timestamp_sec`) for `position`
    /// without allocating `Vec<Oid>` for standard 0..=2 parent commits.
    pub fn get_meta(&self, position: usize) -> Option<CommitGraphMeta> {
        let cdat_record = self.cdat_record(position)?;
        let parents = self.extract_parents(cdat_record)?;
        Self::meta_from_cdat(cdat_record, parents)
    }

    /// Returns a zero-copy changed-path Bloom filter view for the commit at `position`, if `BIDX`/`BDAT` exist.
    pub fn changed_paths_bloom(&self, position: usize) -> Option<ChangedPathBloomRef<'_>> {
        let meta = self.bloom?;
        if position >= self.num_commits {
            return None;
        }
        let start = if position == 0 {
            0usize
        } else {
            self.read_bidx_end(meta.bidx_offset, position - 1)?
        };
        let end = self.read_bidx_end(meta.bidx_offset, position)?;
        if start > end || end > meta.bdat_data_len {
            return None;
        }
        let abs_start = meta.bdat_data_offset.checked_add(start)?;
        let abs_end = meta.bdat_data_offset.checked_add(end)?;
        let slice = self.binary_buffer.get(abs_start..abs_end)?;
        Some(ChangedPathBloomRef::new(slice, meta.settings))
    }

    fn read_bidx_end(&self, bidx_offset: usize, index: usize) -> Option<usize> {
        let off = bidx_offset.checked_add(index.checked_mul(4)?)?;
        let bytes: [u8; 4] = self.binary_buffer.get(off..off + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes) as usize)
    }

    pub(crate) fn meta_from_cdat(
        cdat_record: &[u8],
        parents: SmallParentList,
    ) -> Option<CommitGraphMeta> {
        let tree_bytes: [u8; 20] = cdat_record.get(0..20)?.try_into().ok()?;
        let tree_oid = Oid::from_bytes(tree_bytes);
        let (generation, timestamp_sec) = decode_cdat_gen_and_timestamp(cdat_record)?;
        Some(CommitGraphMeta {
            tree_oid,
            parents,
            generation,
            timestamp_sec,
        })
    }

    pub(crate) fn decode_cdat_gen_ts(cdat_record: &[u8]) -> Option<(u32, u64)> {
        decode_cdat_gen_and_timestamp(cdat_record)
    }

    /// Extracts complete commit entry at zero-based commit index position.
    pub fn get_entry(&self, position: usize) -> Option<CommitGraphEntry> {
        if position >= self.num_commits {
            return None;
        }

        // 1. Commit OID from OIDL
        let oidl_off = self.oidl_offset.checked_add(position.checked_mul(20)?)?;
        let oidl_end = oidl_off.checked_add(20)?;
        let commit_bytes: [u8; 20] = self
            .binary_buffer
            .get(oidl_off..oidl_end)?
            .try_into()
            .ok()?;
        let commit_oid = Oid::from_bytes(commit_bytes);

        // 2. CDAT Record (36 bytes)
        let cdat_record = self.cdat_record(position)?;
        let tree_bytes: [u8; 20] = cdat_record[0..20].try_into().ok()?;
        let tree_oid = Oid::from_bytes(tree_bytes);

        let (generation, timestamp_sec) = decode_cdat_gen_and_timestamp(cdat_record)?;
        let parents = self.extract_parents(cdat_record)?;

        Some(CommitGraphEntry {
            commit_oid,
            tree_oid,
            parent_oids: parents.as_slice().to_vec(),
            generation,
            timestamp_sec,
        })
    }

    /// Compiles all commit timestamps into an Elias-Fano quasi-succinct compressed structure.
    ///
    /// Timestamps are extracted, sorted chronologically, and compressed to ~3.0 bits/timestamp,
    /// enabling O(1) random access and O(log N) range queries for rev-list and history bounding.
    pub fn build_compressed_timestamps(&self) -> FractalResult<fg_algorithms::EliasFano> {
        let count = self.num_commits;
        if count == 0 {
            return fg_algorithms::EliasFano::from_slice(&[]);
        }
        let mut timestamps = Vec::with_capacity(count);
        for position in 0..count {
            if let Some((_, ts)) = self
                .cdat_record(position)
                .and_then(decode_cdat_gen_and_timestamp)
            {
                timestamps.push(ts);
            }
        }
        timestamps.sort_unstable();
        fg_algorithms::EliasFano::from_slice(&timestamps)
    }

    /// Compiles all commit generation numbers into an Elias-Fano quasi-succinct compressed structure.
    pub fn build_compressed_generations(&self) -> FractalResult<fg_algorithms::EliasFano> {
        let count = self.num_commits;
        if count == 0 {
            return fg_algorithms::EliasFano::from_slice(&[]);
        }
        let mut generations = Vec::with_capacity(count);
        for position in 0..count {
            if let Some((gen_val, _)) = self
                .cdat_record(position)
                .and_then(decode_cdat_gen_and_timestamp)
            {
                generations.push(u64::from(gen_val));
            }
        }
        generations.sort_unstable();
        fg_algorithms::EliasFano::from_slice(&generations)
    }
}

/// Decodes Git's packed 30-bit generation + 34-bit timestamp from `CDAT` bytes `28..36`.
fn decode_cdat_gen_and_timestamp(cdat_record: &[u8]) -> Option<(u32, u64)> {
    let word = u32::from_be_bytes(cdat_record.get(28..32)?.try_into().ok()?);
    let low32 = u32::from_be_bytes(cdat_record.get(32..36)?.try_into().ok()?);
    let generation = word >> 2;
    let timestamp = (((word & 0x3) as i64) << 32) | (low32 as i64);
    Some((generation, timestamp as u64))
}

#[cfg(test)]
#[path = "commit_graph_tests.rs"]
mod tests;

fn resolve_aligned_chunk_span(
    entry: Option<(usize, usize)>,
    chunk_offsets: &[usize],
    payload_len: usize,
    align: usize,
    err_msg: &'static str,
) -> FractalResult<(Option<usize>, usize)> {
    let Some((chunk_idx, chunk_off)) = entry else {
        return Ok((None, 0));
    };
    let chunk_end = chunk_offsets
        .iter()
        .enumerate()
        .filter(|&(idx, &off)| idx != chunk_idx && off >= chunk_off)
        .map(|(_, &off)| off)
        .min()
        .unwrap_or(payload_len);
    let span = chunk_end.saturating_sub(chunk_off);
    if span % align != 0 {
        return Err(FractalError::ObjectCodec(err_msg.to_string()));
    }
    Ok((Some(chunk_off), span / align))
}

type ChunkEntryPair = (Option<(usize, usize)>, Option<(usize, usize)>);

fn resolve_bloom_index_meta(
    raw_bytes: &[u8],
    entries: ChunkEntryPair,
    chunk_offsets: &[usize],
    payload_len: usize,
    num_commits: usize,
) -> FractalResult<Option<BloomIndexMeta>> {
    let (bidx_opt, bdat_opt) = entries;
    let (Some(bidx_entry), Some(bdat_entry)) = (bidx_opt, bdat_opt) else {
        return Ok(None);
    };
    let (Some(bidx_offset), bidx_words) = resolve_aligned_chunk_span(
        Some(bidx_entry),
        chunk_offsets,
        payload_len,
        4,
        "Commit-graph BIDX chunk length is not 4-byte aligned",
    )?
    else {
        return Ok(None);
    };
    if bidx_words != num_commits {
        return Err(codec_err(
            "Commit-graph BIDX entry count disagrees with commit count",
        ));
    }
    let (Some(bdat_offset), bdat_span) = resolve_aligned_chunk_span(
        Some(bdat_entry),
        chunk_offsets,
        payload_len,
        1,
        "Commit-graph BDAT chunk length invalid",
    )?
    else {
        return Ok(None);
    };
    if bdat_span < BDAT_HEADER_LEN {
        return Err(codec_err("Commit-graph BDAT chunk truncated before header"));
    }
    let header_slice = raw_bytes
        .get(bdat_offset..bdat_offset + BDAT_HEADER_LEN)
        .ok_or_else(|| codec_err("Commit-graph BDAT header out of bounds"))?;
    let hash_version = u32::from_be_bytes(
        header_slice[0..4]
            .try_into()
            .map_err(|_| codec_err("BDAT hash_version slice"))?,
    );
    let num_hashes = u32::from_be_bytes(
        header_slice[4..8]
            .try_into()
            .map_err(|_| codec_err("BDAT num_hashes slice"))?,
    );
    let bits_per_entry = u32::from_be_bytes(
        header_slice[8..12]
            .try_into()
            .map_err(|_| codec_err("BDAT bits_per_entry slice"))?,
    );
    if !(1..=2).contains(&hash_version) || !(1..=32).contains(&num_hashes) {
        return Ok(None);
    }
    let bdat_data_len = bdat_span - BDAT_HEADER_LEN;
    if num_commits > 0 {
        let last_off = bidx_offset + (num_commits - 1) * 4;
        let last_end_bytes: [u8; 4] = raw_bytes
            .get(last_off..last_off + 4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| codec_err("Commit-graph BIDX tail out of bounds"))?;
        let last_end = u32::from_be_bytes(last_end_bytes) as usize;
        if last_end > bdat_data_len {
            return Err(codec_err(
                "Commit-graph BIDX final offset exceeds BDAT payload",
            ));
        }
    }
    Ok(Some(BloomIndexMeta {
        bidx_offset,
        bdat_data_offset: bdat_offset + BDAT_HEADER_LEN,
        bdat_data_len,
        settings: ChangedPathBloomSettings {
            hash_version,
            num_hashes,
            bits_per_entry,
        },
    }))
}

#[cold]
fn codec_err(msg: &'static str) -> FractalError {
    FractalError::ObjectCodec(msg.into())
}
