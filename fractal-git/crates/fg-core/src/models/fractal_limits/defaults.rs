//! Module: fg-core::models::fractal_limits::defaults — Compiled Tier Defaults & Validation
//! File Path: crates/fg-core/src/models/fractal_limits/defaults.rs
//! Architecture Role: Compiled SSOT defaults for `ProjectionTier` budgets and internal limit validators.

use crate::constants::policy::{
    ADMISSION_CAP_CARD, ADMISSION_CAP_CELL, ADMISSION_CAP_SUBAGENT,
    DEFAULT_MAX_CONCURRENT_WORKTREES, DEFAULT_MAX_TOTAL_MATERIALIZED_FILES,
    DEFAULT_MAX_WORKSPACE_DISK_BYTES, MAX_BATCH_ADD_ELOC_CARD, MAX_BATCH_ADD_ELOC_CELL,
    MAX_BATCH_ADD_ELOC_SUBAGENT, MAX_BATCH_DEL_ELOC_CARD, MAX_BATCH_DEL_ELOC_CELL,
    MAX_BATCH_DEL_ELOC_SUBAGENT, MAX_BATCH_FILES_CARD, MAX_BATCH_FILES_CELL,
    MAX_BATCH_FILES_SUBAGENT, MAX_BATCH_PAYLOAD_BYTES_CARD, MAX_BATCH_PAYLOAD_BYTES_CELL,
    MAX_BATCH_PAYLOAD_BYTES_SUBAGENT, MAX_BATCH_REFACTOR_ADD_ELOC_CARD,
    MAX_BATCH_REFACTOR_ADD_ELOC_CELL, MAX_BATCH_REFACTOR_ADD_ELOC_SUBAGENT,
    MAX_BATCH_REFACTOR_FILES_CARD, MAX_BATCH_REFACTOR_FILES_CELL,
    MAX_BATCH_REFACTOR_FILES_SUBAGENT, MAX_CONSECUTIVE_MICRO_COMMITS, MAX_COW_SHARED_FILES_CEILING,
    MAX_SPARSE_ROOT_SHARED_CARD, MAX_SPARSE_ROOT_SHARED_CELL, MAX_SPARSE_ROOT_SHARED_SUBAGENT,
    MAX_TRUNK_MATERIALIZED_FILES_CEILING, MAX_WRITABLE_FILES_CARD, MAX_WRITABLE_FILES_CELL,
    MAX_WRITABLE_FILES_SUBAGENT, SOFT_WARN_WRITABLE_FILES_CARD, SOFT_WARN_WRITABLE_FILES_CELL,
    SOFT_WARN_WRITABLE_FILES_SUBAGENT,
};
use crate::error::{FractalError, FractalResult};
use crate::models::projection_tier::ProjectionTier;

use super::{GlobalQuotaOverride, ProjectionBudgetPolicy, TierBatchPolicy, TierLimitOverride};

impl TierLimitOverride {
    /// Converts compiled defaults for `tier` into a fixed-point override snapshot.
    #[must_use]
    pub fn from_defaults(tier: ProjectionTier) -> Self {
        let proj = tier.default_projection_budget();
        let batch = tier.default_batch_policy();
        Self {
            max_writable_files: u32::try_from(proj.max_writable_files).unwrap_or(u32::MAX),
            max_sparse_root_shared: u32::try_from(proj.max_sparse_root_shared).unwrap_or(u32::MAX),
            max_batch_files: u32::try_from(batch.max_batch_files).unwrap_or(u32::MAX),
            max_batch_refactor_files: u32::try_from(batch.max_batch_refactor_files)
                .unwrap_or(u32::MAX),
            max_batch_add_eloc_tenths: to_tenths_u32(batch.max_batch_add_eloc),
            max_batch_refactor_add_eloc_tenths: to_tenths_u32(batch.max_batch_refactor_add_eloc),
            max_batch_del_eloc_tenths: to_tenths_u32(batch.max_batch_del_eloc),
            admission_cap_tenths: to_tenths_u32(batch.admission_turnover_cap),
            max_batch_payload_bytes: batch.max_batch_payload_bytes,
        }
    }

