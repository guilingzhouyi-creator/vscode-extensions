//! Module: fg-storage::materialized_cache — Cross-Process Same-Volume SIEVE CAS Pool
//! File Path: crates/fg-storage/src/materialized_cache/mod.rs
//! Architecture Role: Stores uncompressed immutable blobs by `<2hex>/<oid>` on the same volume
//!   as worktree projections so subsequent projections skip pack inflation and use ReFS/Btrfs
//!   block clones or NTFS `GhostHardlink` for out-of-scope read-only paths.

mod fs_ops;
pub mod ring_index;
#[cfg(test)]
mod unit_tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fg_core::models::{current_unix_seconds_u64, Oid};

pub use fs_ops::same_volume;
use fs_ops::{
    count_tmp_files, encode_oid_hex, project_cached_file, prune_cache_shards,
    try_populate_cas_file, volume_anchor, write_target_direct, VolumeAnchor,
};
pub use ring_index::{RingIndex, RingIndexEntry};

/// Default L1 materialized CAS blob cache budget (512 MiB).
pub const DEFAULT_MATERIALIZED_CACHE_BYTES: u64 = 512 * 1024 * 1024;
/// Blobs above 16 MiB stream straight from ODB without pinning ring capacity.
pub const MAX_CACHED_BLOB_BYTES: usize = 16 * 1024 * 1024;
/// Relative cache subdirectory under a repository's common `.taxis/` directory.
pub const CACHE_SUBDIR: &str = "cache/blobs";
const RING_INDEX_FILE: &str = "ring-index.txm";
const RING_LOCK_FILE: &str = "ring-index.txm.lock";
const LOCK_TIMEOUT_MS: u64 = fg_core::constants::runtime::CONTAINER_LOCK_TIMEOUT_MS;

/// Isolation contract requested when materializing an entry to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterializeTargetKind {
    ReadOnlyGhost,
    WritableInScope,
}

/// Strategy outcome returned when materializing from the L1 CAS pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterializeOutcome {
    HitReflink,
    HitHardlink,
    HitCopy,
    MissPopulated,
    BypassedOversize,
}

/// Health summary emitted for `taxis doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheHealthSummary {
    pub present: bool,
    pub entries: usize,
    pub total_bytes: u64,
    pub stale_tmp_files: usize,
    pub healthy: bool,
    pub detail: String,
}

/// Summary returned by [`MaterializedBlobPool::prune_all`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePruneReport {
    pub entries_removed: usize,
    pub bytes_reclaimed: u64,
}

/// Bounded same-volume immutable blob pool backed by a CRC32C SIEVE eviction ring.
pub struct MaterializedBlobPool {
    cache_root: PathBuf,
    max_bytes: u64,
    anchor: Option<VolumeAnchor>,
}

impl MaterializedBlobPool {
    /// Opens a materialized CAS pool at `cache_root` with ceiling `max_bytes`.
    #[must_use]
    pub fn open(cache_root: PathBuf, max_bytes: u64) -> Self {
        let anchor = volume_anchor(&cache_root);
        Self {
            cache_root,
            max_bytes,
            anchor,
        }
    }

    /// Opens the repository's default pool under `<common_dir>/cache/blobs` (512 MiB).
    #[must_use]
    pub fn open_default(common_dir: &Path) -> Self {
        Self::open(
            common_dir.join(CACHE_SUBDIR),
            DEFAULT_MATERIALIZED_CACHE_BYTES,
        )
    }

    /// Root directory storing sharded CAS blobs and `ring-index.txm`.
    #[must_use]
    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// Configured maximum cache capacity in bytes (`0` disables caching).
    #[must_use]
    pub const fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// Reports whether `dest_path` shares a volume with this pool.
    #[must_use]
    pub fn is_same_volume_as(&self, dest_path: &Path) -> bool {
        matches!((&self.anchor, volume_anchor(dest_path)), (Some(a), Some(b)) if a == &b)
    }

    /// Returns the shard path `<cache_root>/<2hex>/<full_hex>` for `oid`.
    #[must_use]
    pub fn blob_path(&self, oid: &Oid) -> PathBuf {
        let mut hex_buf = [0u8; 40];
        encode_oid_hex(oid, &mut hex_buf);
        let hex_str = std::str::from_utf8(&hex_buf).unwrap_or("00");
        self.cache_root.join(&hex_str[..2]).join(hex_str)
    }

    /// Lock-free projection fast path if `oid` already resides in the CAS pool.
    pub fn materialize_if_present(
        &self,
        oid: &Oid,
        dst: &Path,
        kind: MaterializeTargetKind,
    ) -> Option<MaterializeOutcome> {
        self.materialize_if_present_on_volume(oid, dst, kind, self.is_same_volume_as(dst))
    }

    /// Fast path with a precomputed `same_vol` flag for batched directory materialization.
    pub fn materialize_if_present_on_volume(
        &self,
        oid: &Oid,
        dst: &Path,
        kind: MaterializeTargetKind,
        same_vol: bool,
    ) -> Option<MaterializeOutcome> {
        if self.max_bytes == 0 {
            return None;
        }
        let cached = self.blob_path(oid);
        if !cached.is_file() {
            return None;
        }
        project_cached_file(&cached, dst, kind, same_vol)
    }

