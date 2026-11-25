//! Module: fg-storage::warm_slot_ring::codec — CRC32C Warm Slot Ring Index & Matcher
//! File Path: crates/fg-storage/src/warm_slot_ring/codec.rs
//! Architecture Role: Encodes/decodes `slots.txm` (`TXWS` v1 + CRC32C) and scores warm slots
//!   against target projection trees via linear two-pointer sorted manifest intersection.

use std::fs;
use std::io;
use std::path::Path;

use fg_core::models::{FileMode, Oid};

const SLOTS_MAGIC: [u8; 4] = *b"TXWS";
const SLOTS_VERSION: u16 = 1;
const HEADER_LEN: usize = 20;
const TRAILER_LEN: usize = 4;

/// Single verified file entry materialized inside a cached warm slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotManifestEntry {
    pub rel_path: String,
    pub oid: Oid,
    pub mode: FileMode,
    pub size: u64,
    pub in_scope: bool,
}

/// Persisted metadata and clean file manifest for one recycled warm worktree slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarmSlotRecord {
    pub slot_id: u64,
    pub base_tree_oid: Oid,
    pub scope_hash: u64,
    pub mode_discriminant: u8,
    pub last_used_epoch: u64,
    pub manifest: Vec<SlotManifestEntry>,
}

/// Binary index persisting recycled warm worktree slots under `cache/warm-slots/slots.txm`.
#[derive(Debug, Clone)]
pub struct WarmSlotIndex {
    pub max_slots: usize,
    pub next_slot_id: u64,
    pub slots: Vec<WarmSlotRecord>,
}

impl WarmSlotIndex {
    /// Creates an empty slot ring bounded by `max_slots`.
    #[must_use]
    pub fn empty(max_slots: usize) -> Self {
        Self {
            max_slots,
            next_slot_id: 1,
            slots: Vec::new(),
        }
    }

    /// Reads and CRC32C-verifies `slots.txm` from disk.
    pub fn load_verified(path: &Path) -> Result<Self, String> {
        let raw_bytes = fs::read(path).map_err(|err| format!("read warm slot index: {err}"))?;
        Self::decode_verified(&raw_bytes)
    }

