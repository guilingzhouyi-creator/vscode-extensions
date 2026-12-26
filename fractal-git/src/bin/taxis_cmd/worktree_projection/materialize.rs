//! Module: taxis_cmd::worktree_projection::materialize — Worktree Projection Disk Materializer
//! File Path: src/bin/taxis_cmd/worktree_projection/materialize.rs
//! Architecture Role: Executes quota-verified ODB and CoW/Sparse workspace plans onto disk with
//!   bounded parallelism and read-only ghost hardening outside writable scope.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::constants::runtime::WORKER_ODB_CACHE_BYTES;
use fg_core::models::Oid;
use fg_native::WorktreeMode;
use fg_storage::{MaterializeTargetKind, MaterializedBlobPool};
use fractal_git::constants::cli::CliTag;

use super::super::common::reject;
use super::{MaterializationPlan, OdbPlanEntry};

const PARALLEL_MATERIALIZE_THRESHOLD: usize = 128;
const MAX_MATERIALIZE_WORKERS: usize = 4;

/// Opens the configured L1 same-volume SIEVE CAS pool for `common_dir`.
#[must_use]
pub fn open_materialized_pool_for_repo(common_dir: &Path) -> MaterializedBlobPool {
    let resolved_common = super::super::repo_view_locate::resolve_common_dir(common_dir);
    let target = super::super::config::ConfigTarget::RepoDir(&resolved_common);
    let cache_dir = fg_index::config::ConfigKey::parse("core.materializedcachedir")
        .ok()
        .and_then(|key| {
            super::super::config::read_repo_value(target, &key)
                .ok()
                .flatten()
        })
        .map(|raw| raw.trim().to_owned())
        .filter(|raw| !raw.is_empty())
        .map_or_else(
            || resolved_common.join(fg_storage::materialized_cache::CACHE_SUBDIR),
            PathBuf::from,
        );
    let max_bytes = fg_index::config::ConfigKey::parse("core.materializedcachemaxmb")
        .ok()
        .and_then(|key| {
            super::super::config::read_repo_value(target, &key)
                .ok()
                .flatten()
        })
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map_or(fg_storage::DEFAULT_MATERIALIZED_CACHE_BYTES, |mb| {
            mb.saturating_mul(1024 * 1024)
        });
    MaterializedBlobPool::open(cache_dir, max_bytes)
}

/// Shared repository context for physical materialization of a preflight plan.
pub struct MaterializeContext<'a> {
    /// Repository common `.taxis` directory owning objects and cache pool.
    pub common_dir: &'a Path,
    /// Source working tree root for workspace-backed materialization.
    pub work_root: &'a Path,
    /// Target worktree directory receiving materialized files.
    pub destination: &'a Path,
    /// Active worktree materialization strategy.
    pub mode: WorktreeMode,
    /// Optional shared ODB router avoiding per-worker initialization overhead.
    pub odb: Option<&'a fg_storage::OdbRouter>,
}

fn collect_plan_touched_paths(
    ctx: &MaterializeContext<'_>,
    plan: &MaterializationPlan,
) -> Option<Vec<String>> {
    match plan {
        MaterializationPlan::Virtual => None,
        MaterializationPlan::Odb(entries) if entries.is_empty() => None,
        MaterializationPlan::Odb(entries) => {
            Some(entries.iter().map(|entry| entry.rel_path.clone()).collect())
        }
        MaterializationPlan::Workspace(entries)
            if entries.is_empty()
                || ctx.mode == WorktreeMode::Virtual
                || !ctx.work_root.exists() =>
        {
            None
        }
        MaterializationPlan::Workspace(entries) => {
            Some(entries.iter().map(|entry| entry.rel_path.clone()).collect())
        }
    }
}

/// Materializes an already quota-admitted preflight plan inside `ctx.destination`.
pub fn execute_preflight_plan(ctx: &MaterializeContext<'_>, plan: &MaterializationPlan) -> usize {
    let Some(touched_paths) = collect_plan_touched_paths(ctx, plan) else {
        return 0;
    };
    super::super::pipeline_hooks::dispatch_lifecycle_phase(
        ctx.common_dir,
        ctx.work_root,
        fg_core::models::HookPhase::PreWorktreeProject,
        "HEAD",
        &touched_paths,
        false,
    );
    let mut created_parents: HashSet<PathBuf> = HashSet::new();
    let materialized = match plan {
        MaterializationPlan::Virtual => 0,
        MaterializationPlan::Odb(entries) => {
            let mut prepared = Vec::with_capacity(entries.len());
            for entry in entries {
                let dst = resolve_safe_dest(ctx.destination, &entry.rel_path);
                let _ = ensure_parent_dir(&dst, &mut created_parents);
                prepared.push((entry, dst));
            }
            materialize_odb_entries(ctx, &prepared)
        }
        MaterializationPlan::Workspace(entries) => {
            let mut pairs = Vec::with_capacity(entries.len());
            for entry in entries {
                let src = resolve_safe_dest(ctx.work_root, &entry.rel_path);
                let dst = resolve_safe_dest(ctx.destination, &entry.rel_path);
                if ensure_parent_dir(&dst, &mut created_parents).is_ok() {
                    pairs.push((src, dst, entry.in_scope));
                }
            }
            materialize_workspace_pairs(&pairs)
        }
    };
    super::super::pipeline_hooks::dispatch_lifecycle_phase(
        ctx.common_dir,
        ctx.work_root,
        fg_core::models::HookPhase::PostWorktreeProject,
        "HEAD",
        &touched_paths,
        false,
    );
    materialized
}

fn resolve_safe_dest(root: &Path, rel_path: &str) -> PathBuf {
    fg_core::safe_join(root, rel_path).unwrap_or_else(|err| reject(CliTag::ERROR, err.to_string()))
}

