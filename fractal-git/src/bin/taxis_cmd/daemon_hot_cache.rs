//! Module: taxis_cmd::daemon_hot_cache — In-Daemon Sharded SIEVE Rings for Blobs & Commit Trees
//! File Path: src/bin/taxis_cmd/daemon_hot_cache.rs
//! Architecture Role: Holds process-local bounded sharded SIEVE caches inside `DaemonHotCore`
//!   so hot small blobs (`<= 256 KiB`) and flattened commit tree snapshots survive across requests
//!   without re-inflating packs or re-walking immutable commit trees.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use fg_algorithms::traverse::{flatten_commit_tree_with, FlattenedTreeEntry};
use fg_core::error::FractalResult;
use fg_core::models::{ObjectKind, Oid};
use fg_core::traits::OdbStore;
use fg_pools::{ShardedSieveCache, SieveCacheStats};
use fg_storage::OdbRouter;
use fg_topology::IncrementalGraphStats;
use fractal_git::LooseOdb;

/// Byte budget for small-blob caching inside the persistent daemon (64 MiB).
pub(crate) const DEFAULT_DAEMON_HOT_BLOB_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Blobs above 256 KiB stream on demand rather than crowding the resident blob ring.
pub(crate) const MAX_DAEMON_HOT_BLOB_BYTES: usize = 256 * 1024;
/// Byte budget for cached flattened commit-tree snapshots used during preflight/guard checks (16 MiB).
pub(crate) const DEFAULT_DAEMON_PREFLIGHT_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Approximate per-entry overhead (BTree node + `String` header + `FlattenedTreeEntry`) in bytes.
const ESTIMATED_TREE_ENTRY_OVERHEAD_BYTES: usize = 96;

/// Shared immutable flattened commit-tree snapshot (`path -> (mode, oid)`).
pub(crate) type FlattenedCommitTree = Arc<BTreeMap<String, FlattenedTreeEntry>>;

/// Combined SIEVE ring telemetry exposed by [`DaemonHotSession::hot_cache_stats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonHotCacheStats {
    pub blobs: SieveCacheStats,
    pub preflight: SieveCacheStats,
    pub query_graph: IncrementalGraphStats,
}

/// Resident L3 sharded SIEVE ring caches owned by a `DaemonHotCore`.
pub(crate) struct DaemonHotCaches {
    pub(crate) blobs: ShardedSieveCache<Oid, Arc<[u8]>>,
    pub(crate) preflight: ShardedSieveCache<Oid, FlattenedCommitTree>,
    loose_fallback: LooseOdb,
}

impl DaemonHotCaches {
    /// Allocates bounded sharded SIEVE rings and a cacheless loose fallback bound to `git_dir`.
    #[must_use]
    pub(crate) fn open(git_dir: &Path) -> Self {
        Self {
            blobs: ShardedSieveCache::new(DEFAULT_DAEMON_HOT_BLOB_CACHE_BYTES),
            preflight: ShardedSieveCache::new(DEFAULT_DAEMON_PREFLIGHT_CACHE_BYTES),
            loose_fallback: LooseOdb::without_cache(git_dir),
        }
    }

    /// Reads an object from hot cache first, populating the blob ring on `<= 256 KiB` blobs.
    pub(crate) fn get_or_load_blob(
        &self,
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
                    self.blobs.insert(*oid, Arc::clone(&shared), bytes.len());
                }
                return Ok(bytes.to_vec());
            }
        }

        let raw = self.loose_fallback.read_object(oid)?;
        let (kind, body) = fg_core::models::parse_loose_header(&raw)?;
        if kind == ObjectKind::Blob && body.len() <= MAX_DAEMON_HOT_BLOB_BYTES {
            let arc: Arc<[u8]> = Arc::from(body);
            self.blobs.insert(*oid, arc, body.len());
        }
        Ok(body.to_vec())
    }

    /// Returns a cached flattened commit tree for `commit_oid`, walking ODB once on miss.
    pub(crate) fn get_or_load_commit_tree(
        &self,
        odb_router: Option<&OdbRouter>,
        commit_oid: &Oid,
    ) -> FractalResult<FlattenedCommitTree> {
        if let Some(cached) = self.preflight.get_cloned(commit_oid) {
            return Ok(cached);
        }
        let flattened = flatten_commit_tree_with(commit_oid, &|obj_oid| {
            self.get_or_load_blob(odb_router, obj_oid)
        })?;
        let approx_bytes = estimate_flattened_tree_bytes(&flattened);
        let shared = Arc::new(flattened);
        self.preflight
            .insert(*commit_oid, Arc::clone(&shared), approx_bytes);
        Ok(shared)
    }

    /// Invalidates cached commit-tree snapshots on pack/ref refresh (blobs are immutable by OID).
    pub(crate) fn clear_on_pack_refresh(&self) {
        self.preflight.clear();
    }

    /// Returns a combined snapshot of blob and commit-tree preflight SIEVE ring counters.
    #[must_use]
    pub(crate) fn stats(&self) -> DaemonHotCacheStats {
        DaemonHotCacheStats {
            blobs: self.blobs.stats(),
            preflight: self.preflight.stats(),
            query_graph: IncrementalGraphStats::default(),
        }
    }
}

/// Estimates resident heap footprint for a flattened commit-tree snapshot so SIEVE enforces budgets.
fn estimate_flattened_tree_bytes(tree: &BTreeMap<String, FlattenedTreeEntry>) -> usize {
    let mut total = std::mem::size_of::<BTreeMap<String, FlattenedTreeEntry>>();
    for path in tree.keys() {
        total = total
            .saturating_add(path.len())
            .saturating_add(ESTIMATED_TREE_ENTRY_OVERHEAD_BYTES);
    }
    total.max(ESTIMATED_TREE_ENTRY_OVERHEAD_BYTES)
}