    /// Writes `payload` into the immutable pool (when eligible) and materializes `dst`.
    /// Returns `(outcome, was_cached_new_entry)`.
    pub fn populate_and_materialize(
        &self,
        oid: &Oid,
        payload: &[u8],
        dst: &Path,
        kind: MaterializeTargetKind,
    ) -> io::Result<(MaterializeOutcome, bool)> {
        if self.max_bytes == 0
            || payload.len() > MAX_CACHED_BLOB_BYTES
            || (payload.len() as u64) > self.max_bytes
        {
            write_target_direct(dst, payload, kind)?;
            return Ok((MaterializeOutcome::BypassedOversize, false));
        }

        let cached_path = self.blob_path(oid);
        if !cached_path.is_file() {
            let _ = try_populate_cas_file(&cached_path, payload);
        }

        let same_vol = self.is_same_volume_as(dst);
        if kind == MaterializeTargetKind::ReadOnlyGhost
            && same_vol
            && cached_path.is_file()
            && project_cached_file(&cached_path, dst, kind, true).is_some()
        {
            return Ok((MaterializeOutcome::MissPopulated, true));
        }

        write_target_direct(dst, payload, kind)?;
        Ok((MaterializeOutcome::MissPopulated, true))
    }

    /// Records populated/touched blobs under `ContainerFileLock` and unlinks evicted CAS files.
    pub fn commit_ring_batch(&self, populated: &[(Oid, u64)]) -> io::Result<usize> {
        if self.max_bytes == 0 || populated.is_empty() {
            return Ok(0);
        }
        fs::create_dir_all(&self.cache_root)?;
        let lock_path = self.cache_root.join(RING_LOCK_FILE);
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire cache ring lock: {err}")))?;

        let idx_path = self.cache_root.join(RING_INDEX_FILE);
        let mut ring = if idx_path.is_file() {
            RingIndex::load_verified(&idx_path).unwrap_or_else(|_| RingIndex::empty(self.max_bytes))
        } else {
            RingIndex::empty(self.max_bytes)
        };
        ring.max_bytes = self.max_bytes;

        let evicted = ring.record_batch(populated, current_unix_seconds_u64());
        ring.save_atomic(&idx_path)?;

        let mut removed = 0usize;
        let mut hex_buf = [0u8; 40];
        let mut rel = String::with_capacity(43);
        for oid in &evicted {
            encode_oid_hex(oid, &mut hex_buf);
            let hex_str = std::str::from_utf8(&hex_buf).unwrap_or("00");
            rel.clear();
            rel.push_str(&hex_str[..2]);
            rel.push('/');
            rel.push_str(hex_str);
            if fs::remove_file(self.cache_root.join(&rel)).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Verifies `ring-index.txm` CRC32C integrity and counts stray `.tmp.` staging artifacts.
    #[must_use]
    pub fn inspect_health(&self) -> CacheHealthSummary {
        if !self.cache_root.exists() {
            return CacheHealthSummary {
                present: false,
                entries: 0,
                total_bytes: 0,
                stale_tmp_files: 0,
                healthy: true,
                detail: "no materialized cache allocated yet".to_owned(),
            };
        }
        let stale_tmp_files = count_tmp_files(&self.cache_root);
        let idx_path = self.cache_root.join(RING_INDEX_FILE);
        if !idx_path.is_file() {
            return CacheHealthSummary {
                present: true,
                entries: 0,
                total_bytes: 0,
                stale_tmp_files,
                healthy: stale_tmp_files == 0,
                detail: if stale_tmp_files == 0 {
                    "cache dir present without ring-index.txm".to_owned()
                } else {
                    format!("{stale_tmp_files} stale staging file(s); run 'taxis gc --prune-cache'")
                },
            };
        }
        match RingIndex::load_verified(&idx_path) {
            Ok(ring) => {
                let total_bytes = ring.total_bytes();
                let entries = ring.entries.len();
                let healthy = stale_tmp_files == 0;
                CacheHealthSummary {
                    present: true,
                    entries,
                    total_bytes,
                    stale_tmp_files,
                    healthy,
                    detail: format!(
                        "{entries} cached blob(s), {total_bytes} B, stale_tmp={stale_tmp_files}"
                    ),
                }
            }
            Err(reason) => CacheHealthSummary {
                present: true,
                entries: 0,
                total_bytes: 0,
                stale_tmp_files,
                healthy: false,
                detail: format!("corrupt ring-index.txm: {reason}"),
            },
        }
    }

    /// Unlinks all cached blobs, staging artifacts, and resets `ring-index.txm` under lock.
    pub fn prune_all(&self) -> io::Result<CachePruneReport> {
        if !self.cache_root.exists() {
            return Ok(CachePruneReport {
                entries_removed: 0,
                bytes_reclaimed: 0,
            });
        }
        let lock_path = self.cache_root.join(RING_LOCK_FILE);
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire cache prune lock: {err}")))?;

        let idx_path = self.cache_root.join(RING_INDEX_FILE);
        if idx_path.is_file() {
            let _ = fs::remove_file(&idx_path);
        }
        prune_cache_shards(&self.cache_root)
    }
}
