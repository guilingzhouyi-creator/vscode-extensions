//! Module: taxis_cmd::worktree_projection::materialize — Worktree Projection Disk Materializer
//! File Path: src/bin/taxis_cmd/worktree_projection/materialize.rs
//! Architecture Role: Executes quota-verified ODB and CoW/Sparse workspace plans onto disk with
//!   bounded parallelism and read-only ghost hardening outside writable scope.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::models::Oid;
use fg_native::WorktreeMode;
use fractal_git::constants::cli::CliTag;

use super::super::common::reject;
use super::{MaterializationPlan, OdbPlanEntry};

const PARALLEL_MATERIALIZE_THRESHOLD: usize = 128;
const MAX_MATERIALIZE_WORKERS: usize = 4;
const WORKER_ODB_CACHE_BYTES: usize = 4 * 1024 * 1024;

/// Materializes an already quota-admitted preflight plan inside `destination`.
pub fn execute_preflight_plan(
    git_dir: &Path,
    work_root: &Path,
    destination: &Path,
    mode: WorktreeMode,
    plan: &MaterializationPlan,
) -> usize {
    let mut created_parents: HashSet<PathBuf> = HashSet::new();
    match plan {
        MaterializationPlan::Virtual => 0,
        MaterializationPlan::Odb(entries) => {
            if entries.is_empty() {
                return 0;
            }
            for entry in entries {
                let dst = resolve_safe_dest(destination, &entry.rel_path);
                let _ = ensure_parent_dir(&dst, &mut created_parents);
            }
            materialize_odb_entries(git_dir, destination, entries)
        }
        MaterializationPlan::Workspace(entries) => {
            if entries.is_empty() || mode == WorktreeMode::Virtual || !work_root.exists() {
                return 0;
            }
            let mut pairs = Vec::with_capacity(entries.len());
            for entry in entries {
                let src = resolve_safe_dest(work_root, &entry.rel_path);
                let dst = resolve_safe_dest(destination, &entry.rel_path);
                if ensure_parent_dir(&dst, &mut created_parents).is_ok() {
                    pairs.push((src, dst, entry.in_scope));
                }
            }
            materialize_workspace_pairs(&pairs)
        }
    }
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

fn write_odb_plan_item(odb: &fg_storage::OdbRouter, oid: &Oid, target: (&Path, bool)) -> bool {
    let (dst, in_scope) = target;
    let Ok(fetched) = odb.read_required(oid) else {
        return false;
    };
    if fetched.kind != fg_core::models::ObjectKind::Blob {
        return false;
    }
    if std::fs::write(dst, &fetched.payload).is_err() {
        return false;
    }
    if !in_scope {
        let _ = fg_storage::reflink::set_readonly(dst, true);
    }
    true
}

fn materialize_odb_entries(git_dir: &Path, destination: &Path, entries: &[OdbPlanEntry]) -> usize {
    let workers = materialize_worker_count(entries.len());
    if workers <= 1 {
        let objects_dir = git_dir.join("objects");
        let Ok(odb) =
            fg_storage::OdbRouter::with_cache_budget(&objects_dir, WORKER_ODB_CACHE_BYTES)
        else {
            return 0;
        };
        let mut materialized = 0usize;
        for entry in entries {
            let dst = resolve_safe_dest(destination, &entry.rel_path);
            if write_odb_plan_item(&odb, &entry.oid, (&dst, entry.in_scope)) {
                materialized += 1;
            }
        }
        return materialized;
    }

    let objects_dir = git_dir.join("objects");
    let chunk_size = entries.len().div_ceil(workers);
    let total = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for chunk in entries.chunks(chunk_size) {
            let objects_ref = &objects_dir;
            let total_ref = &total;
            scope.spawn(move || {
                let Ok(odb) =
                    fg_storage::OdbRouter::with_cache_budget(objects_ref, WORKER_ODB_CACHE_BYTES)
                else {
                    return;
                };
                let mut local_count = 0usize;
                for entry in chunk {
                    let dst = resolve_safe_dest(destination, &entry.rel_path);
                    if write_odb_plan_item(&odb, &entry.oid, (&dst, entry.in_scope)) {
                        local_count += 1;
                    }
                }
                total_ref.fetch_add(local_count, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    total.load(std::sync::atomic::Ordering::Relaxed)
}

fn clone_workspace_plan_item(src: &Path, dst: &Path, in_scope: bool) -> bool {
    let Ok(kind) = fg_storage::reflink::clone_file_cow_in_prepared_dir(src, dst) else {
        return false;
    };
    if !in_scope {
        if kind != fg_storage::ReflinkKind::GhostHardlink {
            let _ = fg_storage::reflink::set_readonly(dst, true);
        }
        return true;
    }
    if kind == fg_storage::ReflinkKind::GhostHardlink {
        let _ = std::fs::remove_file(dst);
        if std::fs::copy(src, dst).is_err() {
            return false;
        }
        let _ = fg_storage::reflink::set_readonly(dst, false);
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
