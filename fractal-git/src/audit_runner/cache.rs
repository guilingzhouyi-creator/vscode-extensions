//! Module: Fractal Git — Content-Addressed OID Snapshot Audit Cache
//! File Path: src/audit_runner/cache.rs
//! Architecture Role: Backed by `fg_pools::SieveRingCache<(Oid, u64), Arc<FileAuditOutcome>>`
//!   with a 32 MiB byte budget so `evaluate_and_seal_snapshot` reuses per-file outcomes for
//!   unchanged Git blob OIDs while recomputing cross-file dependency cycles across the snapshot.
//! Dependencies & Triggers: Consumes `fg_core::models::compute_object_oid` and `fg_gate::audit_engine`.
//! Responsibilities: Guarantee deterministic hit/miss semantics and thread-safe cache telemetry.
//! Exit Semantics & Design Rationale: Zero worktree I/O; path-verified hits prevent cross-extension
//!   or test/prod classification aliasing across identical byte blobs.

use std::sync::{Arc, OnceLock};

use fg_core::error::FractalResult;
use fg_core::models::{compute_object_oid, ObjectKind, Oid};
use fg_gate::audit_engine::{
    analyze_dependency_cycles, audit_snapshot_slices, group_cross_language_imports,
    FileAuditOutcome, SnapshotAuditBundle, SnapshotFileSlice,
};
use fg_pools::{SieveCacheStats, SieveRingCache};

/// Default byte budget for the global content-addressed audit cache (32 MiB).
pub const AUDIT_CACHE_BUDGET_BYTES: usize = 32 * 1024 * 1024;

/// Compile-time engine fingerprint partitioning cached outcomes across feature sets and versions.
pub const ENGINE_FINGERPRINT: u64 = if cfg!(feature = "ast-gate") {
    0x4647_4155_4432_0001
} else {
    0x4647_4155_4432_0000
};

/// Content-addressed SIEVE ring cache storing immutable per-file [`FileAuditOutcome`] entries.
pub struct OidAuditCache {
    ring: SieveRingCache<(Oid, u64), Arc<FileAuditOutcome>>,
}

impl OidAuditCache {
    /// Creates an empty OID audit cache bounded by `max_bytes`.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            ring: SieveRingCache::new(max_bytes),
        }
    }

    /// Creates an OID audit cache configured with the standard 32 MiB budget.
    #[must_use]
    pub fn with_default_budget() -> Self {
        Self::new(AUDIT_CACHE_BUDGET_BYTES)
    }

    /// Evaluates `slices`, reusing cached per-file outcomes for matching `(blob_oid, ENGINE_FINGERPRINT)`
    /// keys and recomputing cross-file dependency cycles across the complete file set.
    ///
    /// # Errors
    ///
    /// Propagates [`fg_core::error::FractalError`] if auditing any uncached slice or cycle graph fails.
    pub fn audit_snapshot_slices(
        &self,
        slices: &[SnapshotFileSlice<'_>],
    ) -> FractalResult<SnapshotAuditBundle> {
        let mut slots: Vec<Option<FileAuditOutcome>> = vec![None; slices.len()];
        let mut misses: Vec<(usize, (Oid, u64))> = Vec::new();
        for (idx, slice) in slices.iter().enumerate() {
            let blob_oid = compute_object_oid(ObjectKind::Blob, slice.content);
            let cache_key = (blob_oid, ENGINE_FINGERPRINT);
            if let Some(cached) = self.ring.get_cloned(&cache_key) {
                if cached.file == slice.rel_path {
                    slots[idx] = Some((*cached).clone());
                    continue;
                }
            }
            misses.push((idx, cache_key));
        }

        if !misses.is_empty() {
            let workers = if misses.len() >= 4 {
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1)
                    .clamp(1, 8)
            } else {
                1
            };
            let computed = fg_pools::map_morsel_parallel(&misses, 2, workers, |&(idx, key)| {
                let mut single = audit_snapshot_slices(std::slice::from_ref(&slices[idx]))?;
                FractalResult::Ok((idx, key, single.file_outcomes.pop()))
            })
            .map_err(|msg| fg_core::error::FractalError::CorruptStore(msg.to_owned()))?;

            for entry in computed {
                let (idx, cache_key, maybe_outcome) = entry?;
                if let Some(outcome) = maybe_outcome {
                    let approx_bytes = estimate_outcome_bytes(&outcome);
                    let arc_outcome = Arc::new(outcome);
                    self.ring
                        .insert(cache_key, Arc::clone(&arc_outcome), approx_bytes);
                    slots[idx] = Some((*arc_outcome).clone());
                }
            }
        }

        let file_outcomes: Vec<FileAuditOutcome> = slots.into_iter().flatten().collect();

        let import_map = group_cross_language_imports(&file_outcomes);
        let import_pairs: Vec<(&str, &[String])> = import_map.into_iter().collect();
        let cross_file_findings = analyze_dependency_cycles(&import_pairs)?;

        Ok(SnapshotAuditBundle {
            file_outcomes,
            cross_file_findings,
        })
    }

    /// Returns a snapshot of entry count, byte usage, hit/miss, and eviction counters.
    #[must_use]
    pub fn stats(&self) -> SieveCacheStats {
        self.ring.stats()
    }

    /// Clears all cached per-file audit outcomes.
    pub fn clear(&self) {
        self.ring.clear();
    }
}

/// Returns the process-wide 32 MiB content-addressed snapshot audit cache.
#[must_use]
pub fn global_audit_cache() -> &'static OidAuditCache {
    static GLOBAL_CACHE: OnceLock<OidAuditCache> = OnceLock::new();
    GLOBAL_CACHE.get_or_init(OidAuditCache::with_default_budget)
}

/// Evaluates `slices` using [`global_audit_cache`], preserving cross-file cycle detection.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError`] on audit or rule registry failures.
pub fn audit_snapshot_slices_cached(
    slices: &[SnapshotFileSlice<'_>],
) -> FractalResult<SnapshotAuditBundle> {
    global_audit_cache().audit_snapshot_slices(slices)
}

fn estimate_outcome_bytes(outcome: &FileAuditOutcome) -> usize {
    let mut total = std::mem::size_of::<FileAuditOutcome>()
        + outcome.file.len()
        + outcome.function_complexities.len() * std::mem::size_of::<f64>();
    for import_path in &outcome.internal_imports {
        total += import_path.len() + std::mem::size_of::<String>();
    }
    for pkg in &outcome.external_packages {
        total += pkg.len() + std::mem::size_of::<String>();
    }
    for finding in &outcome.findings {
        total += std::mem::size_of::<fg_gate::audit_engine::AuditFinding>()
            + finding.rule_id.len()
            + finding.analyzer.len()
            + finding.file.len()
            + finding.message.len();
    }
    total.max(64)
}