    pub(super) fn validate_internal(&self, label: &str) -> FractalResult<()> {
        if self.max_writable_files == 0 || self.max_batch_files == 0 {
            return Err(FractalError::PolicyViolation(format!(
                "tier override '{label}' requires non-zero file limits"
            )));
        }
        if self.max_batch_files > self.max_batch_refactor_files {
            return Err(FractalError::PolicyViolation(format!(
                "tier override '{label}': max_batch_files ({}) > max_batch_refactor_files ({})",
                self.max_batch_files, self.max_batch_refactor_files
            )));
        }
        if self.max_batch_add_eloc_tenths > self.max_batch_refactor_add_eloc_tenths {
            return Err(FractalError::PolicyViolation(format!(
                "tier override '{label}': max_batch_add_eloc ({}) > refactor ({})",
                self.max_batch_add_eloc_tenths, self.max_batch_refactor_add_eloc_tenths
            )));
        }
        if self.admission_cap_tenths < 30 {
            return Err(FractalError::PolicyViolation(format!(
                "tier override '{label}': admission_cap_tenths ({}) below floor 30 (3.0)",
                self.admission_cap_tenths
            )));
        }
        if self.max_batch_payload_bytes == 0 {
            return Err(FractalError::PolicyViolation(format!(
                "tier override '{label}': max_batch_payload_bytes must be > 0"
            )));
        }
        Ok(())
    }
}

impl Default for GlobalQuotaOverride {
    fn default() -> Self {
        Self {
            max_concurrent_worktrees: u32::try_from(DEFAULT_MAX_CONCURRENT_WORKTREES).unwrap_or(64),
            max_total_materialized_files: u32::try_from(DEFAULT_MAX_TOTAL_MATERIALIZED_FILES)
                .unwrap_or(100_000),
            max_cow_shared_files_ceiling: u32::try_from(MAX_COW_SHARED_FILES_CEILING)
                .unwrap_or(50_000),
            max_consecutive_micro_commits: u32::try_from(MAX_CONSECUTIVE_MICRO_COMMITS)
                .unwrap_or(3),
            max_workspace_disk_bytes: DEFAULT_MAX_WORKSPACE_DISK_BYTES,
        }
    }
}

impl GlobalQuotaOverride {
    pub(super) fn validate(&self) -> FractalResult<()> {
        if self.max_concurrent_worktrees == 0
            || self.max_total_materialized_files == 0
            || self.max_cow_shared_files_ceiling == 0
            || self.max_consecutive_micro_commits == 0
            || self.max_workspace_disk_bytes == 0
        {
            return Err(FractalError::PolicyViolation(
                "global quota limits must all be non-zero".to_owned(),
            ));
        }
        Ok(())
    }
}

impl ProjectionTier {
    /// Compiled SSOT projection file-count and mode budget for this tier.
    #[must_use]
    pub const fn default_projection_budget(self) -> ProjectionBudgetPolicy {
        match self {
            Self::SubAgent => ProjectionBudgetPolicy {
                tier: self,
                allow_full_in_strict: false,
                require_human_for_full: true,
                max_writable_files: MAX_WRITABLE_FILES_SUBAGENT,
                soft_warn_writable_files: SOFT_WARN_WRITABLE_FILES_SUBAGENT,
                max_sparse_root_shared: MAX_SPARSE_ROOT_SHARED_SUBAGENT,
                max_cow_shared_files: MAX_COW_SHARED_FILES_CEILING,
            },
            Self::AgentCard => ProjectionBudgetPolicy {
                tier: self,
                allow_full_in_strict: false,
                require_human_for_full: true,
                max_writable_files: MAX_WRITABLE_FILES_CARD,
                soft_warn_writable_files: SOFT_WARN_WRITABLE_FILES_CARD,
                max_sparse_root_shared: MAX_SPARSE_ROOT_SHARED_CARD,
                max_cow_shared_files: MAX_COW_SHARED_FILES_CEILING,
            },
            Self::IntegrationCell => ProjectionBudgetPolicy {
                tier: self,
                allow_full_in_strict: false,
                require_human_for_full: true,
                max_writable_files: MAX_WRITABLE_FILES_CELL,
                soft_warn_writable_files: SOFT_WARN_WRITABLE_FILES_CELL,
                max_sparse_root_shared: MAX_SPARSE_ROOT_SHARED_CELL,
                max_cow_shared_files: MAX_COW_SHARED_FILES_CEILING,
            },
            Self::SystemTrunk => ProjectionBudgetPolicy {
                tier: self,
                allow_full_in_strict: true,
                require_human_for_full: false,
                max_writable_files: MAX_TRUNK_MATERIALIZED_FILES_CEILING,
                soft_warn_writable_files: MAX_TRUNK_MATERIALIZED_FILES_CEILING,
                max_sparse_root_shared: MAX_TRUNK_MATERIALIZED_FILES_CEILING,
                max_cow_shared_files: MAX_TRUNK_MATERIALIZED_FILES_CEILING,
            },
        }
    }

