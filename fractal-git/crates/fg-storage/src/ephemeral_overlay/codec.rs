//! Module: fg-storage::ephemeral_overlay::codec — CRC32C Binary Ephemeral VFS Codec
//! File Path: crates/fg-storage/src/ephemeral_overlay/codec.rs
//! Architecture Role: Serializes and verifies `TXOV` v1 in-memory agent overlays.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use fg_core::models::{FileMode, Oid};

use super::paths::{normalize_overlay_rel_path, read_u16, read_u32, read_u64};

const OVERLAY_MAGIC: [u8; 4] = *b"TXOV";
const OVERLAY_VERSION: u16 = 1;
const HEADER_LEN: usize = 38;
const TRAILER_LEN: usize = 4;

/// Single mutated entry stored inside an [`EphemeralOverlay`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayEntry {
    Upsert { bytes: Vec<u8>, mode: FileMode },
    Delete,
}

/// Persistent overlay delta layered atop an immutable repository tree commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EphemeralOverlay {
    pub base_commit: Oid,
    pub scope_hash: u64,
    pub entries: BTreeMap<String, OverlayEntry>,
}

impl EphemeralOverlay {
    /// Constructs an empty overlay anchored to `(base_commit, scope_hash)`.
    #[must_use]
    pub fn empty(base_commit: Oid, scope_hash: u64) -> Self {
        Self {
            base_commit,
            scope_hash,
            entries: BTreeMap::new(),
        }
    }

    /// Estimates memory footprint in bytes for daemon SIEVE ring accounting.
    #[must_use]
    pub fn approx_bytes(&self) -> usize {
        self.entries.iter().fold(64usize, |total, (path, entry)| {
            let payload_len = match entry {
                OverlayEntry::Upsert { bytes, .. } => bytes.len(),
                OverlayEntry::Delete => 0,
            };
            total
                .saturating_add(48)
                .saturating_add(path.len())
                .saturating_add(payload_len)
        })
    }

    /// Serializes the overlay with a trailing CRC32C checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(&OVERLAY_MAGIC);
        buf.extend_from_slice(&OVERLAY_VERSION.to_le_bytes());
        buf.extend_from_slice(self.base_commit.as_bytes());
        buf.extend_from_slice(&self.scope_hash.to_le_bytes());
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        buf.extend_from_slice(&count.to_le_bytes());

        for (rel_path, entry) in &self.entries {
            let path_bytes = rel_path.as_bytes();
            let path_len = u16::try_from(path_bytes.len()).unwrap_or(u16::MAX);
            buf.extend_from_slice(&path_len.to_le_bytes());
            buf.extend_from_slice(&path_bytes[..path_len as usize]);
            match entry {
                OverlayEntry::Upsert { bytes, mode } => {
                    buf.push(1u8);
                    buf.extend_from_slice(&mode.to_u32().to_le_bytes());
                    let body_len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
                    buf.extend_from_slice(&body_len.to_le_bytes());
                    buf.extend_from_slice(&bytes[..body_len as usize]);
                }
                OverlayEntry::Delete => {
                    buf.push(0u8);
                }
            }
        }
        let checksum = fg_native::crc32c(&buf);
        buf.extend_from_slice(&checksum.to_le_bytes());
        buf
    }

    /// Decodes and CRC32C-verifies raw `TXOV` bytes.
    pub fn decode_verified(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < HEADER_LEN + TRAILER_LEN {
            return Err("ephemeral overlay truncated".to_owned());
        }
        if bytes[0..4] != OVERLAY_MAGIC {
            return Err("ephemeral overlay magic mismatch (expected TXOV)".to_owned());
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != OVERLAY_VERSION {
            return Err(format!("unsupported TXOV version {version}"));
        }
        let body_end = bytes.len() - TRAILER_LEN;
        let stored_crc = read_u32(bytes, body_end)?;
        if stored_crc != fg_native::crc32c(&bytes[..body_end]) {
            return Err("ephemeral overlay CRC32C mismatch".to_owned());
        }

        let mut raw_commit = [0u8; 20];
        raw_commit.copy_from_slice(&bytes[6..26]);
        let scope_hash = read_u64(bytes, 26)?;
        let count = read_u32(bytes, 34)? as usize;

        let mut cursor = HEADER_LEN;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let path_len = read_u16(bytes, cursor)? as usize;
            cursor += 2;
            let path_slice = bytes
                .get(cursor..cursor + path_len)
                .ok_or_else(|| "truncated overlay path".to_owned())?;
            let raw_path =
                std::str::from_utf8(path_slice).map_err(|_| "non-utf8 overlay path".to_owned())?;
            let rel_path = normalize_overlay_rel_path(raw_path).map_err(overlay_io_err_msg)?;
            cursor += path_len;

            let op_kind = *bytes
                .get(cursor)
                .ok_or_else(|| "truncated overlay op".to_owned())?;
            cursor += 1;
            let entry = match op_kind {
                0 => OverlayEntry::Delete,
                1 => {
                    let mode = FileMode::from_u32(read_u32(bytes, cursor)?)
                        .map_err(|err| format!("invalid overlay mode: {err}"))?;
                    cursor += 4;
                    let body_len = read_u32(bytes, cursor)? as usize;
                    cursor += 4;
                    let body_slice = bytes
                        .get(cursor..cursor + body_len)
                        .ok_or_else(|| "truncated overlay payload".to_owned())?;
                    cursor += body_len;
                    let mut copied = Vec::with_capacity(body_slice.len());
                    copied.extend_from_slice(body_slice);
                    OverlayEntry::Upsert {
                        bytes: copied,
                        mode,
                    }
                }
                other => return Err(unknown_op_kind_err(other)),
            };
            entries.insert(rel_path, entry);
        }
        if cursor != body_end {
            return Err("trailing bytes before overlay CRC32C".to_owned());
        }
        Ok(Self {
            base_commit: Oid::from_bytes(raw_commit),
            scope_hash,
            entries,
        })
    }

    /// Reads and CRC32C-verifies an overlay file from disk.
    pub fn load_verified(path: &Path) -> Result<Self, String> {
        let raw_bytes = fs::read(path).map_err(|err| format!("read overlay file: {err}"))?;
        Self::decode_verified(&raw_bytes)
    }

    /// Atomically writes the serialized overlay to disk.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        let encoded = self.encode();
        fg_core::write_file_atomic(path, &encoded, false)
    }
}

#[cold]
fn overlay_io_err_msg(err: io::Error) -> String {
    err.to_string()
}

#[cold]
fn unknown_op_kind_err(kind: u8) -> String {
    format!("unknown overlay op kind {kind}")
}
