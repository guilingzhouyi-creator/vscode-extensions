//! Module: taxis_cmd::daemon_hot_cache — In-Daemon SIEVE Rings for Blobs & Projection Plans
//! File Path: src/bin/taxis_cmd/daemon_hot_cache.rs
//! Architecture Role: Holds process-local bounded SIEVE ring caches inside `DaemonHotCore`
//!   so hot small blobs (`<= 256 KiB`) and scoped preflight inventories survive across requests
//!   without re-inflating packs or re-walking immutable commit trees.

use std::path::Path;
use std::sync::Arc;

use fg_core::error::FractalResult;
use fg_core::models::{FileMode, ObjectKind, Oid};
use fg_core::traits::OdbStore;
use fg_pools::{SieveCacheStats, SieveRingCache};
use fg_storage::OdbRouter;
use fractal_git::LooseOdb;

/// Byte budget for small-blob caching inside the persistent daemon (64 MiB).
pub(crate) const DEFAULT_DAEMON_HOT_BLOB_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Blobs above 256 KiB stream on demand rather than crowding the resident blob ring.
pub(crate) const MAX_DAEMON_HOT_BLOB_BYTES: usize = 256 * 1024;
/// Byte budget for cached `(tree_oid, scope_hash, mode)` preflight inventories (16 MiB).
pub(crate) const DEFAULT_DAEMON_PREFLIGHT_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Byte budget for resident `EphemeralOverlay` sessions inside `DaemonHotCaches` (16 MiB).
pub(crate) const DEFAULT_DAEMON_OVERLAY_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// Cache key identifying an immutable tree projection + scope + mode combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CachedPreflightKey {
    pub(crate) tree_oid: Oid,
    pub(crate) scope_hash: u64,
    pub(crate) mode_discriminant: u8,
}

/// Compact preflight entry retained in memory for repeated multi-agent projection planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedPreflightItem {
    pub(crate) rel_path: String,
    pub(crate) oid: Oid,
    pub(crate) mode: FileMode,
    pub(crate) size: u64,
    pub(crate) in_scope: bool,
}

/// Combined SIEVE ring telemetry exposed by [`DaemonHotSession::hot_cache_stats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonHotCacheStats {
    pub blobs: SieveCacheStats,
    pub preflight: SieveCacheStats,
    pub overlays: SieveCacheStats,
}

/// Resident L3 SIEVE ring caches owned by a `DaemonHotCore`.
pub(crate) struct DaemonHotCaches {
    pub(crate) blobs: SieveRingCache<Oid, Arc<[u8]>>,
    pub(crate) preflight: SieveRingCache<CachedPreflightKey, Arc<[CachedPreflightItem]>>,
    pub(crate) overlays: SieveRingCache<String, Arc<fg_storage::EphemeralOverlay>>,
}

impl Default for DaemonHotCaches {
    fn default() -> Self {
        Self::new()
    }
}

impl DaemonHotCaches {
    /// Allocates bounded SIEVE rings with default daemon budgets.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            blobs: SieveRingCache::new(DEFAULT_DAEMON_HOT_BLOB_CACHE_BYTES),
            preflight: SieveRingCache::new(DEFAULT_DAEMON_PREFLIGHT_CACHE_BYTES),
            overlays: SieveRingCache::new(DEFAULT_DAEMON_OVERLAY_CACHE_BYTES),
        }
    }

    /// Reads an object from hot cache first, populating the blob ring on `<= 256 KiB` blobs.
    pub(crate) fn get_or_load_blob(
        &self,
        git_dir: &Path,
        odb_router: Option<&OdbRouter>,
        oid: &Oid,
    ) -> FractalResult<Vec<u8>> {
        if let Some(cached) = self.blobs.get_cloned(oid) {
            return Ok(cached.to_vec());
        }

        if let Some(router) = odb_router {
            if let Some((kind, shared)) = router.read_shared(oid)? {
                let bytes = shared.as_ref();
                if kind == ObjectKind::Blob && bytes.len() <= MAX_DAEMON_HOT_BLOB_BYTES {
                    let arc: Arc<[u8]> = Arc::from(bytes);
                    self.blobs.insert(*oid, arc, bytes.len());
                }
                return Ok(bytes.to_vec());
            }
        }

        let odb = LooseOdb::new(git_dir);
        let raw = odb.read_object(oid)?;
        let (kind, body) = fg_core::models::parse_loose_header(&raw)?;
        if kind == ObjectKind::Blob && body.len() <= MAX_DAEMON_HOT_BLOB_BYTES {
            let arc: Arc<[u8]> = Arc::from(body);
            self.blobs.insert(*oid, arc, body.len());
        }
        Ok(body.to_vec())
    }

    /// Retrieves a cached projection preflight inventory when present.
    #[allow(dead_code)]
    pub(crate) fn get_preflight(
        &self,
        key: &CachedPreflightKey,
    ) -> Option<Arc<[CachedPreflightItem]>> {
        self.preflight.get_cloned(key)
    }

    /// Inserts a computed preflight inventory weighted by approximate in-memory byte size.
    #[allow(dead_code)]
    pub(crate) fn put_preflight(
        &self,
        key: CachedPreflightKey,
        items: Arc<[CachedPreflightItem]>,
    ) -> bool {
        let approx_bytes = items.iter().fold(64usize, |acc, item| {
            acc.saturating_add(64 + item.rel_path.len())
        });
        self.preflight.insert(key, items, approx_bytes)
    }

    /// Retrieves a resident session overlay snapshot from the L3 overlay ring.
    #[allow(dead_code)]
    pub(crate) fn get_overlay(
        &self,
        session_id: &str,
    ) -> Option<Arc<fg_storage::EphemeralOverlay>> {
        self.overlays.get_cloned(&session_id.to_owned())
    }

    /// Inserts or updates a resident session overlay bounded by its byte footprint.
    #[allow(dead_code)]
    pub(crate) fn put_overlay(
        &self,
        session_id: String,
        overlay: Arc<fg_storage::EphemeralOverlay>,
    ) -> bool {
        let weight = overlay.approx_bytes();
        self.overlays.insert(session_id, overlay, weight)
    }

    /// Removes a flushed or cleared session overlay from the L3 ring.
    #[allow(dead_code)]
    pub(crate) fn invalidate_overlay(&self, session_id: &str) -> bool {
        self.overlays.remove(&session_id.to_owned()).is_some()
    }

    /// Invalidates preflight cache state on pack/ref refresh (blobs are immutable by OID).
    pub(crate) fn clear_on_pack_refresh(&self) {
        self.preflight.clear();
    }

    /// Returns a combined snapshot of blob, preflight, and overlay SIEVE ring counters.
    #[must_use]
    pub(crate) fn stats(&self) -> DaemonHotCacheStats {
        DaemonHotCacheStats {
            blobs: self.blobs.stats(),
            preflight: self.preflight.stats(),
            overlays: self.overlays.stats(),
        }
    }
}
