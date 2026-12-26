//! Module: taxis_cmd::worktree_projection::reslice_state — Post-Reslice Metadata Reconciliation
//! File Path: src/bin/taxis_cmd/worktree_projection/reslice_state.rs
//! Architecture Role: Builds target reslice manifests from ODB plans or commit trees and commits
//!   linked `HEAD`, `index.txi`, and container `WKTR` updates after incremental worktree reslicing.

use std::path::Path;

use fg_core::models::{Oid, ProjectionTier};
use fg_native::{MutationOutcome, WorktreeMode, WorktreeRecord};
use fg_storage::ResliceTargetEntry;
use fg_topology::{FractalRef, ScopeProjection};

use super::super::common::{fail_io, CliContext};
use super::super::container_transaction::{record_op_in_txn, run_container_txn};
use super::super::native_index::StagingIndex;
use super::super::repo_view::RepoView;
use super::super::repo_view_locate::resolve_common_dir;
use super::linked::worktree_metadata_id;
use super::{MaterializationPlan, ProjectionPreflightPlan};

pub(super) fn resolve_tier_for_record(
    record: &WorktreeRecord,
    proj: &ScopeProjection,
) -> ProjectionTier {
    if let Some(ref raw_ref) = record.fractal_ref {
        if let Some(parsed) = FractalRef::from_git_ref(raw_ref) {
            return super::resolve_projection_tier(Some(&parsed), proj.is_full);
        }
    }
    record.projection_tier.unwrap_or(if proj.is_full {
        ProjectionTier::SystemTrunk
    } else {
        ProjectionTier::SubAgent
    })
}

pub(super) fn build_reslice_targets(
    common_dir: &Path,
    view_opt: Option<&RepoView>,
    plan: &MaterializationPlan,
    projection: &ScopeProjection,
    base_commit: Option<Oid>,
) -> Vec<ResliceTargetEntry> {
    if let MaterializationPlan::Odb(entries) = plan {
        let mut out: Vec<ResliceTargetEntry> = entries
            .iter()
            .map(|entry| ResliceTargetEntry {
                rel_path: entry.rel_path.clone(),
                oid: entry.oid,
                mode: entry.mode,
                size: 0,
                in_scope: entry.in_scope,
            })
            .collect();
        out.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));
        return out;
    }
    let Some(commit_oid) = base_commit else {
        return Vec::new();
    };
    let fallback;
    let view = match view_opt {
        Some(existing) => existing,
        None => {
            let dummy = CliContext {
                git_dir: common_dir.to_path_buf(),
                json_mode: false,
                args: Vec::new(),
            };
            fallback = RepoView::open(&dummy).ok();
            let Some(ref opened) = fallback else {
                return Vec::new();
            };
            opened
        }
    };
    let Ok(tree) = super::super::tree_view::flatten_commit_tree(view, &commit_oid) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(tree.len());
    for (rel_path, te) in tree {
        out.push(ResliceTargetEntry {
            in_scope: projection.is_full || projection.contains_path(&rel_path),
            rel_path,
            oid: te.oid,
            mode: te.mode,
            size: 0,
        });
    }
    out
}

pub(super) fn refresh_linked_metadata_after_reslice(
    common_dir: &Path,
    wt_rel_path: &str,
    spec: (&Path, &ScopeProjection, WorktreeMode, &[ResliceTargetEntry]),
    base_commit: Option<Oid>,
) {
    let (disk_path, projection, mode, targets) = spec;
    let wt_id = worktree_metadata_id(wt_rel_path);
    let wt_git_dir = resolve_common_dir(common_dir)
        .join("projections")
        .join(wt_id);
    if !wt_git_dir.is_dir() {
        return;
    }
    if let Some(commit_oid) = base_commit {
        let head_path = wt_git_dir.join("HEAD");
        if head_path.is_file() {
            let current = std::fs::read_to_string(&head_path).unwrap_or_default();
            if !current.trim_start().starts_with("ref:") {
                let _ = fg_core::write_file_atomic(
                    &head_path,
                    format!("{}\n", commit_oid.to_hex()).as_bytes(),
                    false,
                );
            }
        }
    }
    let mut entries = Vec::with_capacity(targets.len());
    for target in targets {
        let skip_worktree = !(projection.is_full || target.in_scope);
        let stat = if !skip_worktree && mode != WorktreeMode::Virtual {
            fg_core::safe_join(disk_path, &target.rel_path)
                .ok()
                .filter(|full| full.is_file())
                .map_or_else(fg_index::entry::EntryStat::default, |full| {
                    super::super::checkout::worktree_stat(&full, 0)
                })
        } else {
            fg_index::entry::EntryStat::default()
        };
        entries.push(fg_index::IndexEntry {
            path: target.rel_path.clone(),
            mode: target.mode,
            oid: target.oid,
            stage: fg_core::models::IndexStage::Normal,
            size: stat.size,
            mtime_seconds: stat.mtime_seconds,
            mtime_nanos: stat.mtime_nanos,
            ctime_seconds: stat.ctime_seconds,
            ctime_nanos: stat.ctime_nanos,
            dev: stat.dev,
            ino: stat.ino,
            assume_valid: false,
            skip_worktree,
            intent_to_add: false,
        });
    }
    if let Err(err) = StagingIndex::save_atomic(&wt_git_dir, &entries) {
        fail_io("persist linked index.txi after reslice", err);
    }
}

pub(super) fn update_wktr_after_reslice(
    common_dir: &Path,
    wt_rel_path: &str,
    next: (&ScopeProjection, WorktreeMode, &ProjectionPreflightPlan),
) {
    let (projection, mode, preflight) = next;
    let container_path = fg_native::container_path(common_dir);
    let desc = format!("worktree reslice {wt_rel_path}");
    if let Err(err) = run_container_txn(common_dir, |txn| {
        let Some(mut updated_rec) = txn.wktr()?.get(wt_rel_path).cloned() else {
            return Ok(MutationOutcome::Commit(Err(format!(
                "worktree '{wt_rel_path}' missing in WKTR"
            ))));
        };
        updated_rec.is_full = projection.is_full;
        updated_rec.scopes = projection.scopes.clone();
        updated_rec.exclude_patterns = projection.exclude_patterns.clone();
        updated_rec.mode = mode;
        updated_rec.projection_tier = Some(preflight.tier);
        updated_rec.writable_file_count = preflight.writable_file_count;
        updated_rec.materialized_file_count = preflight.materialized_file_count;
        updated_rec.materialized_bytes = preflight.materialized_bytes;
        txn.wktr_mut()?.upsert(updated_rec)?;
        let _ = record_op_in_txn(txn, Oid::ZERO, "operator", "worktree reslice", desc.clone());
        Ok(MutationOutcome::Commit(Ok(())))
    }) {
        fail_io(
            format!("update container '{}'", container_path.display()),
            err,
        );
    }
}
