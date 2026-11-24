//! Module: fg-gate — Tiered Fractal Projection Quota Verification
//! File Path: crates/fg-gate/src/projection_quota.rs
//! Architecture Role: Fail-closed preflight quota enforcement across 4 fractal tiers and
//!   3 agent materialization modes (`Virtual`, `Sparse`, `Cow`), eliminating silent `.take()` truncation.
//! Dependencies & Triggers: Consumed by `quota_governor` and `taxis worktree add`.
//!
//! Domain Governance Rules: FGT-GAT-001, FGT-POL-001, FGT-COR-001.

use fg_core::constants::policy::MAX_TRUNK_MATERIALIZED_FILES_CEILING;
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FractalLimitOverrides, ProjectionBudgetPolicy, ProjectionTier};

use crate::quota_governor::QuotaGovernor;

/// Materialization strategy requested for a candidate worktree projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionMaterializationMode {
    /// Virtual zero-disk index projection.
    Virtual,
    /// Sparse directory checkout restricted to declared scopes + bounded root shared files.
    Sparse,
    /// Copy-on-write isolated working tree with scope-bounded writes.
    Cow,
    /// Full repository checkout (restricted to `SystemTrunk` under Strict governance).
    Full,
}

impl ProjectionMaterializationMode {
    /// Canonical lowercase label for error diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Virtual => "virtual",
            Self::Sparse => "sparse",
            Self::Cow => "cow",
            Self::Full => "full",
        }
    }
}

/// Complete preflight inventory evaluated before creating directories or `WKTR` entries.
#[derive(Debug, Clone, Copy)]
pub struct ProjectionQuotaRequest<'a> {
    /// Target fractal hierarchy tier for the new worktree.
    pub tier: ProjectionTier,
    /// Materialization mode requested by operator or agent.
    pub mode: ProjectionMaterializationMode,
    /// Raw number of writable files inside the worktree's projection scope.
    pub writable_file_count: usize,
    /// Taxonomy-weighted writable file count (`Documentation` weighted `0.5x`, `SourceCode` `1.0x`).
    pub effective_weighted_writable_files: f64,
    /// Number of out-of-scope shared root files in `Sparse` mode.
    pub sparse_root_shared_files: usize,
    /// Number of out-of-scope shared files in `Cow` mode.
    pub cow_shared_files: usize,
    /// Total files that will be materialized on disk by this worktree (`0` for `Virtual`).
    pub new_materialized_files: usize,
    /// Total bytes that will be materialized on disk by this worktree (`0` for `Virtual`).
    pub new_materialized_bytes: u64,
    /// Existing sum of materialized files across all active registered worktrees.
    pub existing_total_materialized_files: u64,
    /// Existing sum of materialized bytes across all active registered worktrees.
    pub existing_total_materialized_bytes: u64,
    /// Custom binary-vault overrides for tier and global limits.
    pub overrides: &'a FractalLimitOverrides,
}

/// Outcome returned after all hard projection ceilings pass preflight checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionQuotaVerdict {
    /// Whether `writable_file_count` crossed the tier's soft warning watermark (~2/3 of ceiling).
    pub soft_warning: bool,
    /// Resolved effective projection budget policy applied to this check.
    pub budget: ProjectionBudgetPolicy,
    /// Advisory warning message when `soft_warning` is true.
    pub warning_message: Option<String>,
}

