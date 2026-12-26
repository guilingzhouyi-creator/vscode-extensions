//! Module: fg-storage — Split Commit-Graph Chain & Unified Index Reader
//! File Path: crates/fg-storage/src/commit_graph_chain.rs
//! Architecture Role: Validates and serves external Git split commit-graph chains
//!   (`objects/info/commit-graphs/commit-graph-chain` + `graph-<hash>.graph` layers),
//!   exposing a unified `CommitGraphIndex` over monolithic and split commit-graphs.
//! Dependencies & Triggers: Builds on `CommitGraphReader`; consumed by `taxis_cmd` ancestry
//!   and revset graph walkers when reading external `.git` repositories.
//! Responsibilities: Bounded chain parsing, SHA-1 layer checksum & `BASE` validation, checked
//!   global position arithmetic, and cross-layer parent / octopus `EDGE` resolution.
//! Exit Semantics & Design Rationale: Rejects invalid, truncated, mismatched, or cyclic
//!   snapshots cleanly so callers fall back to authoritative ODB traversal.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;

use crate::commit_graph::{CommitGraphEntry, CommitGraphMeta, CommitGraphReader, SmallParentList};
use crate::commit_graph_bloom::ChangedPathBloomRef;

/// Upper bound on split commit-graph chain layers accepted from untrusted stores.
pub const MAX_CHAIN_LAYERS: usize = 64;

/// Upper bound on cumulative byte size across all layers of one split commit-graph chain.
pub const MAX_CHAIN_TOTAL_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
struct ChainLayer {
    reader: CommitGraphReader,
    start_pos: usize,
    end_pos: usize,
}

/// Validated stack of external Git split commit-graph layers (`base -> tip`).
#[derive(Debug, Clone)]
pub struct CommitGraphChain {
    layers: Vec<ChainLayer>,
    total_commits: usize,
}

impl CommitGraphChain {
    /// Opens and validates a split commit-graph chain from `<objects>/info`.
    pub fn open(info_dir: &Path, verify_checksums: bool) -> FractalResult<Self> {
        let graphs_dir = info_dir.join("commit-graphs");
        let chain_path = graphs_dir.join("commit-graph-chain");
        let chain_text = fs::read_to_string(&chain_path)?;
        let parsed_layers = parse_chain_hashes(&chain_text)?;

        let mut layers = Vec::with_capacity(parsed_layers.len());
        let mut prior_hashes: Vec<[u8; 20]> = Vec::with_capacity(parsed_layers.len());
        let mut total_bytes = 0usize;
        let mut total_commits = 0usize;
        let mut filename_scratch = String::with_capacity(52);

        for (layer_idx, (hex_lower, expected_hash)) in parsed_layers.into_iter().enumerate() {
            filename_scratch.clear();
            filename_scratch.push_str("graph-");
            filename_scratch.push_str(&hex_lower);
            filename_scratch.push_str(".graph");
            let layer_path = graphs_dir.join(&filename_scratch);
            let meta = fs::metadata(&layer_path)?;
            let file_len = usize::try_from(meta.len()).map_err(|_| {
                FractalError::ObjectCodec("Split commit-graph layer size overflows usize".into())
            })?;
            total_bytes = total_bytes
                .checked_add(file_len)
                .filter(|&sum| sum <= MAX_CHAIN_TOTAL_BYTES)
                .ok_or_else(|| {
                    FractalError::ObjectCodec(
                        "Split commit-graph chain exceeds MAX_CHAIN_TOTAL_BYTES".into(),
                    )
                })?;

            let raw_bytes = fs::read(&layer_path)?;
            let reader = CommitGraphReader::from_bytes_with_verify(raw_bytes, verify_checksums)?;
            validate_chain_layer(&reader, layer_idx, expected_hash, &prior_hashes)?;

            let start_pos = total_commits;
            let end_pos = start_pos
                .checked_add(reader.num_commits())
                .filter(|&end| end <= CommitGraphReader::PARENT_ABSENT_MARKER as usize)
                .ok_or_else(|| {
                    FractalError::ObjectCodec(
                        "Split commit-graph cumulative position exceeds range".into(),
                    )
                })?;

            total_commits = end_pos;
            prior_hashes.push(expected_hash);
            layers.push(ChainLayer {
                reader,
                start_pos,
                end_pos,
            });
        }

        Ok(Self {
            layers,
            total_commits,
        })
    }