    /// Atomically writes `slots.txm`.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        let encoded = self.encode();
        fg_core::write_file_atomic(path, &encoded, false)
    }

    /// Serializes the slot ring with a trailing CRC32C checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(256);
        buf.extend_from_slice(&SLOTS_MAGIC);
        buf.extend_from_slice(&SLOTS_VERSION.to_le_bytes());
        buf.extend_from_slice(&(u16::try_from(self.max_slots).unwrap_or(u16::MAX)).to_le_bytes());
        buf.extend_from_slice(&self.next_slot_id.to_le_bytes());
        buf.extend_from_slice(&(u32::try_from(self.slots.len()).unwrap_or(u32::MAX)).to_le_bytes());

        for slot in &self.slots {
            buf.extend_from_slice(&slot.slot_id.to_le_bytes());
            buf.extend_from_slice(slot.base_tree_oid.as_bytes());
            buf.extend_from_slice(&slot.scope_hash.to_le_bytes());
            buf.push(slot.mode_discriminant);
            buf.extend_from_slice(&[0u8; 7]);
            buf.extend_from_slice(&slot.last_used_epoch.to_le_bytes());
            let mlen = u32::try_from(slot.manifest.len()).unwrap_or(u32::MAX);
            buf.extend_from_slice(&mlen.to_le_bytes());
            for manifest_entry in &slot.manifest {
                let path_bytes = manifest_entry.rel_path.as_bytes();
                let plen = u16::try_from(path_bytes.len()).unwrap_or(u16::MAX);
                buf.extend_from_slice(&plen.to_le_bytes());
                buf.extend_from_slice(&path_bytes[..plen as usize]);
                buf.extend_from_slice(manifest_entry.oid.as_bytes());
                buf.extend_from_slice(&manifest_entry.mode.to_u32().to_le_bytes());
                buf.extend_from_slice(&manifest_entry.size.to_le_bytes());
                buf.push(u8::from(manifest_entry.in_scope));
            }
        }
        let crc = fg_native::crc32c(&buf);
        buf.extend_from_slice(&crc.to_le_bytes());
        buf
    }

    /// Decodes and CRC32C-verifies raw `TXWS` bytes.
    pub fn decode_verified(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < HEADER_LEN + TRAILER_LEN {
            return Err("warm slot index truncated".to_owned());
        }
        if bytes[0..4] != SLOTS_MAGIC {
            return Err("warm slot index magic mismatch (expected TXWS)".to_owned());
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != SLOTS_VERSION {
            return Err(format!("unsupported TXWS version {version}"));
        }
        let body_end = bytes.len() - TRAILER_LEN;
        let stored_crc = read_u32(bytes, body_end)?;
        if stored_crc != fg_native::crc32c(&bytes[..body_end]) {
            return Err("warm slot index CRC32C mismatch".to_owned());
        }

        let max_slots = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let next_slot_id = read_u64(bytes, 8)?;
        let slot_count = read_u32(bytes, 16)? as usize;

        let mut cursor = HEADER_LEN;
        let mut slots = Vec::with_capacity(slot_count.min(64));
        for _ in 0..slot_count {
            let slot_id = read_u64(bytes, cursor)?;
            cursor += 8;
            let oid_slice = bytes
                .get(cursor..cursor + 20)
                .ok_or_else(|| "truncated slot tree oid".to_owned())?;
            let mut raw_oid = [0u8; 20];
            raw_oid.copy_from_slice(oid_slice);
            cursor += 20;
            let scope_hash = read_u64(bytes, cursor)?;
            cursor += 8;
            let mode_discriminant = *bytes
                .get(cursor)
                .ok_or_else(|| "truncated slot mode".to_owned())?;
            cursor += 8;
            let last_used_epoch = read_u64(bytes, cursor)?;
            cursor += 8;
            let mcount = read_u32(bytes, cursor)? as usize;
            cursor += 4;
            let mut manifest = Vec::with_capacity(mcount.min(4096));
            for _ in 0..mcount {
                let plen = u16::from_le_bytes([
                    *bytes
                        .get(cursor)
                        .ok_or_else(|| "truncated plen0".to_owned())?,
                    *bytes
                        .get(cursor + 1)
                        .ok_or_else(|| "truncated plen1".to_owned())?,
                ]) as usize;
                cursor += 2;
                let path_slice = bytes
                    .get(cursor..cursor + plen)
                    .ok_or_else(|| "truncated manifest path".to_owned())?;
                let rel_path = std::str::from_utf8(path_slice)
                    .map_err(|_| "non-utf8 manifest path".to_owned())?
                    .to_owned();
                cursor += plen;
                let eoid_slice = bytes
                    .get(cursor..cursor + 20)
                    .ok_or_else(|| "truncated entry oid".to_owned())?;
                let mut eraw = [0u8; 20];
                eraw.copy_from_slice(eoid_slice);
                cursor += 20;
                let mode = FileMode::from_u32(read_u32(bytes, cursor)?)
                    .map_err(|err| format!("invalid manifest mode: {err}"))?;
                cursor += 4;
                let size = read_u64(bytes, cursor)?;
                cursor += 8;
                let in_scope = *bytes
                    .get(cursor)
                    .ok_or_else(|| "truncated in_scope".to_owned())?
                    != 0;
                cursor += 1;
                manifest.push(SlotManifestEntry {
                    rel_path,
                    oid: Oid::from_bytes(eraw),
                    mode,
                    size,
                    in_scope,
                });
            }
            manifest.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));
            slots.push(WarmSlotRecord {
                slot_id,
                base_tree_oid: Oid::from_bytes(raw_oid),
                scope_hash,
                mode_discriminant,
                last_used_epoch,
                manifest,
            });
        }
        if cursor != body_end {
            return Err("trailing bytes before warm slot CRC32C".to_owned());
        }
        Ok(Self {
            max_slots,
            next_slot_id,
            slots,
        })
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated u32 field".to_owned())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| "truncated u64 field".to_owned())?;
    let arr: [u8; 8] = slice
        .try_into()
        .map_err(|_| "u64 slice conversion".to_owned())?;
    Ok(u64::from_le_bytes(arr))
}