impl QuotaGovernor {
    /// Enforces fail-closed preflight file, mode, and global workspace quotas for a projection.
    ///
    /// Never silently truncates candidate paths: any breach returns `Err` before disk allocation.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when tier mode or per-tier file counts exceed limits,
    /// or [`FractalError::ReclamationFailure`] when global repository file or disk ceilings would
    /// overflow.
    pub fn assert_projection_admitted(
        &self,
        req: &ProjectionQuotaRequest<'_>,
    ) -> FractalResult<ProjectionQuotaVerdict> {
        let budget = req.overrides.resolve_projection_budget(req.tier);
        let global = req.overrides.resolve_global_quota();

        if req.mode == ProjectionMaterializationMode::Full && !budget.allow_full_in_strict {
            return Err(FractalError::PolicyViolation(format!(
                "FGT-POL-001: tier '{}' forbids '--full' materialization; narrow projection via '--scope'",
                req.tier.as_str()
            )));
        }

        if req.tier != ProjectionTier::SystemTrunk {
            if req.writable_file_count > budget.max_writable_files
                || req.effective_weighted_writable_files > budget.max_writable_files as f64
            {
                return Err(FractalError::PolicyViolation(format!(
                    "FGT-POL-001: projection for '{}' in '{}' mode admits {} writable files (weighted {:.1}), exceeding ceiling {} — narrow '--scope' or add '--exclude'",
                    req.tier.as_str(),
                    req.mode.as_str(),
                    req.writable_file_count,
                    req.effective_weighted_writable_files,
                    budget.max_writable_files
                )));
            }
            if req.mode == ProjectionMaterializationMode::Sparse
                && req.sparse_root_shared_files > budget.max_sparse_root_shared
            {
                return Err(FractalError::PolicyViolation(format!(
                    "FGT-POL-001: sparse root shared files ({}) for '{}' exceed ceiling {}",
                    req.sparse_root_shared_files,
                    req.tier.as_str(),
                    budget.max_sparse_root_shared
                )));
            }
            if req.mode == ProjectionMaterializationMode::Cow
                && req.cow_shared_files > budget.max_cow_shared_files
            {
                return Err(FractalError::PolicyViolation(format!(
                    "FGT-POL-001: CoW shared files ({}) for '{}' exceed safety ceiling {} — split repository tree or use sparse/virtual projection",
                    req.cow_shared_files,
                    req.tier.as_str(),
                    budget.max_cow_shared_files
                )));
            }
        } else if req.new_materialized_files > MAX_TRUNK_MATERIALIZED_FILES_CEILING {
            return Err(FractalError::PolicyViolation(format!(
                "FGT-POL-001: trunk materialization count ({}) exceeds physical ceiling {}",
                req.new_materialized_files, MAX_TRUNK_MATERIALIZED_FILES_CEILING
            )));
        }

        let projected_files = req
            .existing_total_materialized_files
            .saturating_add(u64::try_from(req.new_materialized_files).unwrap_or(u64::MAX));
        if projected_files > u64::from(global.max_total_materialized_files) {
            return Err(FractalError::ReclamationFailure {
                workspace_id: "global".into(),
                reason: format!(
                    "FGT-POL-001: cumulative materialized files across active worktrees would reach {projected_files}, exceeding global ceiling {} — prune stale worktrees via 'taxis worktree remove'",
                    global.max_total_materialized_files
                ),
            });
        }

        let effective_disk_limit = self.max_disk_bytes().min(global.max_workspace_disk_bytes);
        let projected_bytes = req
            .existing_total_materialized_bytes
            .saturating_add(req.new_materialized_bytes);
        if projected_bytes > effective_disk_limit {
            return Err(FractalError::ReclamationFailure {
                workspace_id: "global".into(),
                reason: format!(
                    "FGT-POL-001: workspace storage would reach {projected_bytes} bytes, exceeding limit {effective_disk_limit} bytes",
                ),
            });
        }

        let soft_warning = req.tier != ProjectionTier::SystemTrunk
            && req.writable_file_count > budget.soft_warn_writable_files;
        let warning_message = if soft_warning {
            Some(format!(
                "FGT-POL-001 warning: '{}' writable projection files ({}) exceed soft watermark ({} / {})",
                req.tier.as_str(),
                req.writable_file_count,
                budget.soft_warn_writable_files,
                budget.max_writable_files
            ))
        } else {
            None
        };

        Ok(ProjectionQuotaVerdict {
            soft_warning,
            budget,
            warning_message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_core::models::TierLimitOverride;

    fn sample_req<'a>(
        tier: ProjectionTier,
        mode: ProjectionMaterializationMode,
        overrides: &'a FractalLimitOverrides,
    ) -> ProjectionQuotaRequest<'a> {
        ProjectionQuotaRequest {
            tier,
            mode,
            writable_file_count: 10,
            effective_weighted_writable_files: 10.0,
            sparse_root_shared_files: 8,
            cow_shared_files: 200,
            new_materialized_files: 18,
            new_materialized_bytes: 32 * 1024,
            existing_total_materialized_files: 100,
            existing_total_materialized_bytes: 1024 * 1024,
            overrides,
        }
    }

    #[test]
    fn enforces_four_tier_and_three_mode_fail_closed_limits() {
        let gov = QuotaGovernor::default();
        let overrides = FractalLimitOverrides::default();

        // SubAgent: ceiling 24 writable, soft warning > 16
        let mut sub_ok = sample_req(
            ProjectionTier::SubAgent,
            ProjectionMaterializationMode::Sparse,
            &overrides,
        );
        sub_ok.writable_file_count = 18;
        sub_ok.effective_weighted_writable_files = 18.0;
        let verdict = gov.assert_projection_admitted(&sub_ok).expect("sub ok");
        assert!(verdict.soft_warning);
        assert!(verdict.warning_message.is_some());

        let mut sub_fail = sub_ok;
        sub_fail.writable_file_count = 25;
        sub_fail.effective_weighted_writable_files = 25.0;
        assert!(gov.assert_projection_admitted(&sub_fail).is_err());

        // SubAgent forbids Full mode
        let sub_full = sample_req(
            ProjectionTier::SubAgent,
            ProjectionMaterializationMode::Full,
            &overrides,
        );
        assert!(gov.assert_projection_admitted(&sub_full).is_err());

        // Card: sparse root ceiling 64, cow ceiling 50_000
        let mut card_sparse_bad = sample_req(
            ProjectionTier::AgentCard,
            ProjectionMaterializationMode::Sparse,
            &overrides,
        );
        card_sparse_bad.sparse_root_shared_files = 65;
        assert!(gov.assert_projection_admitted(&card_sparse_bad).is_err());

        let mut cell_cow_bad = sample_req(
            ProjectionTier::IntegrationCell,
            ProjectionMaterializationMode::Cow,
            &overrides,
        );
        cell_cow_bad.cow_shared_files = 50_001;
        assert!(gov.assert_projection_admitted(&cell_cow_bad).is_err());

        // Virtual mode with 0 materialized bytes passes when writable <= tier ceiling
        let mut virtual_ok = sample_req(
            ProjectionTier::AgentCard,
            ProjectionMaterializationMode::Virtual,
            &overrides,
        );
        virtual_ok.writable_file_count = 96;
        virtual_ok.effective_weighted_writable_files = 96.0;
        virtual_ok.new_materialized_files = 0;
        virtual_ok.new_materialized_bytes = 0;
        let v_verdict = gov
            .assert_projection_admitted(&virtual_ok)
            .expect("virtual card ok");
        assert!(v_verdict.soft_warning);
    }

    #[test]
    fn enforces_global_aggregate_files_bytes_and_custom_overrides() {
        let gov = QuotaGovernor::default();
        let mut custom = FractalLimitOverrides::default();
        let mut sub = TierLimitOverride::from_defaults(ProjectionTier::SubAgent);
        sub.max_writable_files = 12;
        custom.sub_agent = Some(sub);

        let mut req = sample_req(
            ProjectionTier::SubAgent,
            ProjectionMaterializationMode::Sparse,
            &custom,
        );
        req.writable_file_count = 13;
        req.effective_weighted_writable_files = 13.0;
        assert!(gov.assert_projection_admitted(&req).is_err());

        req.writable_file_count = 8;
        req.effective_weighted_writable_files = 8.0;
        req.existing_total_materialized_files = 99_990;
        assert!(gov.assert_projection_admitted(&req).is_err());

        req.existing_total_materialized_files = 100;
        req.existing_total_materialized_bytes = gov.max_disk_bytes() - 1024;
        assert!(gov.assert_projection_admitted(&req).is_err());
    }
}
