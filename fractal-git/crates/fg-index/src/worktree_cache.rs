//! Module: fg-index — Sidecar Worktree Cache (`worktree.txw` / `TXWC` v2)
//! File Path: crates/fg-index/src/worktree_cache.rs
//! Architecture Role: Persists derived worktree acceleration caches (`CacheTreeNode` and
//!   `UntrackedCache`) outside the main `repo.txc` container so status/add fast paths avoid lock
//!   contention and fail closed on index-fingerprint drift or corruption.
//! Dependencies & Triggers: Uses `fg_core::Sm3Hasher`, `fg_core::write_file_atomic`, `cache_tree`,
//!   and `untracked_cache`.
//! Responsibilities: Full-entry index-fingerprint binding, monitor instance binding, pure-Rust
//!   Castagnoli CRC32C integrity framing, fail-closed loading, and crash-safe atomic persistence.

use std::io;
use std::path::Path;

use fg_core::models::{HashAlgorithm, Oid};
use fg_core::{write_file_atomic, Sm3Hasher};

use crate::cache_tree::CacheTreeNode;
use crate::untracked_cache::UntrackedCache;

/// Magic bytes identifying a `TXWC` worktree sidecar cache file.
pub const TXWC_MAGIC: [u8; 4] = *b"TXWC";

/// Supported `TXWC` binary format version.
pub const TXWC_VERSION: u16 = 2;

const FLAG_TREE_PRESENT: u16 = 0x0001;
const FLAG_UNTR_PRESENT: u16 = 0x0002;
const KNOWN_FLAGS_MASK: u16 = FLAG_TREE_PRESENT | FLAG_UNTR_PRESENT;
const HEADER_BYTES: usize = 4 + 2 + 2 + 32 + 8 + 8;
const TRAILER_BYTES: usize = 4;

/// Computes the Castagnoli CRC32C checksum of `payload` via `fg_core::simd::crc32c`.
#[inline]
pub fn crc32c_castagnoli(payload: &[u8]) -> u32 {
    fg_core::simd::crc32c(payload)
}

/// Complete staging-entry metadata bound into the `TXWC` index fingerprint digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexFingerprintInput<'a> {
    /// Repository-relative path of the staged entry.
    pub path: &'a str,
    /// Git file mode bits (for example `0o100644` or `0o100755`).
    pub mode: u32,
    /// Staged object identifier.
    pub oid: Oid,
    /// Recorded byte size of the staged worktree file.
    pub size: u64,
    /// Modification timestamp whole seconds.
    pub mtime_secs: i64,
    /// Modification timestamp sub-second nanoseconds.
    pub mtime_nanos: u32,
    /// Metadata-change timestamp whole seconds.
    pub ctime_secs: i64,
    /// Metadata-change timestamp sub-second nanoseconds.
    pub ctime_nanos: u32,
    /// Device identifier from stat metadata.
    pub dev: u64,
    /// Inode identifier from stat metadata.
    pub ino: u64,
    /// Index entry flags byte.
    pub flags: u8,
}

/// Ephemeral worktree acceleration sidecar bound cryptographically to an `INDX` snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeSidecarCache {
    /// Deterministic SM3 digest binding this sidecar to a specific `INDX` state.
    pub bound_index_fingerprint: [u8; 32],
    /// Unique runtime instance identifier of the daemon FSMonitor that produced `last_fsmonitor_epoch`.
    pub monitor_instance_id: u64,
    /// Monotonic filesystem-monitor epoch recorded when the sidecar was emitted.
    pub last_fsmonitor_epoch: u64,
    /// Optional hierarchical tree OID cache (`TREE` block).
    pub cache_tree: Option<CacheTreeNode>,
    /// Optional untracked directory scan cache (`UNTR` block).
    pub untracked_cache: Option<UntrackedCache>,
}

