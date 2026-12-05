//! Module: fg-algorithms::query::id_dag_codec — Persistent TXDG Serialization & Decoding
//! File Path: crates/fg-algorithms/src/query/id_dag_codec.rs
//! Architecture Role: BP128 + CRC32C binary encoding and fail-closed decoding for [`IdDag`].
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

use fg_core::crc32c;
use fg_core::models::{FastOidMap, HashAlgorithm, Oid};

use super::{IdDag, IdSegment, ID_DAG_MAGIC, ID_DAG_VERSION};
use crate::bp128::{
    pack_monotonic_u32_into, pack_u32_slice_into, unpack_monotonic_u32_from, unpack_u32_slice_from,
};

impl IdDag {
    /// Encodes the [`IdDag`] into compact BP128 + CRC32C binary payload (`TXDG`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.oids.len() * 21);
        out.extend_from_slice(&ID_DAG_MAGIC);
        out.extend_from_slice(&ID_DAG_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.oids.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.segments.len() as u32).to_le_bytes());
        for oid in &self.oids {
            let algo_tag = match oid.algorithm() {
                HashAlgorithm::Sha1 => 0u8,
                HashAlgorithm::Sha256 => 1u8,
                HashAlgorithm::Sm3 => 2u8,
                HashAlgorithm::Blake3 => 3u8,
            };
            let raw = oid.as_slice();
            out.push(algo_tag);
            out.push(raw.len() as u8);
            out.extend_from_slice(raw);
        }

        let mut highs = Vec::with_capacity(self.segments.len());
        let mut parent_counts = Vec::with_capacity(self.segments.len());
        let mut flat_parents = Vec::new();
        for seg in &self.segments {
            highs.push(seg.high);
            parent_counts.push(seg.base_parents.len() as u32);
            flat_parents.extend_from_slice(&seg.base_parents);
        }
        pack_monotonic_u32_into(&highs, &mut out);
        pack_u32_slice_into(&parent_counts, &mut out);
        pack_u32_slice_into(&flat_parents, &mut out);

        let crc = crc32c(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    /// Decodes a binary [`IdDag`] payload after validating magic, version, and CRC32C.
    #[must_use]
    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        if raw.len() < 18 || raw[0..4] != ID_DAG_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        if version != ID_DAG_VERSION {
            return None;
        }
        let body = &raw[..raw.len() - 4];
        let expected_crc = u32::from_le_bytes([
            raw[raw.len() - 4],
            raw[raw.len() - 3],
            raw[raw.len() - 2],
            raw[raw.len() - 1],
        ]);
        if crc32c(body) != expected_crc {
            return None;
        }

        let oid_count = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]) as usize;
        let seg_count = u32::from_le_bytes([raw[10], raw[11], raw[12], raw[13]]) as usize;
        let mut cursor = 14usize;
        let mut oids = Vec::with_capacity(oid_count.min(65_536));
        let mut oid_to_id = FastOidMap::default();
        oid_to_id.reserve(oid_count.min(65_536));
        for idx in 0..oid_count {
            let oid = decode_oid_entry(body, &mut cursor)?;
            oid_to_id.insert(oid, idx as u32);
            oids.push(oid);
        }

        let mut highs = Vec::new();
        let c1 = unpack_monotonic_u32_from(&body[cursor..], &mut highs)?;
        cursor += c1;
        let mut parent_counts = Vec::new();
        let c2 = unpack_u32_slice_from(&body[cursor..], &mut parent_counts)?;
        cursor += c2;
        let mut flat_parents = Vec::new();
        let c3 = unpack_u32_slice_from(&body[cursor..], &mut flat_parents)?;
        cursor += c3;
        if cursor != body.len() || highs.len() != seg_count || parent_counts.len() != seg_count {
            return None;
        }

        let mut segments = Vec::with_capacity(seg_count);
        let mut low = 0u32;
        let mut p_cursor = 0usize;
        for idx in 0..seg_count {
            let high = highs[idx];
            if high < low {
                return None;
            }
            let p_len = parent_counts[idx] as usize;
            let p_end = p_cursor.checked_add(p_len)?;
            let parent_slice = flat_parents.get(p_cursor..p_end)?;
            p_cursor = p_end;
            segments.push(build_decoded_segment(low, high, parent_slice));
            low = high.saturating_add(1);
        }
        if p_cursor != flat_parents.len() {
            return None;
        }

        Some(Self {
            oids,
            oid_to_id,
            segments,
        })
    }
}

fn build_decoded_segment(low: u32, high: u32, parents: &[u32]) -> IdSegment {
    IdSegment {
        low,
        high,
        base_parents: parents.to_vec(),
    }
}

fn decode_oid_entry(body: &[u8], cursor: &mut usize) -> Option<Oid> {
    let algo_tag = *body.get(*cursor)?;
    let len_idx = cursor.checked_add(1)?;
    let digest_len = *body.get(len_idx)? as usize;
    let start = cursor.checked_add(2)?;
    let end = start.checked_add(digest_len)?;
    let slice = body.get(start..end)?;
    *cursor = end;
    match (algo_tag, digest_len) {
        (0, 20) => {
            let mut arr = [0u8; 20];
            arr.copy_from_slice(slice);
            Some(Oid::from_bytes(arr))
        }
        (1, 32) => {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(slice);
            Some(Oid::from_sha256(arr))
        }
        (2, 32) => {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(slice);
            Some(Oid::from_sm3(arr))
        }
        (3, 32) => {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(slice);
            Some(Oid::from_blake3(arr))
        }
        _ => None,
    }
}
