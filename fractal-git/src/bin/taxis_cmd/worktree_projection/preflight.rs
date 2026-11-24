//! Module: taxis_cmd::worktree_projection::preflight — Full-Tree & Workspace Inventory Collectors
//! File Path: src/bin/taxis_cmd/worktree_projection/preflight.rs
//! Architecture Role: Collects exact zero-truncation projection plans from ODB trees or the trunk
//!   index before checking tier/global quota limits.

use std::path::Path;

use fg_core::models::{FileTaxonomyPolicy, ProjectionTier, ResolvedFilePolicy};
use fg_native::{RepoDocument, WorktreeMode};
use fg_topology::ScopeProjection;

use super::super::common::CliContext;
use super::{MaterializationPlan, OdbPlanEntry, WorkspacePlanEntry};

pub(super) type PreflightTuple = (usize, f64, usize, usize, usize, u64, MaterializationPlan);

pub(super) fn collect_odb_preflight(
    git_dir: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    tier: ProjectionTier,
    target: &str,
    taxonomy: &FileTaxonomyPolicy,
) -> Result<Option<PreflightTuple>, String> {
    let dummy_ctx = CliContext {
        git_dir: git_dir.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let Ok(view) = super::super::repo_view::RepoView::open(&dummy_ctx) else {
        return Ok(None);
    };
    let Ok((_, tree_oid)) = view.resolve_tree(target) else {
        return Ok(None);
    };
    let visit_dir = |dir: &str| {
        mode != WorktreeMode::Sparse || projection.is_full || projection.intersects_path(dir)
    };
    let mut tree_files = Vec::new();
    if super::super::tree_view::flatten_tree_pruned_by(
        &view,
        &tree_oid,
        "",
        &visit_dir,
        &mut tree_files,
    )
    .is_err()
    {
        return Ok(None);
    }

    let mut odb_entries = Vec::with_capacity(tree_files.len());
    let mut writable = 0usize;
    let mut weighted_writable = 0.0f64;
    let mut sparse_shared = 0usize;
    let mut cow_shared = 0usize;
    let mut mat_files = 0usize;
    let mut mat_bytes = 0u64;

    for (rel_path, entry) in tree_files {
        let policy = taxonomy.classify_path(&rel_path, false);
        let in_scope = projection.contains_path(&rel_path);
        let eligible_writable =
            in_scope && (tier == ProjectionTier::SystemTrunk || policy.allow_in_agent_projection);
        let is_root_file = !rel_path.contains('/') && !rel_path.contains('\\');
        let include = match mode {
            WorktreeMode::Virtual => false,
            WorktreeMode::Sparse => eligible_writable || (!in_scope && is_root_file),
            WorktreeMode::Cow | WorktreeMode::Full => true,
        };
        if eligible_writable {
            writable += 1;
            weighted_writable += policy_weight(policy);
        } else if include && !in_scope {
            if mode == WorktreeMode::Sparse {
                sparse_shared += 1;
            } else {
                cow_shared += 1;
            }
        }
        if include {
            let blob_len = view
                .object(&entry.oid)
                .map_or(0u64, |object| object.payload.len() as u64);
            mat_files += 1;
            mat_bytes = mat_bytes.saturating_add(blob_len);
            odb_entries.push(OdbPlanEntry {
                oid: entry.oid,
                rel_path,
                in_scope,
            });
        }
    }

    let plan = if mode == WorktreeMode::Virtual {
        MaterializationPlan::Virtual
    } else {
        MaterializationPlan::Odb(odb_entries)
    };
    Ok(Some((
        writable,
        weighted_writable,
        sparse_shared,
        cow_shared,
        mat_files,
        mat_bytes,
        plan,
    )))
}

pub(super) fn collect_workspace_preflight(
    git_dir: &Path,
    work_root: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    tier: ProjectionTier,
    taxonomy: &FileTaxonomyPolicy,
) -> PreflightTuple {
    let mut ws_entries = Vec::new();
    let mut writable = 0usize;
    let mut weighted_writable = 0.0f64;
    let mut sparse_shared = 0usize;
    let mut cow_shared = 0usize;
    let mut mat_files = 0usize;
    let mut mat_bytes = 0u64;

    let common_dir = super::super::repo_view_locate::resolve_common_dir(git_dir);
    let container_path = fg_native::container_path(&common_dir);
    if let Ok(indx) = RepoDocument::load_indx_section(&container_path) {
        let mut prev_path: Option<&str> = None;
        for entry in indx.entries() {
            if prev_path == Some(entry.path.as_str()) {
                continue;
            }
            prev_path = Some(entry.path.as_str());
            let policy = taxonomy.classify_path(&entry.path, false);
            let in_scope = projection.contains_path(&entry.path);
            let eligible_writable = in_scope
                && (tier == ProjectionTier::SystemTrunk || policy.allow_in_agent_projection);
            let is_root_file = !entry.path.contains('/') && !entry.path.contains('\\');
            let include = match mode {
                WorktreeMode::Virtual => false,
                WorktreeMode::Sparse => eligible_writable || (!in_scope && is_root_file),
                WorktreeMode::Cow | WorktreeMode::Full => true,
            };
            if eligible_writable {
                writable += 1;
                weighted_writable += policy_weight(policy);
            } else if include && !in_scope {
                if mode == WorktreeMode::Sparse {
                    sparse_shared += 1;
                } else {
                    cow_shared += 1;
                }
            }
            if include {
                let file_len =
                    std::fs::metadata(work_root.join(&entry.path)).map_or(0u64, |meta| meta.len());
                mat_files += 1;
                mat_bytes = mat_bytes.saturating_add(file_len);
                ws_entries.push(WorkspacePlanEntry {
                    rel_path: entry.path.clone(),
                    in_scope,
                });
            }
        }
    }

    let plan = if mode == WorktreeMode::Virtual {
        MaterializationPlan::Virtual
    } else {
        MaterializationPlan::Workspace(ws_entries)
    };
    (
        writable,
        weighted_writable,
        sparse_shared,
        cow_shared,
        mat_files,
        mat_bytes,
        plan,
    )
}

#[inline]
fn policy_weight(policy: ResolvedFilePolicy) -> f64 {
    f64::from(policy.projection_weight_bps) / 10_000.0
}
