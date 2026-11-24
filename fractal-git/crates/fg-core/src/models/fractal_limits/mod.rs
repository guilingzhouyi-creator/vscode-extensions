//! Module: fg-core — Tiered Fractal Projection Budgets & Commit Batch Limits
//! File Path: crates/fg-core/src/models/fractal_limits/mod.rs
//! Architecture Role: Pure-Rust SSOT definitions for 4-tier projection quotas and commit batch
//!   upper/lower bounds (+50% max add ELOC scaling), plus zero-JSON binary policy overrides.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-POL-001`: Resource & projection bounded quota governor
//! - `FGT-GAT-001`: Two-tier differential bounds governance

mod codec;
mod defaults;
#[cfg(test)]
mod unit_tests;

use crate::error::{FractalError, FractalResult};
use crate::models::projection_tier::ProjectionTier;

use self::defaults::to_tenths_u32;

/// Projection file-count and mode ceiling for one fractal tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectionBudgetPolicy {
    /// Target fractal tier.
    pub tier: ProjectionTier,
    /// Whether `--full` materialization is allowed at this tier under Strict governance.
    pub allow_full_in_strict: bool,
    /// Whether `--full` requires verified human authority at this tier.
    pub require_human_for_full: bool,
    /// Maximum weighted writable files inside the worktree's projection scope.
    pub max_writable_files: usize,
    /// Advisory warning watermark for writable file count.
    pub soft_warn_writable_files: usize,
    /// Maximum root shared files materialized outside scope in `Sparse` mode.
    pub max_sparse_root_shared: usize,
    /// Hard safety ceiling on CoW shared out-of-scope files.
    pub max_cow_shared_files: usize,
}

/// Commit batch upper and lower bounds for one fractal tier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierBatchPolicy {
    /// Target fractal tier.
    pub tier: ProjectionTier,
    /// Minimum staged file count (hard floor).
    pub min_batch_files: usize,
    /// Maximum staged file count for plain commits.
    pub max_batch_files: usize,
    /// Maximum staged file count when cross-file refactor witness holds.
    pub max_batch_refactor_files: usize,
    /// Maximum weighted ELOC additions for plain commits (+50% scaled).
    pub max_batch_add_eloc: f64,
    /// Maximum weighted ELOC additions when cross-file refactor witness holds (+50% scaled).
    pub max_batch_refactor_add_eloc: f64,
    /// Maximum effective ELOC deletions per commit.
    pub max_batch_del_eloc: f64,
    /// Cap on the dynamic Jeffreys empirical admission turnover threshold.
    pub admission_turnover_cap: f64,
    /// Maximum total staged payload bytes per commit batch.
    pub max_batch_payload_bytes: u64,
    /// Maximum consecutive low-turnover non-fix micro-commits before anti-spam block.
    pub max_consecutive_micro_commits: usize,
}

/// Fixed-point binary override block for one bounded fractal tier (`SubAgent`, `Card`, or `Cell`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierLimitOverride {
    /// Maximum writable projection files.
    pub max_writable_files: u32,
    /// Maximum sparse root shared files.
    pub max_sparse_root_shared: u32,
    /// Maximum staged files per plain commit batch.
    pub max_batch_files: u32,
    /// Maximum staged files per refactor-witnessed commit batch.
    pub max_batch_refactor_files: u32,
    /// Maximum batch weighted ELOC additions in tenths (`8100 = 810.0`).
    pub max_batch_add_eloc_tenths: u32,
    /// Maximum refactor-witnessed batch weighted ELOC additions in tenths (`10800 = 1080.0`).
    pub max_batch_refactor_add_eloc_tenths: u32,
    /// Maximum batch deletions in tenths (`3600 = 360.0`).
    pub max_batch_del_eloc_tenths: u32,
    /// Dynamic admission turnover cap in tenths (`250 = 25.0`).
    pub admission_cap_tenths: u32,
    /// Maximum batch staged payload bytes.
    pub max_batch_payload_bytes: u64,
}

/// Global repository-wide projection and anti-spam limits encoded inside `TXPF` v3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalQuotaOverride {
    /// Maximum concurrently registered worktrees.
    pub max_concurrent_worktrees: u32,
    /// Maximum cumulative materialized files across all active registered worktrees.
    pub max_total_materialized_files: u32,
    /// Hard safety ceiling on CoW shared out-of-scope files per worktree.
    pub max_cow_shared_files_ceiling: u32,
    /// Maximum consecutive low-turnover non-fix micro-commits per tier before blocking.
    pub max_consecutive_micro_commits: u32,
    /// Maximum aggregate workspace physical bytes across active worktrees.
    pub max_workspace_disk_bytes: u64,
}

/// Optional binary overrides for four-tier projection budgets and commit batch envelopes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FractalLimitOverrides {
    /// Override for `ProjectionTier::SubAgent`.
    pub sub_agent: Option<TierLimitOverride>,
    /// Override for `ProjectionTier::AgentCard`.
    pub agent_card: Option<TierLimitOverride>,
    /// Override for `ProjectionTier::IntegrationCell`.
    pub integration_cell: Option<TierLimitOverride>,
    /// Override for repository-wide quotas.
    pub global: Option<GlobalQuotaOverride>,
}