fn ensure_parent_dir(
    dst_file: &Path,
    created_parents: &mut HashSet<PathBuf>,
) -> std::io::Result<()> {
    if let Some(parent) = dst_file.parent() {
        if !parent.as_os_str().is_empty() && created_parents.insert(parent.to_path_buf()) {
            std::fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

fn materialize_worker_count(item_count: usize) -> usize {
    if item_count < PARALLEL_MATERIALIZE_THRESHOLD {
        return 1;
    }
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, MAX_MATERIALIZE_WORKERS)
}

fn write_odb_plan_item(
    odb: &fg_storage::OdbRouter,
    pool_ctx: (&MaterializedBlobPool, bool),
    oid: &Oid,
    target: (&Path, bool),
    populated: &mut Vec<(Oid, u64)>,
) -> bool {
    let (pool, same_vol) = pool_ctx;
    let (dst, in_scope) = target;
    let target_kind = if in_scope {
        MaterializeTargetKind::WritableInScope
    } else {
        MaterializeTargetKind::ReadOnlyGhost
    };
    if pool
        .materialize_if_present_on_volume(oid, dst, target_kind, same_vol)
        .is_some()
    {
        return true;
    }
    let Ok((kind, payload)) = odb.read_shared_required(oid) else {
        return false;
    };
    if kind != fg_core::models::ObjectKind::Blob {
        return false;
    }
    match pool.populate_and_materialize(oid, payload.as_ref(), dst, target_kind) {
        Ok((_, true)) => {
            populated.push((*oid, payload.len() as u64));
            true
        }
        Ok((_, false)) => true,
        Err(_) => false,
    }
}

fn materialize_odb_entries(
    ctx: &MaterializeContext<'_>,
    prepared: &[(&OdbPlanEntry, PathBuf)],
) -> usize {
    let fallback_odb;
    let odb = match ctx.odb {
        Some(shared) => shared,
        None => {
            let objects_dir = ctx.common_dir.join("objects");
            let Ok(opened) =
                fg_storage::OdbRouter::with_cache_budget(&objects_dir, WORKER_ODB_CACHE_BYTES)
            else {
                return 0;
            };
            fallback_odb = opened;
            &fallback_odb
        }
    };

    let pool = open_materialized_pool_for_repo(ctx.common_dir);
    let same_vol = pool.is_same_volume_as(ctx.destination);
    let workers = materialize_worker_count(prepared.len());
    if workers <= 1 {
        let mut materialized = 0usize;
        let mut populated = Vec::new();
        for (entry, dst) in prepared {
            if write_odb_plan_item(
                odb,
                (&pool, same_vol),
                &entry.oid,
                (dst, entry.in_scope),
                &mut populated,
            ) {
                materialized += 1;
            }
        }
        let _ = pool.commit_ring_batch(&populated);
        return materialized;
    }

    let chunk_size = prepared.len().div_ceil(workers);
    let total = std::sync::atomic::AtomicUsize::new(0);
    let all_populated = parking_lot::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for chunk in prepared.chunks(chunk_size) {
            let total_ref = &total;
            let pool_ref = &pool;
            let pop_ref = &all_populated;
            scope.spawn(move || {
                materialize_odb_chunk(chunk, odb, (pool_ref, same_vol), total_ref, pop_ref);
            });
        }
    });
    let populated_batch = all_populated.into_inner();
    let _ = pool.commit_ring_batch(&populated_batch);
    total.load(std::sync::atomic::Ordering::Relaxed)
}

fn materialize_odb_chunk(
    chunk: &[(&OdbPlanEntry, PathBuf)],
    odb: &fg_storage::OdbRouter,
    pool_ctx: (&MaterializedBlobPool, bool),
    total: &std::sync::atomic::AtomicUsize,
    all_populated: &parking_lot::Mutex<Vec<(Oid, u64)>>,
) {
    let mut local_count = 0usize;
    let mut local_pop = Vec::new();
    for (entry, dst) in chunk {
        if write_odb_plan_item(
            odb,
            pool_ctx,
            &entry.oid,
            (dst, entry.in_scope),
            &mut local_pop,
        ) {
            local_count += 1;
        }
    }
    total.fetch_add(local_count, std::sync::atomic::Ordering::Relaxed);
    if !local_pop.is_empty() {
        all_populated.lock().extend(local_pop);
    }
}

fn clone_workspace_plan_item(src: &Path, dst: &Path, in_scope: bool) -> bool {
    if in_scope {
        return fg_storage::clone_file_writable_in_prepared_dir(src, dst).is_ok();
    }
    let Ok(kind) = fg_storage::reflink::clone_file_cow_in_prepared_dir(src, dst) else {
        return false;
    };
    if kind != fg_storage::ReflinkKind::GhostHardlink {
        let _ = fg_storage::reflink::set_readonly(dst, true);
    }
    true
}

fn materialize_workspace_pairs(pairs: &[(PathBuf, PathBuf, bool)]) -> usize {
    let workers = materialize_worker_count(pairs.len());
    if workers <= 1 {
        return pairs
            .iter()
            .filter(|(src, dst, in_scope)| clone_workspace_plan_item(src, dst, *in_scope))
            .count();
    }

    let chunk_size = pairs.len().div_ceil(workers);
    let total = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for chunk in pairs.chunks(chunk_size) {
            let total_ref = &total;
            scope.spawn(move || {
                let local_count = chunk
                    .iter()
                    .filter(|(src, dst, in_scope)| clone_workspace_plan_item(src, dst, *in_scope))
                    .count();
                total_ref.fetch_add(local_count, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    total.load(std::sync::atomic::Ordering::Relaxed)
}
