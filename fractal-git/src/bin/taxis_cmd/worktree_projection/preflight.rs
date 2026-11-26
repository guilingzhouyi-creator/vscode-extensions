//! Module: taxis_cmd::worktree_projection::preflight — Full-Tree & Workspace Inventory Collectors
//! File Path: src/bin/taxis_cmd/worktree_projection/preflight.rs
//! Architecture Role: Collects exact zero-truncation projection plans from ODB trees or the trunk
//!   index before checking tier/global quota limits.

use std::path::Path;

use fg_core::models::{
    CompiledTaxonomyIndex, FileTaxonomyPolicy, Oid, ProjectionTier, ProjectionTreatment,
    ResolvedFilePolicy,
};
use fg_native::{RepoDocument, WorktreeMode};
use fg_topology::ScopeProjection;

use super::super::common::CliContext;
use super::super::repo_view::RepoView;
use super::{MaterializationPlan, OdbPlanEntry, WorkspacePlanEntry};

pub(super) struct PreflightInventory {
    pub(super) writable_count: usize,
    pub(super) weighted_writable: f64,
    pub(super) sparse_root_shared: usize,
    pub(super) cow_shared: usize,
    pub(super) materialized_count: usize,
    pub(super) materialized_bytes: u64,
    pub(super) resolved_base_commit: Option<Oid>,
    pub(super) plan: MaterializationPlan,
}

pub(super) struct OdbPreflightQuery<'a> {
    pub(super) common_dir: &'a Path,
    pub(super) repo_view: Option<&'a RepoView>,
    pub(super) projection: &'a ScopeProjection,
    pub(super) mode: WorktreeMode,
    pub(super) tier: ProjectionTier,
    pub(super) target: &'a str,
    pub(super) taxonomy: &'a FileTaxonomyPolicy,
}

pub(super) struct WorkspacePreflightQuery<'a> {
    pub(super) common_dir: &'a Path,
    pub(super) work_root: &'a Path,
    pub(super) repo_view: Option<&'a RepoView>,
    pub(super) projection: &'a ScopeProjection,
    pub(super) mode: WorktreeMode,
    pub(super) tier: ProjectionTier,
    pub(super) taxonomy: &'a FileTaxonomyPolicy,
}

#[derive(Default)]
struct WorkspaceAccumulator {
    ws_entries: Vec<WorkspacePlanEntry>,
    writable: usize,
    weighted_writable: f64,
    sparse_shared: usize,
    cow_shared: usize,
    mat_files: usize,
    mat_bytes: u64,
}

pub(super) fn collect_odb_preflight(
    query: &OdbPreflightQuery<'_>,
) -> Result<Option<PreflightInventory>, String> {
    let fallback_view;
    let view = match query.repo_view {
        Some(existing) => existing,
        None => {
            let dummy_ctx = CliContext {
                git_dir: query.common_dir.to_path_buf(),
                json_mode: false,
                args: Vec::new(),
            };
            let Ok(opened) = RepoView::open(&dummy_ctx) else {
                return Ok(None);
            };
            fallback_view = opened;
            &fallback_view
        }
    };
    let Ok((resolved_commit, tree_oid)) = view.resolve_commit_and_tree(query.target) else {
        return Ok(None);
    };
    let prune_tree = matches!(query.mode, WorktreeMode::Sparse | WorktreeMode::Virtual)
        && !query.projection.is_full;
    let visit_dir = |dir: &str| !prune_tree || query.projection.intersects_path(dir);
    let mut tree_files = Vec::new();
    if super::super::tree_view::flatten_tree_pruned_by(
        view,
        &tree_oid,
        "",
        &visit_dir,
        &mut tree_files,
    )
    .is_err()
    {
        return Ok(None);
    }

    let compiled_taxonomy = query.taxonomy.compile_index();
    let cap = if query.mode == WorktreeMode::Virtual {
        0
    } else {
        tree_files.len()
    };
    let mut odb_entries = Vec::with_capacity(cap);
    let mut writable = 0usize;
    let mut weighted_writable = 0.0f64;
    let mut sparse_shared = 0usize;
    let mut cow_shared = 0usize;
    let mut mat_files = 0usize;
    let mut mat_bytes = 0u64;

    for (rel_path, entry) in tree_files {
        let policy = compiled_taxonomy.classify_path(&rel_path, false);
        let in_scope = query.projection.contains_path(&rel_path);
        let is_trunk = query.tier == ProjectionTier::SystemTrunk;
        let is_virtual_only =
            !is_trunk && policy.projection_treatment == ProjectionTreatment::VirtualOnly;
        let is_excluded = !is_trunk && policy.projection_treatment == ProjectionTreatment::Excluded;
        let eligible_writable = in_scope
            && (is_trunk
                || (policy.allow_in_agent_projection
                    && policy.projection_treatment == ProjectionTreatment::Writable));
        let is_shared_ro = in_scope
            && !is_trunk
            && policy.projection_treatment == ProjectionTreatment::SharedReadOnly;
        let is_root_file = !rel_path.contains('/') && !rel_path.contains('\\');
        let include = if is_virtual_only || is_excluded {
            false
        } else {
            match query.mode {
                WorktreeMode::Virtual => false,
                WorktreeMode::Sparse => {
                    eligible_writable || is_shared_ro || (!in_scope && is_root_file)
                }
                WorktreeMode::Cow | WorktreeMode::Full => true,
            }
        };
        if eligible_writable {
            writable += 1;
            weighted_writable += policy_weight(policy);
        } else if include && (!in_scope || is_shared_ro) {
            if query.mode == WorktreeMode::Sparse {
                sparse_shared += 1;
            } else {
                cow_shared += 1;
            }
        }
        if include {
            let blob_len = view.object_size(&entry.oid).ok().flatten().unwrap_or(0u64);
            mat_files += 1;
            mat_bytes = mat_bytes.saturating_add(blob_len);
            odb_entries.push(OdbPlanEntry {
                oid: entry.oid,
                rel_path,
                mode: entry.mode,
                in_scope: eligible_writable,
            });
        }
    }

    let plan = if query.mode == WorktreeMode::Virtual {
        MaterializationPlan::Virtual
    } else {
        MaterializationPlan::Odb(odb_entries)
    };
    Ok(Some(PreflightInventory {
        writable_count: writable,
        weighted_writable,
        sparse_root_shared: sparse_shared,
        cow_shared,
        materialized_count: mat_files,
        materialized_bytes: mat_bytes,
        resolved_base_commit: resolved_commit,
        plan,
    }))
}