    /// Total number of commits indexed across all layers in the chain.
    pub fn num_commits(&self) -> usize {
        self.total_commits
    }

    /// Number of base layers preceding the top layer (0 when chain length is 1).
    pub fn base_graph_count(&self) -> usize {
        self.layers.len().saturating_sub(1)
    }

    /// Locates the global position of `target_oid` across chain layers (`tip -> base`).
    pub fn find_position(&self, target_oid: &Oid) -> Option<usize> {
        for layer in self.layers.iter().rev() {
            if let Some(local_pos) = layer.reader.find_position(target_oid) {
                return layer.start_pos.checked_add(local_pos);
            }
        }
        None
    }

    /// Returns parent OIDs for global `position`, resolving across earlier layers as needed.
    pub fn get_parents(&self, position: usize) -> Option<SmallParentList> {
        let (layer, local_pos) = self.layer_and_local(position)?;
        let cdat = layer.reader.cdat_record_at(local_pos)?;
        layer
            .reader
            .extract_parents_with(cdat, |raw| self.oid_for_raw_parent(layer.end_pos, raw))
    }

    /// Returns `(generation, parents)` for global `position`.
    pub fn get_generation_and_parents(&self, position: usize) -> Option<(u32, SmallParentList)> {
        let (layer, local_pos) = self.layer_and_local(position)?;
        let cdat = layer.reader.cdat_record_at(local_pos)?;
        let (generation, _) = CommitGraphReader::decode_cdat_gen_ts(cdat)?;
        let parents = layer
            .reader
            .extract_parents_with(cdat, |raw| self.oid_for_raw_parent(layer.end_pos, raw))?;
        Some((generation, parents))
    }

    /// Returns compact metadata for global `position` without allocating `Vec<Oid>` for <=2 parents.
    pub fn get_meta(&self, position: usize) -> Option<CommitGraphMeta> {
        let (layer, local_pos) = self.layer_and_local(position)?;
        let cdat = layer.reader.cdat_record_at(local_pos)?;
        let parents = layer
            .reader
            .extract_parents_with(cdat, |raw| self.oid_for_raw_parent(layer.end_pos, raw))?;
        CommitGraphReader::meta_from_cdat(cdat, parents)
    }

    /// Returns a zero-copy changed-path Bloom filter view for global `position`, if `BIDX`/`BDAT` exist.
    pub fn changed_paths_bloom(&self, position: usize) -> Option<ChangedPathBloomRef<'_>> {
        let (layer, local_pos) = self.layer_and_local(position)?;
        layer.reader.changed_paths_bloom(local_pos)
    }

    /// Extracts complete commit record at global `position`.
    pub fn get_entry(&self, position: usize) -> Option<CommitGraphEntry> {
        let (layer, local_pos) = self.layer_and_local(position)?;
        let commit_oid = layer.reader.oid_at(local_pos)?;
        let meta = self.get_meta(position)?;
        Some(CommitGraphEntry {
            commit_oid,
            tree_oid: meta.tree_oid,
            parent_oids: meta.parents.as_slice().to_vec(),
            generation: meta.generation,
            timestamp_sec: meta.timestamp_sec,
        })
    }

    fn layer_and_local(&self, position: usize) -> Option<(&ChainLayer, usize)> {
        if position >= self.total_commits {
            return None;
        }
        let idx = self
            .layers
            .partition_point(|layer| layer.end_pos <= position);
        let layer = self.layers.get(idx)?;
        if position < layer.start_pos || position >= layer.end_pos {
            return None;
        }
        Some((layer, position - layer.start_pos))
    }

    fn oid_for_raw_parent(&self, max_allowed_end: usize, raw_pos: u32) -> Option<Oid> {
        let pos = usize::try_from(raw_pos).ok()?;
        if pos >= max_allowed_end {
            return None;
        }
        let (layer, local_pos) = self.layer_and_local(pos)?;
        layer.reader.oid_at(local_pos)
    }
}

/// Unified read facade over either a monolithic `CommitGraphReader` or a `CommitGraphChain`.
#[derive(Debug, Clone)]
pub enum CommitGraphIndex {
    Single(CommitGraphReader),
    Chain(CommitGraphChain),
}

impl CommitGraphIndex {
    /// Total commits indexed.
    pub fn num_commits(&self) -> usize {
        match self {
            Self::Single(reader) => reader.num_commits(),
            Self::Chain(chain) => chain.num_commits(),
        }
    }