    /// Compiled SSOT commit batch upper and lower bounds for this tier (+50% add ELOC).
    #[must_use]
    pub const fn default_batch_policy(self) -> TierBatchPolicy {
        match self {
            Self::SubAgent => TierBatchPolicy {
                tier: self,
                min_batch_files: 1,
                max_batch_files: MAX_BATCH_FILES_SUBAGENT,
                max_batch_refactor_files: MAX_BATCH_REFACTOR_FILES_SUBAGENT,
                max_batch_add_eloc: MAX_BATCH_ADD_ELOC_SUBAGENT,
                max_batch_refactor_add_eloc: MAX_BATCH_REFACTOR_ADD_ELOC_SUBAGENT,
                max_batch_del_eloc: MAX_BATCH_DEL_ELOC_SUBAGENT,
                admission_turnover_cap: ADMISSION_CAP_SUBAGENT,
                max_batch_payload_bytes: MAX_BATCH_PAYLOAD_BYTES_SUBAGENT,
                max_consecutive_micro_commits: MAX_CONSECUTIVE_MICRO_COMMITS,
            },
            Self::AgentCard => TierBatchPolicy {
                tier: self,
                min_batch_files: 1,
                max_batch_files: MAX_BATCH_FILES_CARD,
                max_batch_refactor_files: MAX_BATCH_REFACTOR_FILES_CARD,
                max_batch_add_eloc: MAX_BATCH_ADD_ELOC_CARD,
                max_batch_refactor_add_eloc: MAX_BATCH_REFACTOR_ADD_ELOC_CARD,
                max_batch_del_eloc: MAX_BATCH_DEL_ELOC_CARD,
                admission_turnover_cap: ADMISSION_CAP_CARD,
                max_batch_payload_bytes: MAX_BATCH_PAYLOAD_BYTES_CARD,
                max_consecutive_micro_commits: MAX_CONSECUTIVE_MICRO_COMMITS,
            },
            Self::IntegrationCell | Self::SystemTrunk => TierBatchPolicy {
                tier: self,
                min_batch_files: 1,
                max_batch_files: MAX_BATCH_FILES_CELL,
                max_batch_refactor_files: MAX_BATCH_REFACTOR_FILES_CELL,
                max_batch_add_eloc: MAX_BATCH_ADD_ELOC_CELL,
                max_batch_refactor_add_eloc: MAX_BATCH_REFACTOR_ADD_ELOC_CELL,
                max_batch_del_eloc: MAX_BATCH_DEL_ELOC_CELL,
                admission_turnover_cap: ADMISSION_CAP_CELL,
                max_batch_payload_bytes: MAX_BATCH_PAYLOAD_BYTES_CELL,
                max_consecutive_micro_commits: MAX_CONSECUTIVE_MICRO_COMMITS,
            },
        }
    }
}

pub(super) fn to_tenths_u32(val: f64) -> u32 {
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    let rounded = (val * 10.0).round();
    if rounded >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        rounded as u32
    }
}
