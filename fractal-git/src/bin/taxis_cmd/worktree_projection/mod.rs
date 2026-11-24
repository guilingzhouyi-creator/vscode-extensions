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
mod scope;

use std::path::Path;

use fg_core::models::{FileTaxonomyPolicy, FractalLimitOverrides, Oid, ProjectionTier};
use fg_gate::{
    ProjectionMaterializationMode, ProjectionQuotaRequest, ProjectionQuotaVerdict, QuotaGovernor,
};
use fg_native::{WktrSection, WorktreeMode};
use fg_topology::{FractalRef, PolicyVaultState, PolicyVaultStore, ScopeProjection};

pub use self::linked::{cleanup_linked_worktree_metadata, provision_linked_worktree};
pub use self::materialize::execute_preflight_plan;
pub use self::parent::{enforce_registered_parent_and_inherit_excludes, load_common_wktr};
pub use self::scope::{
    assert_paths_within_active_worktree, build_active_worktree_scope_input,
    resolve_active_worktree_record,
};

use self::preflight::{collect_odb_preflight, collect_workspace_preflight};

/// Planned ODB blob materialization entry computed during zero-write preflight.
pub struct OdbPlanEntry {
    /// Object ID of the blob to write.
    pub oid: Oid,
    /// Repository-relative normalized destination path.
    pub rel_path: String,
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
    /// Strategy-specific file plan to materialize after preflight succeeds.
    pub plan: MaterializationPlan,
}

/// Loads `FileTaxonomyPolicy` and `FractalLimitOverrides` from the encrypted binary policy vault,
/// failing closed on tampered/corrupted vaults while defaulting cleanly on uninitialized repositories.
pub fn load_policy_taxonomy_and_limits_checked(
    git_dir: &Path,
) -> Result<(FileTaxonomyPolicy, FractalLimitOverrides), String> {
    match PolicyVaultStore::load_state(git_dir) {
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
#[allow(clippy::too_many_arguments)]
pub fn compute_projection_preflight(
    git_dir: &Path,
    work_root: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    tier: ProjectionTier,
    target_commit_or_ref: Option<&str>,
    from_workspace: bool,
    taxonomy: &FileTaxonomyPolicy,
    overrides: &FractalLimitOverrides,
) -> Result<ProjectionPreflightPlan, String> {
    let wktr = load_common_wktr(git_dir);
    let existing_total_files = wktr
        .as_ref()
        .map_or(0, WktrSection::total_materialized_files);
    let existing_total_bytes = wktr
        .as_ref()
        .map_or(0, WktrSection::total_materialized_bytes);

    let (
        writable_count,
        weighted_writable,
        sparse_root_shared,
        cow_shared,
        materialized_count,
        materialized_bytes,
        plan,
    ) = if !from_workspace {
        if let Some(target) = target_commit_or_ref {
            if let Some(computed) =
                collect_odb_preflight(git_dir, projection, mode, tier, target, taxonomy)?
            {
                computed
            } else {
                collect_workspace_preflight(git_dir, work_root, projection, mode, tier, taxonomy)
            }
        } else {
            collect_workspace_preflight(git_dir, work_root, projection, mode, tier, taxonomy)
        }
    } else {
        collect_workspace_preflight(git_dir, work_root, projection, mode, tier, taxonomy)
    };

    let q_mode = match mode {
        WorktreeMode::Virtual => ProjectionMaterializationMode::Virtual,
        WorktreeMode::Sparse => ProjectionMaterializationMode::Sparse,
        WorktreeMode::Cow => ProjectionMaterializationMode::Cow,
        WorktreeMode::Full => ProjectionMaterializationMode::Full,
    };
    let req = ProjectionQuotaRequest {
        tier,
        mode: if projection.is_full {
            ProjectionMaterializationMode::Full
        } else {
            q_mode
        },
        writable_file_count: writable_count,
        effective_weighted_writable_files: weighted_writable,
        sparse_root_shared_files: sparse_root_shared,
        cow_shared_files: cow_shared,
        new_materialized_files: materialized_count,
        new_materialized_bytes: materialized_bytes,
        existing_total_materialized_files: existing_total_files,
        existing_total_materialized_bytes: existing_total_bytes,
        overrides,
    };
    let quota_verdict = QuotaGovernor::default()
        .assert_projection_admitted(&req)
        .map_err(|err| err.to_string())?;

    Ok(ProjectionPreflightPlan {
        tier,
        writable_file_count: u32::try_from(writable_count).unwrap_or(u32::MAX),
        effective_weighted_writable_files: weighted_writable,
        materialized_file_count: u32::try_from(materialized_count).unwrap_or(u32::MAX),
        materialized_bytes,
        quota_verdict,
        plan,
    })
}
