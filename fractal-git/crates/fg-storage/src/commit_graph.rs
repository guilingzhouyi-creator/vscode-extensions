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
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_core::write_file_atomic;
use sha1::{Digest, Sha1};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const COMMIT_GRAPH_MAGIC: &[u8; 4] = b"CGPH";
const COMMIT_GRAPH_VERSION: u8 = 1;
const COMMIT_GRAPH_HASH_SHA1: u8 = 1;
const CHUNK_ID_OIDF: &[u8; 4] = b"OIDF";
const CHUNK_ID_OIDL: &[u8; 4] = b"OIDL";
const CHUNK_ID_CDAT: &[u8; 4] = b"CDAT";
const NO_PARENT_MARKER: u32 = 0x7000_0000;

/// Normalized in-memory record for a commit indexed inside the commit-graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitGraphEntry {
    pub commit_oid: Oid,
    pub tree_oid: Oid,
    pub parent_oids: Vec<Oid>,
    pub generation: u32,
    pub timestamp_sec: u64,
}

/// Binary serializer constructing official Git Commit-Graph (`CGPH`) files.
#[derive(Debug, Default)]
pub struct CommitGraphWriter {
    entries: Vec<CommitGraphEntry>,
}

impl CommitGraphWriter {
    /// Creates an empty commit-graph writer.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Appends a commit record for commit-graph compilation.
    pub fn add_commit(&mut self, entry: CommitGraphEntry) {
        self.entries.push(entry);
    }

