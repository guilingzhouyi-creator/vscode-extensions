//! Module: taxis_cmd::worktree_projection — Zero-Write Fractal Projection Preflight & Scope Resolver
//! File Path: src/bin/taxis_cmd/worktree_projection/mod.rs
//! Architecture Role: Executes full-tree/index projection preflight checks without `.take()`
//!   truncation and enforces 4-tier x 3-mode quotas before any directory is created on disk.
//!
//! Domain Governance Rules: FGT-TOP-001, FGT-POL-001, FGT-GAT-001, FGT-PRF-001.

mod linked;
mod materialize;
mod parent;
mod preflight;
mod reslice_cmd;
mod reslice_state;
mod scope;
mod slot_pool;

use std::path::Path;

use fg_core::models::{FileMode, FileTaxonomyPolicy, FractalLimitOverrides, Oid, ProjectionTier};
use fg_gate::{
    ProjectionMaterializationMode, ProjectionQuotaRequest, ProjectionQuotaVerdict, QuotaGovernor,
};
use fg_native::{WktrSection, WorktreeMode};
use fg_topology::{FractalRef, PolicyVaultState, PolicyVaultStore, ScopeProjection};

pub use self::linked::{
    cleanup_linked_worktree_metadata, provision_linked_worktree, LinkedProvisionSpec,
};
pub use self::materialize::{
    execute_preflight_plan, open_materialized_pool_for_repo, MaterializeContext,
};
pub use self::parent::{enforce_registered_parent_and_inherit_excludes, load_common_wktr};
pub use self::reslice_cmd::handle_worktree_reslice;
pub use self::scope::{
    assert_paths_within_active_worktree, build_active_worktree_scope_input,
    resolve_active_worktree_record, WorktreeScopeRequest,
};
pub use self::slot_pool::{
    build_manifest_from_linked_worktree, compute_scope_hash, is_auto_recycle_enabled,
    open_warm_slot_ring_for_repo, try_materialize_via_warm_slot,
};

use self::preflight::{
    collect_odb_preflight, collect_workspace_preflight, OdbPreflightQuery, WorkspacePreflightQuery,
};

/// Planned ODB blob materialization entry computed during zero-write preflight.
pub struct OdbPlanEntry {
    /// Object ID of the blob to write.
    pub oid: Oid,
    /// Repository-relative normalized destination path.
    pub rel_path: String,
    /// Git tree file mode used to seed linked worktree indices without re-flattening.
    pub mode: FileMode,
    /// Whether this path is writable within the worktree's scope projection.
    pub in_scope: bool,
}

/// Planned workspace copy/reflink entry computed during zero-write preflight.
pub struct WorkspacePlanEntry {
    /// Repository-relative source and destination path.
    pub rel_path: String,
    /// Whether this path is writable within the worktree's scope projection.
    pub in_scope: bool,
}

/// Strategy-specific materialization list built before touching disk.
pub enum MaterializationPlan {
    /// Virtual zero-disk mode (`0` files written).
    Virtual,
    /// Sparse/CoW/Full plan sourced directly from Git/TAXC ODB.
    Odb(Vec<OdbPlanEntry>),
    /// Sparse/CoW/Full plan sourced from workspace CoW reflink / ghost hardlink.
    Workspace(Vec<WorkspacePlanEntry>),
}

/// Verified preflight inventory & quota outcome authorizing physical allocation.
pub struct ProjectionPreflightPlan {
    /// Resolved four-tier projection level for this worktree.
    pub tier: ProjectionTier,
    /// Count of writable files admitted inside the projection scope.
    pub writable_file_count: u32,
    /// Taxonomy-weighted writable file count (`Documentation` = 0.5x, `SourceCode` = 1.0x).
    pub effective_weighted_writable_files: f64,
    /// Total files that will be materialized on disk by this worktree (`0` for Virtual).
    pub materialized_file_count: u32,
    /// Total physical bytes materialized by this worktree (`0` for Virtual).
    pub materialized_bytes: u64,
    /// Quota evaluation outcome including any soft watermark warning.
    pub quota_verdict: ProjectionQuotaVerdict,
    /// Effective sparse root-file count checked against sparse quota.
    pub sparse_root_shared_files: usize,
    /// Effective CoW read-only shared-file count checked against CoW quota.
    pub cow_shared_files: usize,
    /// Resolved base commit OID when `compute_projection_preflight` read from ODB.
    pub resolved_base_commit: Option<Oid>,
    /// Strategy-specific file plan to materialize after preflight succeeds.
    pub plan: MaterializationPlan,
}

