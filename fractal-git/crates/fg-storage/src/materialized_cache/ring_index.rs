//! Module: fg-storage::materialized_cache::ring_index — CRC32C SIEVE Disk Ring Index
//! File Path: crates/fg-storage/src/materialized_cache/ring_index.rs
//! Architecture Role: Maintains bounded byte accounting and SIEVE clock-hand eviction state
//!   for cached unarchived blobs in `ring-index.txm`, protected by CRC32C and atomic rename.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use fg_core::models::Oid;

const RING_INDEX_MAGIC: [u8; 4] = *b"TXMR";
const RING_INDEX_VERSION: u16 = 1;
const HEADER_LEN: usize = 24;
const RECORD_LEN: usize = 41;
const TRAILER_LEN: usize = 4;

/// Single cached blob record tracked inside `ring-index.txm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingIndexEntry {
    pub oid: Oid,
    pub size_bytes: u64,
    pub epoch: u64,
    pub visited: bool,
}

/// Persisted SIEVE eviction ring tracking cached blob OIDs and byte footprints.
#[derive(Debug, Clone)]
pub struct RingIndex {
    pub max_bytes: u64,
    pub hand: usize,
    pub entries: Vec<RingIndexEntry>,
}

impl RingIndex {
    /// Creates an empty ring index governed by `max_bytes`.
    #[must_use]
    pub fn empty(max_bytes: u64) -> Self {
        Self {
            max_bytes,
            hand: 0,
            entries: Vec::new(),
        }
    }