fn tally_workspace_entry(
    acc: &mut WorkspaceAccumulator,
    item: (&str, u64),
    query: &WorkspacePreflightQuery<'_>,
    compiled_taxonomy: &CompiledTaxonomyIndex,
) {
    let (rel_path, recorded_size) = item;
    let policy = compiled_taxonomy.classify_path(rel_path, false);
    let in_scope = query.projection.contains_path(rel_path);
    let is_trunk = query.tier == ProjectionTier::SystemTrunk;
    let is_virtual_only =
        !is_trunk && policy.projection_treatment == ProjectionTreatment::VirtualOnly;
    let is_excluded = !is_trunk && policy.projection_treatment == ProjectionTreatment::Excluded;
    let eligible_writable = in_scope
        && (is_trunk
            || (policy.allow_in_agent_projection
                && policy.projection_treatment == ProjectionTreatment::Writable));
    let is_shared_ro =
        in_scope && !is_trunk && policy.projection_treatment == ProjectionTreatment::SharedReadOnly;
    let is_root_file = !rel_path.contains('/') && !rel_path.contains('\\');
    let include = if is_virtual_only || is_excluded {
        false
    } else {
        match query.mode {
            WorktreeMode::Virtual => false,
            WorktreeMode::Sparse => {
                eligible_writable || is_shared_ro || (!in_scope && is_root_file)
            }
            WorktreeMode::Cow | WorktreeMode::Full => true,
        }
    };
    if eligible_writable {
        acc.writable += 1;
        acc.weighted_writable += policy_weight(policy);
    } else if include && (!in_scope || is_shared_ro) {
        if query.mode == WorktreeMode::Sparse {
            acc.sparse_shared += 1;
        } else {
            acc.cow_shared += 1;
        }
    }
    if include {
        let file_len = if recorded_size > 0 {
            recorded_size
        } else {
            std::fs::metadata(query.work_root.join(rel_path)).map_or(0u64, |meta| meta.len())
        };
        acc.mat_files += 1;
        acc.mat_bytes = acc.mat_bytes.saturating_add(file_len);
        acc.ws_entries.push(WorkspacePlanEntry {
            rel_path: rel_path.to_owned(),
            in_scope: eligible_writable,
        });
    }
}

pub(super) fn collect_workspace_preflight(
    query: &WorkspacePreflightQuery<'_>,
) -> PreflightInventory {
    let compiled_taxonomy = query.taxonomy.compile_index();
    let mut acc = WorkspaceAccumulator::default();
    if let Some(staging) = query
        .repo_view
        .and_then(|view| view.common_index().ok().flatten())
    {
        let mut prev_path: Option<&str> = None;
        for entry in staging.entries() {
            if prev_path == Some(entry.path.as_str()) {
                continue;
            }
            prev_path = Some(entry.path.as_str());
            tally_workspace_entry(
                &mut acc,
                (entry.path.as_str(), entry.size),
                query,
                &compiled_taxonomy,
            );
        }
    } else {
        let common_dir = super::super::repo_view_locate::resolve_common_dir(query.common_dir);
        let container_path = fg_native::container_path(&common_dir);
        if let Ok(indx) = RepoDocument::load_indx_section(&container_path) {
            let mut prev_path: Option<&str> = None;
            for entry in indx.entries() {
                if prev_path == Some(entry.path.as_str()) {
                    continue;
                }
                prev_path = Some(entry.path.as_str());
                tally_workspace_entry(
                    &mut acc,
                    (entry.path.as_str(), entry.stat.size),
                    query,
                    &compiled_taxonomy,
                );
            }
        }
    }

    let plan = if query.mode == WorktreeMode::Virtual {
        MaterializationPlan::Virtual
    } else {
        MaterializationPlan::Workspace(acc.ws_entries)
    };
    PreflightInventory {
        writable_count: acc.writable,
        weighted_writable: acc.weighted_writable,
        sparse_root_shared: acc.sparse_shared,
        cow_shared: acc.cow_shared,
        materialized_count: acc.mat_files,
        materialized_bytes: acc.mat_bytes,
        resolved_base_commit: None,
        plan,
    }
}

#[inline]
fn policy_weight(policy: ResolvedFilePolicy) -> f64 {
    f64::from(policy.projection_weight_bps) / 10_000.0
}
