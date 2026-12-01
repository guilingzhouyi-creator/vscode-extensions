//! Module: taxis_cmd::worktree_projection::slot_pool — Warm Slot Ring Configuration & Claiming
//! File Path: src/bin/taxis_cmd/worktree_projection/slot_pool.rs
//! Architecture Role: Configures L2 [`fg_storage::WarmSlotRing`], derives linked manifests from
//!   `projections/<wt_id>/index.txi`, and serves ODB projections from claimed warm slots.

use std::path::Path;

use fg_core::constants::runtime::WORKER_ODB_CACHE_BYTES;
use fg_core::models::Oid;
use fg_native::{WorktreeMode, WorktreeRecord};
use fg_storage::{
    reslice_slot_incremental, OdbRouter, ResliceStats, ResliceTargetEntry, SlotManifestEntry,
    WarmSlotRing, DEFAULT_MAX_WARM_SLOTS,
};
use fg_topology::ScopeProjection;

use super::super::native_index::StagingIndex;
use super::super::repo_view_locate::resolve_common_dir;
use super::linked::worktree_metadata_id;
use super::{open_materialized_pool_for_repo, MaterializationPlan, MaterializeContext};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Opens the repository's L2 [`WarmSlotRing`] honoring optional `core.warmSlotCount`.
#[must_use]
pub fn open_warm_slot_ring_for_repo(common_dir: &Path) -> WarmSlotRing {
    let resolved_common = resolve_common_dir(common_dir);
    let target = super::super::config::ConfigTarget::RepoDir(&resolved_common);
    let max_slots = fg_index::config::ConfigKey::parse("core.warmslotcount")
        .ok()
        .and_then(|key| {
            super::super::config::read_repo_value(target, &key)
                .ok()
                .flatten()
        })
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .unwrap_or(DEFAULT_MAX_WARM_SLOTS);
    WarmSlotRing::open(
        resolved_common.join(fg_storage::warm_slot_ring::WARM_SLOTS_SUBDIR),
        max_slots,
    )
}

/// Returns whether `core.worktreeRecycleOnRemove` is explicitly enabled in repo config.
#[must_use]
pub fn is_auto_recycle_enabled(common_dir: &Path) -> bool {
    let resolved_common = resolve_common_dir(common_dir);
    fg_index::config::ConfigKey::parse("core.worktreerecycleonremove")
        .ok()
        .and_then(|key| {
            super::super::config::read_repo_value(
                super::super::config::ConfigTarget::RepoDir(&resolved_common),
                &key,
            )
            .ok()
            .flatten()
        })
        .is_some_and(|raw| {
            matches!(
                raw.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on"
            )
        })
}

/// Computes a deterministic hash identifying a projection scope shape.
#[must_use]
pub fn compute_scope_hash(projection: &ScopeProjection) -> u64 {
    let mut hash = FNV_OFFSET ^ u64::from(projection.is_full);
    let mut scopes = projection.scopes.clone();
    scopes.sort();
    for scope in &scopes {
        hash_str(&mut hash, scope);
        hash ^= 0xff;
    }
    let mut excludes = projection.exclude_patterns.clone();
    excludes.sort();
    for excl in &excludes {
        hash_str(&mut hash, excl);
        hash ^= 0xfe;
    }
    hash
}

fn hash_str(hash: &mut u64, text: &str) {
    for &byte in text.as_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

/// Builds a [`ScopeProjection`] from a stored [`WorktreeRecord`].
#[must_use]
pub(super) fn build_projection_from_record(record: &WorktreeRecord) -> ScopeProjection {
    let proj = if record.is_full {
        ScopeProjection::full()
    } else {
        ScopeProjection::scoped(record.scopes.clone())
    };
    proj.with_excludes(record.exclude_patterns.clone())
}

/// Builds a sorted [`SlotManifestEntry`] list and base commit OID from a linked worktree.
#[must_use]
pub fn build_manifest_from_linked_worktree(
    common_dir: &Path,
    record: &WorktreeRecord,
) -> (Vec<SlotManifestEntry>, Oid) {
    let resolved_common = resolve_common_dir(common_dir);
    let wt_id = worktree_metadata_id(&record.path);
    let wt_git_dir = resolved_common.join("projections").join(wt_id);
    let projection = build_projection_from_record(record);
    let base_commit_oid = fg_topology::DiskRefStore::new(&wt_git_dir)
        .head()
        .ok()
        .and_then(|head| match head {
            fg_topology::HeadState::Symbolic {
                target: Some(oid), ..
            }
            | fg_topology::HeadState::Detached(oid) => Some(oid),
            _ => None,
        })
        .unwrap_or(Oid::ZERO);

    let Ok(Some(staging)) = StagingIndex::load(&wt_git_dir) else {
        return (Vec::new(), base_commit_oid);
    };
    let mut manifest = Vec::with_capacity(staging.entries().len());
    for entry in staging.entries() {
        let in_scope = projection.is_full || projection.contains_path(&entry.path);
        manifest.push(SlotManifestEntry {
            rel_path: entry.path.clone(),
            oid: entry.oid,
            mode: entry.mode,
            size: entry.size,
            in_scope,
        });
    }
    manifest.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));
    (manifest, base_commit_oid)
}

/// Attempts to materialize a new ODB projection by claiming and incrementally reslicing a warm slot.
pub fn try_materialize_via_warm_slot(
    ctx: &MaterializeContext<'_>,
    plan: &MaterializationPlan,
    target_tree_oid: Oid,
    projection: &ScopeProjection,
) -> Option<ResliceStats> {
    let MaterializationPlan::Odb(plan_entries) = plan else {
        return None;
    };
    if ctx.mode == WorktreeMode::Virtual || plan_entries.is_empty() {
        return None;
    }

    let mut targets: Vec<ResliceTargetEntry> = plan_entries
        .iter()
        .map(|entry| ResliceTargetEntry {
            rel_path: entry.rel_path.clone(),
            oid: entry.oid,
            mode: entry.mode,
            size: 0,
            in_scope: entry.in_scope,
        })
        .collect();
    targets.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));
    let overlap_probe: Vec<(String, Oid, bool)> = targets
        .iter()
        .map(|entry| (entry.rel_path.clone(), entry.oid, entry.in_scope))
        .collect();

    let scope_hash = compute_scope_hash(projection);
    let ring = open_warm_slot_ring_for_repo(ctx.common_dir);
    let claimed = ring
        .claim_best_slot(ctx.destination, target_tree_oid, scope_hash, &overlap_probe)
        .ok()
        .flatten()?;

    let fallback_odb;
    let odb = match ctx.odb {
        Some(shared) => shared,
        None => {
            let objects_dir = resolve_common_dir(ctx.common_dir).join("objects");
            fallback_odb =
                OdbRouter::with_cache_budget(&objects_dir, WORKER_ODB_CACHE_BYTES).ok()?;
            &fallback_odb
        }
    };
    let pool = open_materialized_pool_for_repo(ctx.common_dir);
    reslice_slot_incremental(
        ctx.destination,
        &claimed.record.manifest,
        &targets,
        odb,
        &pool,
    )
    .ok()
}