/// Extracted inputs for zero-write preflight computation and quota verification.
pub struct ProjectionPreflightRequest<'a> {
    /// Repository common `.taxis` directory shared across linked worktrees.
    pub common_dir: &'a Path,
    /// Source working tree root used for workspace-sourced materialization plans.
    pub work_root: &'a Path,
    /// Optional pre-opened repository view for ODB tree inspection.
    pub repo_view: Option<&'a super::repo_view::RepoView>,
    /// Scope projection filter defining writable and excluded paths.
    pub projection: &'a ScopeProjection,
    /// Requested worktree materialization strategy (`Virtual`/`Sparse`/`Cow`/`Full`).
    pub mode: WorktreeMode,
    /// Resolved four-tier projection hierarchy level.
    pub tier: ProjectionTier,
    /// Optional commit OID or ref name to project directly from ODB.
    pub target_commit_or_ref: Option<&'a str>,
    /// Forces workspace-sourced preflight scanning instead of ODB tree reads.
    pub from_workspace: bool,
    /// Active dual-track file taxonomy governing projection channels and weights.
    pub taxonomy: &'a FileTaxonomyPolicy,
    /// Configured four-tier projection and batch limit overrides.
    pub overrides: &'a FractalLimitOverrides,
    /// Optional preloaded `WKTR` worktree registry section for aggregate totals.
    pub wktr: Option<&'a WktrSection>,
    /// Quota governor validating tier and workspace-wide limits fail-closed.
    pub quota: &'a QuotaGovernor,
}

/// Extracts `FileTaxonomyPolicy` and `FractalLimitOverrides` from an already-loaded vault state.
pub fn extract_taxonomy_and_limits(
    vault_state: &PolicyVaultState,
) -> Result<(FileTaxonomyPolicy, FractalLimitOverrides), String> {
    match vault_state {
        PolicyVaultState::Sealed(loaded) => Ok((
            loaded.payload.file_taxonomy.clone(),
            loaded.payload.limit_overrides.clone(),
        )),
        PolicyVaultState::UninitializedExternal => Ok((
            FileTaxonomyPolicy::default(),
            FractalLimitOverrides::default(),
        )),
        PolicyVaultState::MissingAfterInit { expected_path, .. } => Err(format!(
            "hidden policy vault '{}' missing after init",
            expected_path.display()
        )),
        PolicyVaultState::TamperedOrCorrupt { path, reason } => Err(format!(
            "policy vault '{}' failed HMAC-SM3 authentication ({reason})",
            path.display()
        )),
    }
}

/// Loads `FileTaxonomyPolicy` and `FractalLimitOverrides` from the encrypted binary policy vault,
/// failing closed on tampered/corrupted vaults while defaulting cleanly on uninitialized repositories.
pub fn load_policy_taxonomy_and_limits_checked(
    git_dir: &Path,
) -> Result<(FileTaxonomyPolicy, FractalLimitOverrides), String> {
    extract_taxonomy_and_limits(&PolicyVaultStore::load_state(git_dir))
}

/// Best-effort loader used in advisory/daemon inspection paths where missing vault uses strict defaults.
#[must_use]
pub fn load_policy_taxonomy_and_limits(
    git_dir: &Path,
) -> (FileTaxonomyPolicy, FractalLimitOverrides) {
    load_policy_taxonomy_and_limits_checked(git_dir).unwrap_or_else(|_| {
        (
            FileTaxonomyPolicy::default(),
            FractalLimitOverrides::default(),
        )
    })
}