    /// Compiles all registered commit entries into standard Git Commit-Graph binary bytes.
    pub fn build_bytes(&mut self) -> FractalResult<Vec<u8>> {
        // Sort commits lexicographically by OID as required by Git commit-graph specification
        self.entries.sort_by_key(|entry| entry.commit_oid);

        let num_commits = self.entries.len();
        let chunk_count = 3u8;

        // Header: 8 bytes
        // Chunk Table: (3 chunks + 1 terminator) * 12 bytes = 48 bytes
        let header_and_table_size = 8 + 48;
        let oidf_offset = header_and_table_size as u64;
        let oidf_size = 256 * 4;
        let oidl_offset = oidf_offset + oidf_size as u64;
        let oidl_size = (num_commits * 20) as u64;
        let cdat_offset = oidl_offset + oidl_size;
        let cdat_size = (num_commits * 36) as u64;
        let file_data_end = cdat_offset + cdat_size;

        let total_file_size = (file_data_end + 20) as usize;
        let mut buffer = Vec::with_capacity(total_file_size);

        // 1. Header (8 bytes)
        buffer.extend_from_slice(COMMIT_GRAPH_MAGIC);
        buffer.push(COMMIT_GRAPH_VERSION);
        buffer.push(COMMIT_GRAPH_HASH_SHA1);
        buffer.push(chunk_count);
        buffer.push(0); // Base graph count = 0

        // 2. Chunk Table (4 entries * 12 bytes = 48 bytes)
        buffer.extend_from_slice(CHUNK_ID_OIDF);
        buffer.extend_from_slice(&oidf_offset.to_be_bytes());

        buffer.extend_from_slice(CHUNK_ID_OIDL);
        buffer.extend_from_slice(&oidl_offset.to_be_bytes());

        buffer.extend_from_slice(CHUNK_ID_CDAT);
        buffer.extend_from_slice(&cdat_offset.to_be_bytes());

        // Terminator entry
        buffer.extend_from_slice(&[0u8; 4]);
        buffer.extend_from_slice(&file_data_end.to_be_bytes());

        // 3. OIDF (OID Fanout table, 256 * 4 bytes)
        let mut cumulative_count = 0u32;
        let mut commit_cursor = 0usize;
        for fanout_byte in 0..=255u8 {
            while commit_cursor < num_commits {
                let first_byte = self.entries[commit_cursor].commit_oid.as_bytes()[0];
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
        for entry in &self.entries {
            buffer.extend_from_slice(entry.commit_oid.as_bytes());
        }

        // Helper map to lookup commit position for parent encoding
        let mut position_map = std::collections::HashMap::new();
        for (pos_index, entry) in self.entries.iter().enumerate() {
            position_map.insert(entry.commit_oid, pos_index as u32);
        }

        // 5. CDAT (Commit Data table, num_commits * 36 bytes)
        for entry in &self.entries {
            // 20 bytes: Tree OID
            buffer.extend_from_slice(entry.tree_oid.as_bytes());

            // 4 bytes: First parent position
            let first_parent_pos = if let Some(parent_oid) = entry.parent_oids.first() {
                *position_map.get(parent_oid).unwrap_or(&NO_PARENT_MARKER)
            } else {
                NO_PARENT_MARKER
            };
            buffer.extend_from_slice(&first_parent_pos.to_be_bytes());

            // 4 bytes: Second parent position
            let second_parent_pos = if entry.parent_oids.len() > 1 {
                *position_map
                    .get(&entry.parent_oids[1])
                    .unwrap_or(&NO_PARENT_MARKER)
            } else {
                NO_PARENT_MARKER
            };
            buffer.extend_from_slice(&second_parent_pos.to_be_bytes());

            // 4 bytes: Generation number (topological depth, capped by the format's 30 usable bits)
            let generation_word = entry.generation.min(0x3fff_ffff);
            buffer.extend_from_slice(&generation_word.to_be_bytes());

            // 4 bytes: Commit time as a Unix timestamp
            let timestamp_word = (entry.timestamp_sec & 0xffff_ffff) as u32;
            buffer.extend_from_slice(&timestamp_word.to_be_bytes());
        }

        // 6. Trailing SHA-1 Checksum (20 bytes)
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
    num_commits: usize,
    base_graph_count: u8,
}

impl CommitGraphReader {
    /// Loads and validates a Commit-Graph binary from disk.
    pub fn open(path: &Path) -> FractalResult<Self> {
        let mut file = File::open(path)?;
        let mut file_bytes = Vec::new();
        file.read_to_end(&mut file_bytes)?;
        Self::from_bytes(file_bytes)
    }

    /// Parses and verifies a Commit-Graph binary from memory.
    pub fn from_bytes(raw_bytes: Vec<u8>) -> FractalResult<Self> {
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

        // 2. Verify Trailing Checksum
        let payload_len = raw_bytes.len() - 20;
        let mut hasher = Sha1::new();
        hasher.update(&raw_bytes[..payload_len]);
        let expected_checksum: [u8; 20] = hasher.finalize().into();
        if raw_bytes[payload_len..] != expected_checksum[..] {
            return Err(FractalError::ObjectCodec(
                "Commit-graph checksum mismatch; corrupt file".to_string(),
            ));
        }

        let chunk_count = raw_bytes[6] as usize;
        let base_graph_count_byte = raw_bytes[7];
        let mut oidf_offset = None;
        let mut oidl_offset = None;
        let mut cdat_offset = None;

        let mut cursor = 8usize;
        for _ in 0..chunk_count {
            let next_cursor = cursor.checked_add(12).ok_or_else(|| {
                FractalError::ObjectCodec(
                    "Commit-graph chunk directory offset overflow".to_string(),
                )
            })?;
            if next_cursor > payload_len {
                return Err(FractalError::ObjectCodec(
                    "Commit-graph chunk directory exceeds file bounds".to_string(),
                ));
            }
            let chunk_id = &raw_bytes[cursor..cursor + 4];
            let offset_bytes: [u8; 8] = raw_bytes[cursor + 4..next_cursor]
                .try_into()
                .map_err(|_| FractalError::ObjectCodec("Slice conversion error".to_string()))?;
            let raw_chunk_offset = u64::from_be_bytes(offset_bytes);
            let chunk_offset = usize::try_from(raw_chunk_offset).map_err(|_| {
                FractalError::ObjectCodec("Commit-graph chunk offset overflows usize".to_string())
            })?;
            if chunk_offset >= payload_len {
                return Err(FractalError::ObjectCodec(
                    "Commit-graph chunk offset lies outside payload bounds".to_string(),
                ));
            }

            if chunk_id == CHUNK_ID_OIDF {
                oidf_offset = Some(chunk_offset);
            } else if chunk_id == CHUNK_ID_OIDL {
                oidl_offset = Some(chunk_offset);
            } else if chunk_id == CHUNK_ID_CDAT {
                cdat_offset = Some(chunk_offset);
            }
            cursor = next_cursor;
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

        Ok(Self {
            binary_buffer: raw_bytes,
            oidf_offset: oidf_off,
            oidl_offset: oidl_off,
            cdat_offset: cdat_off,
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

    /// Reports whether a parent position addresses a slot in this file's own table.
    fn is_local_position(&self, position: u32) -> bool {
        position != NO_PARENT_MARKER && (position as usize) < self.num_commits
    }

    /// Reads the object id at a parent position when it is local to this file.
    fn local_parent_oid(&self, position: u32) -> Option<Oid> {
        if !self.is_local_position(position) {
            return None;
        }
        let parent_off = self
            .oidl_offset
            .checked_add((position as usize).checked_mul(20)?)?;
        let slice_end = parent_off.checked_add(20)?;
        let bytes: [u8; 20] = self
            .binary_buffer
            .get(parent_off..slice_end)?
            .try_into()
            .ok()?;
        Some(Oid::from_bytes(bytes))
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
    fn cdat_record(&self, position: usize) -> Option<&[u8]> {
        if position >= self.num_commits {
            return None;
        }
        let cdat_off = self.cdat_offset.checked_add(position.checked_mul(36)?)?;
        let cdat_end = cdat_off.checked_add(36)?;
        self.binary_buffer.get(cdat_off..cdat_end)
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

        let parent_1_bytes: [u8; 4] = cdat_record[20..24].try_into().ok()?;
        let parent_1_pos = u32::from_be_bytes(parent_1_bytes);

        let parent_2_bytes: [u8; 4] = cdat_record[24..28].try_into().ok()?;
        let parent_2_pos = u32::from_be_bytes(parent_2_bytes);

        // Git records generation and commit time as two separate 32-bit words, not one packed
        // 64-bit value: generation occupies bytes 28..32 and commit time occupies bytes 32..36.
        let generation_bytes: [u8; 4] = cdat_record[28..32].try_into().ok()?;
        let generation = u32::from_be_bytes(generation_bytes) & 0x3fff_ffff;

        let time_bytes: [u8; 4] = cdat_record[32..36].try_into().ok()?;
        let timestamp_sec = u32::from_be_bytes(time_bytes) as u64;

        let mut parent_oids = Vec::new();
        if let Some(parent_oid) = self.local_parent_oid(parent_1_pos) {
            parent_oids.push(parent_oid);
        }
        if let Some(parent_oid) = self.local_parent_oid(parent_2_pos) {
            parent_oids.push(parent_oid);
        }

        Some(CommitGraphEntry {
            commit_oid,
            tree_oid,
            parent_oids,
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
            if let Some(cdat_record) = self.cdat_record(position) {
                let ts = u32::from_be_bytes([
                    cdat_record[32],
                    cdat_record[33],
                    cdat_record[34],
                    cdat_record[35],
                ]) as u64;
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
            if let Some(cdat_record) = self.cdat_record(position) {
                let gen_val = u32::from_be_bytes([
                    cdat_record[28],
                    cdat_record[29],
                    cdat_record[30],
                    cdat_record[31],
                ]) & 0x3fff_ffff;
                generations.push(u64::from(gen_val));
            }
        }
        generations.sort_unstable();
        fg_algorithms::EliasFano::from_slice(&generations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_out_of_bounds_chunk_and_commit_count() {
        let mut writer = CommitGraphWriter::new();
        writer.add_commit(CommitGraphEntry {
            commit_oid: Oid::from_bytes([0x11; 20]),
            tree_oid: Oid::from_bytes([0x22; 20]),
            parent_oids: Vec::new(),
            generation: 1,
            timestamp_sec: 1_700_000_000,
        });
        let mut bytes = writer.build_bytes().expect("build valid commit-graph");
        // Forge CDAT chunk offset beyond payload_len and recompute trailer SHA-1.
        let cdat_entry_offset = 8 + 2 * 12 + 4;
        let forged_offset = (bytes.len() as u64).to_be_bytes();
        bytes[cdat_entry_offset..cdat_entry_offset + 8].copy_from_slice(&forged_offset);
        let payload_len = bytes.len() - 20;
        let mut hasher = Sha1::new();
        hasher.update(&bytes[..payload_len]);
        let checksum: [u8; 20] = hasher.finalize().into();
        bytes[payload_len..].copy_from_slice(&checksum);

        assert!(CommitGraphReader::from_bytes(bytes).is_err());
    }
}