    /// Finds the index position of `target_oid`.
    pub fn find_position(&self, target_oid: &Oid) -> Option<usize> {
        match self {
            Self::Single(reader) => reader.find_position(target_oid),
            Self::Chain(chain) => chain.find_position(target_oid),
        }
    }

    /// Extracts parent OIDs at `position` with stack-inline storage up to 2 parents.
    pub fn get_parents(&self, position: usize) -> Option<SmallParentList> {
        match self {
            Self::Single(reader) => reader.get_parents(position),
            Self::Chain(chain) => chain.get_parents(position),
        }
    }

    /// Extracts `(generation, parents)` at `position`.
    pub fn get_generation_and_parents(&self, position: usize) -> Option<(u32, SmallParentList)> {
        match self {
            Self::Single(reader) => reader.get_generation_and_parents(position),
            Self::Chain(chain) => chain.get_generation_and_parents(position),
        }
    }

    /// Extracts compact metadata at `position`.
    pub fn get_meta(&self, position: usize) -> Option<CommitGraphMeta> {
        match self {
            Self::Single(reader) => reader.get_meta(position),
            Self::Chain(chain) => chain.get_meta(position),
        }
    }

    /// Returns a zero-copy changed-path Bloom filter view at `position`, if present.
    pub fn changed_paths_bloom(&self, position: usize) -> Option<ChangedPathBloomRef<'_>> {
        match self {
            Self::Single(reader) => reader.changed_paths_bloom(position),
            Self::Chain(chain) => chain.changed_paths_bloom(position),
        }
    }

    /// Extracts full commit entry at `position`.
    pub fn get_entry(&self, position: usize) -> Option<CommitGraphEntry> {
        match self {
            Self::Single(reader) => reader.get_entry(position),
            Self::Chain(chain) => chain.get_entry(position),
        }
    }
}

fn parse_chain_hashes(chain_text: &str) -> FractalResult<Vec<(String, [u8; 20])>> {
    let mut parsed = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in chain_text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if parsed.len() >= MAX_CHAIN_LAYERS {
            return Err(FractalError::ObjectCodec(
                "Split commit-graph chain exceeds MAX_CHAIN_LAYERS".into(),
            ));
        }
        let hex_lower = validate_strict_sha1_hex(trimmed)?;
        let oid = Oid::from_hex(&hex_lower)?;
        let mut bytes = [0u8; 20];
        bytes.copy_from_slice(oid.as_bytes());
        if !seen.insert(bytes) {
            return Err(FractalError::ObjectCodec(
                "Duplicate layer hash in commit-graph-chain".into(),
            ));
        }
        parsed.push((hex_lower, bytes));
    }
    if parsed.is_empty() {
        return Err(FractalError::ObjectCodec(
            "Empty commit-graph-chain manifest".into(),
        ));
    }
    Ok(parsed)
}

fn validate_strict_sha1_hex(raw: &str) -> FractalResult<String> {
    if raw.len() != 40 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(FractalError::ObjectCodec(
            "Invalid commit-graph-chain layer hash line".into(),
        ));
    }
    Ok(raw.to_ascii_lowercase())
}

fn validate_chain_layer(
    reader: &CommitGraphReader,
    layer_idx: usize,
    expected_hash: [u8; 20],
    prior_hashes: &[[u8; 20]],
) -> FractalResult<()> {
    if reader.file_checksum() != Some(expected_hash) {
        return Err(FractalError::ObjectCodec(
            "Split commit-graph layer trailer checksum mismatches chain manifest".into(),
        ));
    }
    if usize::from(reader.base_graph_count()) != layer_idx {
        return Err(FractalError::ObjectCodec(
            "Split commit-graph layer base_graph_count mismatches position in chain".into(),
        ));
    }
    if layer_idx == 0 {
        return Ok(());
    }
    let Some(base_hashes) = reader.base_graph_hashes() else {
        return Err(FractalError::ObjectCodec(
            "Split commit-graph non-base layer missing BASE chunk".into(),
        ));
    };
    if base_hashes.len() != layer_idx || base_hashes.as_slice() != prior_hashes {
        return Err(FractalError::ObjectCodec(
            "Split commit-graph BASE chunk hashes mismatch predecessor chain".into(),
        ));
    }
    Ok(())
}