/// Maps an optional parsed [`FractalRef`] and `--full` flag into its canonical [`ProjectionTier`].
#[must_use]
pub fn resolve_projection_tier(fractal_ref: Option<&FractalRef>, is_full: bool) -> ProjectionTier {
    match fractal_ref {
        Some(FractalRef::SubAgentWorktree { .. }) => ProjectionTier::SubAgent,
        Some(FractalRef::CardWorktree { .. }) => ProjectionTier::AgentCard,
        Some(FractalRef::CellMain { .. }) => ProjectionTier::IntegrationCell,
        Some(FractalRef::Trunk | FractalRef::SystemTrunk { .. }) => ProjectionTier::SystemTrunk,
        Some(_) => ProjectionTier::SystemTrunk,
        None if is_full => ProjectionTier::SystemTrunk,
        None => ProjectionTier::SubAgent,
    }
}

/// Computes complete zero-write preflight projection plan and asserts fail-closed tier/global quotas.
pub fn compute_projection_preflight(
    preflight_req: &ProjectionPreflightRequest<'_>,
) -> Result<ProjectionPreflightPlan, String> {
    let loaded_wktr;
    let wktr = match preflight_req.wktr {
        Some(cached) => Some(cached),
        None => {
            loaded_wktr = load_common_wktr(preflight_req.common_dir);
            loaded_wktr.as_ref()
        }
    };
    let existing_total_files = wktr.map_or(0, WktrSection::total_materialized_files);
    let existing_total_bytes = wktr.map_or(0, WktrSection::total_materialized_bytes);

    let workspace_query = WorkspacePreflightQuery {
        common_dir: preflight_req.common_dir,
        work_root: preflight_req.work_root,
        repo_view: preflight_req.repo_view,
        projection: preflight_req.projection,
        mode: preflight_req.mode,
        tier: preflight_req.tier,
        taxonomy: preflight_req.taxonomy,
    };

    let inventory = if !preflight_req.from_workspace {
        if let Some(target) = preflight_req.target_commit_or_ref {
            let odb_query = OdbPreflightQuery {
                common_dir: preflight_req.common_dir,
                repo_view: preflight_req.repo_view,
                projection: preflight_req.projection,
                mode: preflight_req.mode,
                tier: preflight_req.tier,
                target,
                taxonomy: preflight_req.taxonomy,
            };
            if let Some(computed) = collect_odb_preflight(&odb_query)? {
                computed
            } else {
                collect_workspace_preflight(&workspace_query)
            }
        } else {
            collect_workspace_preflight(&workspace_query)
        }
    } else {
        collect_workspace_preflight(&workspace_query)
    };

    let q_mode = match preflight_req.mode {
        WorktreeMode::Virtual => ProjectionMaterializationMode::Virtual,
        WorktreeMode::Sparse => ProjectionMaterializationMode::Sparse,
        WorktreeMode::Cow => ProjectionMaterializationMode::Cow,
        WorktreeMode::Full => ProjectionMaterializationMode::Full,
    };
    let quota_req = ProjectionQuotaRequest {
        tier: preflight_req.tier,
        mode: if preflight_req.projection.is_full {
            ProjectionMaterializationMode::Full
        } else {
            q_mode
        },
        writable_file_count: inventory.writable_count,
        effective_weighted_writable_files: inventory.weighted_writable,
        sparse_root_shared_files: inventory.sparse_root_shared,
        cow_shared_files: inventory.cow_shared,
        new_materialized_files: inventory.materialized_count,
        new_materialized_bytes: inventory.materialized_bytes,
        existing_total_materialized_files: existing_total_files,
        existing_total_materialized_bytes: existing_total_bytes,
        overrides: preflight_req.overrides,
    };
    let quota_verdict = preflight_req
        .quota
        .assert_projection_admitted(&quota_req)
        .map_err(|err| err.to_string())?;

    Ok(ProjectionPreflightPlan {
        tier: preflight_req.tier,
        writable_file_count: u32::try_from(inventory.writable_count).unwrap_or(u32::MAX),
        effective_weighted_writable_files: inventory.weighted_writable,
        materialized_file_count: u32::try_from(inventory.materialized_count).unwrap_or(u32::MAX),
        materialized_bytes: inventory.materialized_bytes,
        quota_verdict,
        sparse_root_shared_files: inventory.sparse_root_shared,
        cow_shared_files: inventory.cow_shared,
        resolved_base_commit: inventory.resolved_base_commit,
        plan: inventory.plan,
    })
}