    /// Total uncompressed bytes currently accounted for in this ring.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.entries
            .iter()
            .fold(0u64, |acc, item| acc.saturating_add(item.size_bytes))
    }

    /// Decodes and CRC32C-verifies raw `TXMR` index bytes.
    pub fn decode_verified(bytes: &[u8]) -> Result<Self, String> {
        let min_len = HEADER_LEN + TRAILER_LEN;
        if bytes.len() < min_len {
            return Err("ring index truncated below header+trailer".to_owned());
        }
        if bytes[0..4] != RING_INDEX_MAGIC {
            return Err("ring index magic mismatch (expected TXMR)".to_owned());
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != RING_INDEX_VERSION {
            return Err(format!("unsupported TXMR version {version}"));
        }
        let max_bytes = u64::from_le_bytes(bytes[8..16].try_into().map_err(|_| "hdr max_bytes")?);
        let hand = u32::from_le_bytes(bytes[16..20].try_into().map_err(|_| "hdr hand")?) as usize;
        let count = u32::from_le_bytes(bytes[20..24].try_into().map_err(|_| "hdr count")?) as usize;

        let expected_len = HEADER_LEN
            .checked_add(count.saturating_mul(RECORD_LEN))
            .and_then(|n| n.checked_add(TRAILER_LEN))
            .ok_or_else(|| "ring index size overflow".to_owned())?;
        if bytes.len() != expected_len {
            return Err("ring index byte length disagrees with record count".to_owned());
        }

        let body_end = bytes.len() - TRAILER_LEN;
        let stored_crc = u32::from_le_bytes(
            bytes[body_end..body_end + 4]
                .try_into()
                .map_err(|_| "trailer crc")?,
        );
        let actual_crc = fg_native::crc32c(&bytes[..body_end]);
        if stored_crc != actual_crc {
            return Err("ring index CRC32C mismatch".to_owned());
        }

        let mut entries = Vec::with_capacity(count);
        for chunk in bytes[HEADER_LEN..body_end].as_chunks::<RECORD_LEN>().0 {
            let mut raw_oid = [0u8; 20];
            raw_oid.copy_from_slice(&chunk[0..20]);
            let size_bytes =
                u64::from_le_bytes(chunk[20..28].try_into().map_err(|_| "entry size")?);
            let epoch = u64::from_le_bytes(chunk[28..36].try_into().map_err(|_| "entry epoch")?);
            let visited = chunk[36] != 0;
            entries.push(RingIndexEntry {
                oid: Oid::from_bytes(raw_oid),
                size_bytes,
                epoch,
                visited,
            });
        }
        Ok(Self {
            max_bytes,
            hand: if entries.is_empty() {
                0
            } else {
                hand % entries.len()
            },
            entries,
        })
    }

    /// Encodes the ring index with a trailing CRC32C checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let norm_hand = if self.entries.is_empty() {
            0u32
        } else {
            u32::try_from(self.hand % self.entries.len()).unwrap_or(0)
        };
        let body_len = HEADER_LEN + self.entries.len() * RECORD_LEN;
        let mut buf = Vec::with_capacity(body_len + TRAILER_LEN);
        buf.extend_from_slice(&RING_INDEX_MAGIC);
        buf.extend_from_slice(&RING_INDEX_VERSION.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&self.max_bytes.to_le_bytes());
        buf.extend_from_slice(&norm_hand.to_le_bytes());
        buf.extend_from_slice(&count.to_le_bytes());
        for entry in &self.entries {
            buf.extend_from_slice(entry.oid.as_bytes());
            buf.extend_from_slice(&entry.size_bytes.to_le_bytes());
            buf.extend_from_slice(&entry.epoch.to_le_bytes());
            buf.push(u8::from(entry.visited));
            buf.extend_from_slice(&[0u8; 4]);
        }
        let crc = fg_native::crc32c(&buf);
        buf.extend_from_slice(&crc.to_le_bytes());
        buf
    }

    /// Reads and verifies `ring-index.txm` from disk.
    pub fn load_verified(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|err| format!("read ring index: {err}"))?;
        Self::decode_verified(&bytes)
    }

    /// Atomically writes `ring-index.txm` using a staging file + rename.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        let encoded = self.encode();
        fg_core::write_file_atomic(path, &encoded, false)
    }

    /// Inserts or touches a batch of cached blobs and returns OIDs evicted via SIEVE.
    pub fn record_batch(&mut self, items: &[(Oid, u64)], now_epoch: u64) -> Vec<Oid> {
        if items.is_empty() && self.total_bytes() <= self.max_bytes {
            return Vec::new();
        }
        let mut pos_map: HashMap<Oid, usize> =
            HashMap::with_capacity(self.entries.len() + items.len());
        let mut total_bytes = 0u64;
        for (idx, entry) in self.entries.iter().enumerate() {
            pos_map.insert(entry.oid, idx);
            total_bytes = total_bytes.saturating_add(entry.size_bytes);
        }

        for &(oid, size_bytes) in items {
            if self.max_bytes > 0 && size_bytes > self.max_bytes {
                continue;
            }
            if let Some(&idx) = pos_map.get(&oid) {
                let slot = &mut self.entries[idx];
                total_bytes = total_bytes
                    .saturating_sub(slot.size_bytes)
                    .saturating_add(size_bytes);
                slot.size_bytes = size_bytes;
                slot.epoch = now_epoch;
                slot.visited = true;
            } else {
                let new_idx = self.entries.len();
                self.entries.push(RingIndexEntry {
                    oid,
                    size_bytes,
                    epoch: now_epoch,
                    visited: false,
                });
                pos_map.insert(oid, new_idx);
                total_bytes = total_bytes.saturating_add(size_bytes);
            }
        }

        if total_bytes <= self.max_bytes || self.entries.is_empty() {
            return Vec::new();
        }

        let len = self.entries.len();
        let mut evicted_flags = vec![false; len];
        let mut evicted_oids = Vec::new();
        let mut cursor = self.hand % len;
        let max_steps = len.saturating_mul(2).saturating_add(1);
        for _ in 0..max_steps {
            if total_bytes <= self.max_bytes {
                break;
            }
            if !evicted_flags[cursor] {
                if self.entries[cursor].visited {
                    self.entries[cursor].visited = false;
                } else {
                    evicted_flags[cursor] = true;
                    total_bytes = total_bytes.saturating_sub(self.entries[cursor].size_bytes);
                    evicted_oids.push(self.entries[cursor].oid);
                }
            }
            cursor = (cursor + 1) % len;
        }

        let live_before_cursor = evicted_flags[..cursor]
            .iter()
            .filter(|flag| !**flag)
            .count();
        let mut idx = 0usize;
        self.entries.retain(|_| {
            let keep = !evicted_flags[idx];
            idx += 1;
            keep
        });
        self.hand = if self.entries.is_empty() {
            0
        } else {
            live_before_cursor % self.entries.len()
        };
        evicted_oids
    }
}