impl FractalLimitOverrides {
    /// Resolves effective projection budget for `tier`.
    #[must_use]
    pub fn resolve_projection_budget(&self, tier: ProjectionTier) -> ProjectionBudgetPolicy {
        let mut budget = tier.default_projection_budget();
        let global = self.global.unwrap_or_default();
        if tier != ProjectionTier::SystemTrunk {
            budget.max_cow_shared_files = global.max_cow_shared_files_ceiling as usize;
        }
        let custom = match tier {
            ProjectionTier::SubAgent => self.sub_agent.as_ref(),
            ProjectionTier::AgentCard => self.agent_card.as_ref(),
            ProjectionTier::IntegrationCell => self.integration_cell.as_ref(),
            ProjectionTier::SystemTrunk => None,
        };
        if let Some(ovr) = custom {
            budget.max_writable_files = ovr.max_writable_files as usize;
            budget.soft_warn_writable_files = (budget.max_writable_files.saturating_mul(2)) / 3;
            budget.max_sparse_root_shared = ovr.max_sparse_root_shared as usize;
        }
        budget
    }

    /// Resolves effective commit batch limits for `tier`.
    #[must_use]
    pub fn resolve_batch_policy(&self, tier: ProjectionTier) -> TierBatchPolicy {
        let mut policy = tier.default_batch_policy();
        let global = self.global.unwrap_or_default();
        policy.max_consecutive_micro_commits = global.max_consecutive_micro_commits as usize;
        let custom = match tier {
            ProjectionTier::SubAgent => self.sub_agent.as_ref(),
            ProjectionTier::AgentCard => self.agent_card.as_ref(),
            ProjectionTier::IntegrationCell => self.integration_cell.as_ref(),
            ProjectionTier::SystemTrunk => None,
        };
        if let Some(ovr) = custom {
            policy.max_batch_files = ovr.max_batch_files as usize;
            policy.max_batch_refactor_files = ovr.max_batch_refactor_files as usize;
            policy.max_batch_add_eloc = f64::from(ovr.max_batch_add_eloc_tenths) / 10.0;
            policy.max_batch_refactor_add_eloc =
                f64::from(ovr.max_batch_refactor_add_eloc_tenths) / 10.0;
            policy.max_batch_del_eloc = f64::from(ovr.max_batch_del_eloc_tenths) / 10.0;
            policy.admission_turnover_cap = f64::from(ovr.admission_cap_tenths) / 10.0;
            policy.max_batch_payload_bytes = ovr.max_batch_payload_bytes;
        }
        policy
    }

    /// Returns resolved global quota limits.
    #[must_use]
    pub fn resolve_global_quota(&self) -> GlobalQuotaOverride {
        self.global.unwrap_or_default()
    }

    fn effective_override(&self, tier: ProjectionTier) -> TierLimitOverride {
        let budget = self.resolve_projection_budget(tier);
        let batch = self.resolve_batch_policy(tier);
        TierLimitOverride {
            max_writable_files: budget.max_writable_files as u32,
            max_sparse_root_shared: budget.max_sparse_root_shared as u32,
            max_batch_files: batch.max_batch_files as u32,
            max_batch_refactor_files: batch.max_batch_refactor_files as u32,
            max_batch_add_eloc_tenths: to_tenths_u32(batch.max_batch_add_eloc),
            max_batch_refactor_add_eloc_tenths: to_tenths_u32(batch.max_batch_refactor_add_eloc),
            max_batch_del_eloc_tenths: to_tenths_u32(batch.max_batch_del_eloc),
            admission_cap_tenths: to_tenths_u32(batch.admission_turnover_cap),
            max_batch_payload_bytes: batch.max_batch_payload_bytes,
        }
    }

    /// Asserts that effective upper bounds converge monotonically: `SubAgent <= Card <= Cell`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] if any override violates tier monotonicity.
    pub fn validate_monotonicity(&self) -> FractalResult<()> {
        if let Some(ref sub) = self.sub_agent {
            sub.validate_internal("sub-agent")?;
        }
        if let Some(ref card) = self.agent_card {
            card.validate_internal("agent-card")?;
        }
        if let Some(ref cell) = self.integration_cell {
            cell.validate_internal("integration-cell")?;
        }
        if let Some(ref global) = self.global {
            global.validate()?;
        }

        let sub_eff = self.effective_override(ProjectionTier::SubAgent);
        let card_eff = self.effective_override(ProjectionTier::AgentCard);
        let cell_eff = self.effective_override(ProjectionTier::IntegrationCell);

        assert_tier_pair_monotonic("sub-agent", &sub_eff, "agent-card", &card_eff)?;
        assert_tier_pair_monotonic("agent-card", &card_eff, "integration-cell", &cell_eff)?;
        Ok(())
    }
}

fn assert_tier_pair_monotonic(
    narrow_name: &str,
    narrow: &TierLimitOverride,
    wide_name: &str,
    wide: &TierLimitOverride,
) -> FractalResult<()> {
    if narrow.max_writable_files > wide.max_writable_files
        || narrow.max_batch_files > wide.max_batch_files
        || narrow.max_batch_refactor_files > wide.max_batch_refactor_files
        || narrow.max_batch_add_eloc_tenths > wide.max_batch_add_eloc_tenths
        || narrow.max_batch_refactor_add_eloc_tenths > wide.max_batch_refactor_add_eloc_tenths
        || narrow.max_batch_del_eloc_tenths > wide.max_batch_del_eloc_tenths
        || narrow.max_batch_payload_bytes > wide.max_batch_payload_bytes
    {
        return Err(FractalError::PolicyViolation(format!(
            "fractal limit monotonicity violated: '{narrow_name}' bounds cannot exceed '{wide_name}'"
        )));
    }
    Ok(())
}