impl WorktreeSidecarCache {
    /// Computes a deterministic 32-byte SM3 digest over every metadata field of each staged entry
    /// so mode, ctime, device, inode, or flag mutations always invalidate cached sidecars.
    pub fn compute_index_fingerprint(entries: &[IndexFingerprintInput<'_>]) -> [u8; 32] {
        let mut hasher = Sm3Hasher::new();
        hasher.update(b"TXWC-INDX-FP-V2\0");
        hasher.update(&(entries.len() as u64).to_le_bytes());
        // Fixed metadata frame after path: mode (4) + algo_tag (1) + oid (20 or 32) +
        // size (8) + mtime_secs (8) + mtime_nanos (4) + ctime_secs (8) + ctime_nanos (4) +
        // dev (8) + ino (8) + flags (1) = 74 bytes (SHA-1) or 86 bytes (SHA-256 / SM3).
        let mut meta_buf = [0u8; 86];
        for entry in entries {
            hasher.update(&(entry.path.len() as u32).to_le_bytes());
            hasher.update(entry.path.as_bytes());
            let algo_tag: u8 = match entry.oid.algorithm() {
                HashAlgorithm::Sha1 => 1,
                HashAlgorithm::Sha256 => 2,
                HashAlgorithm::Sm3 => 3,
                HashAlgorithm::Blake3 => 4,
            };
            let oid_bytes = entry.oid.as_slice();
            let tail_start = 5 + oid_bytes.len();
            meta_buf[0..4].copy_from_slice(&entry.mode.to_le_bytes());
            meta_buf[4] = algo_tag;
            meta_buf[5..tail_start].copy_from_slice(oid_bytes);
            meta_buf[tail_start..tail_start + 8].copy_from_slice(&entry.size.to_le_bytes());
            meta_buf[tail_start + 8..tail_start + 16]
                .copy_from_slice(&entry.mtime_secs.to_le_bytes());
            meta_buf[tail_start + 16..tail_start + 20]
                .copy_from_slice(&entry.mtime_nanos.to_le_bytes());
            meta_buf[tail_start + 20..tail_start + 28]
                .copy_from_slice(&entry.ctime_secs.to_le_bytes());
            meta_buf[tail_start + 28..tail_start + 32]
                .copy_from_slice(&entry.ctime_nanos.to_le_bytes());
            meta_buf[tail_start + 32..tail_start + 40].copy_from_slice(&entry.dev.to_le_bytes());
            meta_buf[tail_start + 40..tail_start + 48].copy_from_slice(&entry.ino.to_le_bytes());
            meta_buf[tail_start + 48] = entry.flags;
            hasher.update(&meta_buf[..tail_start + 49]);
        }
        hasher.finalize()
    }

    /// Loads and validates `path` against `expected_fingerprint`, failing closed (`None`) on any
    /// missing file, truncation, bad header, CRC32C mismatch, or fingerprint mismatch.
    pub fn load_if_valid(path: &Path, expected_fingerprint: &[u8; 32]) -> Option<Self> {
        let raw_bytes = std::fs::read(path).ok()?;
        if raw_bytes.len() < HEADER_BYTES + TRAILER_BYTES {
            return None;
        }
        let split_at = raw_bytes.len() - TRAILER_BYTES;
        let (frame_body, trailer) = raw_bytes.split_at(split_at);
        let stored_crc = u32::from_le_bytes(trailer.try_into().ok()?);
        if crc32c_castagnoli(frame_body) != stored_crc {
            return None;
        }

        if frame_body.get(0..4)? != TXWC_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes(frame_body.get(4..6)?.try_into().ok()?);
        if version != TXWC_VERSION {
            return None;
        }
        let flags = u16::from_le_bytes(frame_body.get(6..8)?.try_into().ok()?);
        if flags & !KNOWN_FLAGS_MASK != 0 {
            return None;
        }
        let fingerprint: [u8; 32] = frame_body.get(8..40)?.try_into().ok()?;
        if &fingerprint != expected_fingerprint {
            return None;
        }
        let monitor_instance_id = u64::from_le_bytes(frame_body.get(40..48)?.try_into().ok()?);
        let last_fsmonitor_epoch = u64::from_le_bytes(frame_body.get(48..56)?.try_into().ok()?);

        let mut cursor = &frame_body[HEADER_BYTES..];
        let cache_tree = if flags & FLAG_TREE_PRESENT != 0 {
            Some(CacheTreeNode::decode_from(&mut cursor)?)
        } else {
            None
        };
        let untracked_cache = if flags & FLAG_UNTR_PRESENT != 0 {
            Some(UntrackedCache::decode_from(&mut cursor)?)
        } else {
            None
        };
        if !cursor.is_empty() {
            return None;
        }

        Some(Self {
            bound_index_fingerprint: fingerprint,
            monitor_instance_id,
            last_fsmonitor_epoch,
            cache_tree,
            untracked_cache,
        })
    }

    /// Encodes this sidecar with a Castagnoli CRC32C trailer and persists it atomically to `path`.
    ///
    /// # Errors
    ///
    /// Propagates any `io::Error` encountered while creating parent directories, syncing, or
    /// atomically renaming the temporary staging file.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        let mut flags = 0u16;
        if self.cache_tree.is_some() {
            flags |= FLAG_TREE_PRESENT;
        }
        if self.untracked_cache.is_some() {
            flags |= FLAG_UNTR_PRESENT;
        }

        let mut encoded = Vec::with_capacity(256);
        encoded.extend_from_slice(&TXWC_MAGIC);
        encoded.extend_from_slice(&TXWC_VERSION.to_le_bytes());
        encoded.extend_from_slice(&flags.to_le_bytes());
        encoded.extend_from_slice(&self.bound_index_fingerprint);
        encoded.extend_from_slice(&self.monitor_instance_id.to_le_bytes());
        encoded.extend_from_slice(&self.last_fsmonitor_epoch.to_le_bytes());

        if let Some(ref tree) = self.cache_tree {
            tree.encode_into(&mut encoded);
        }
        if let Some(ref untracked) = self.untracked_cache {
            untracked.encode_into(&mut encoded);
        }

        let checksum = crc32c_castagnoli(&encoded);
        encoded.extend_from_slice(&checksum.to_le_bytes());
        write_file_atomic(path, &encoded, false)
    }
}

#[cfg(test)]
#[path = "worktree_cache_tests.rs"]
mod tests;
