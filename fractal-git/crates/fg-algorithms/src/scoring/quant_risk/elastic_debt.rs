//! Module: fg-algorithms — Scale- & Health-Aware Elastic Debt Budget Engine
//! File Path: crates/fg-algorithms/src/scoring/quant_risk/elastic_debt.rs
//! Architecture Role: Pure-Rust implementation of the workspace elastic technical-debt governor
//!   (`auto-refactor/src/core/intelligence/elastic-debt-budget.ts`) with square-root scale
//!   elasticity and health-damped transition envelopes.
//! Dependencies & Triggers: Consumed by audit scoring and promotion governance.
//! Responsibilities: Compute dynamic tier debt caps and composite weighted debt growth verdicts.
//! Exit Semantics & Design Rationale: Zero heap allocations and deterministic integer caps.

use crate::scoring::round_two;

const REFERENCE_FILE_SCALE: f64 = 200.0;
const WEIGHT_CRITICAL: f64 = 10.0;
const WEIGHT_HIGH: f64 = 3.0;
const WEIGHT_MEDIUM: f64 = 1.0;
const WEIGHT_LOW: f64 = 0.2;

/// Technical debt finding counts partitioned into severity tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DebtTierCounts {
    /// Blocking critical security/architecture debt items.
    pub critical: usize,
    /// High-priority complexity/debt items.
    pub high: usize,
    /// Medium-priority maintainability/hygiene debt items.
    pub medium: usize,
    /// Informational low-priority items.
    pub low: usize,
}

impl DebtTierCounts {
    /// Computes weighted debt pressure (`10*critical + 3*high + 1*medium + 0.2*low`).
    #[must_use]
    pub fn weighted_score(self) -> f64 {
        let raw = (self.critical as f64) * WEIGHT_CRITICAL
            + (self.high as f64) * WEIGHT_HIGH
            + (self.medium as f64) * WEIGHT_MEDIUM
            + (self.low as f64) * WEIGHT_LOW;
        round_two(raw)
    }
}

/// Configuration for elastic debt budget scaling by file count and composite health.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElasticDebtBudgetConfig {
    /// Base allowance for critical items before scaling (default `2`).
    pub base_critical: usize,
    /// Base allowance for high items before scaling (default `5`).
    pub base_high: usize,
    /// Base allowance for medium items before scaling (default `100`).
    pub base_medium: usize,
    /// Base allowance for low items before scaling (default `500`).
    pub base_low: usize,
    /// Total source files scanned for $\sqrt{N / 200}$ scale normalization.
    pub total_files: usize,
    /// Current project composite health score in `[0.0, 100.0]`.
    pub composite_score: f64,
    /// Maximum permissible net weighted debt growth over baseline.
    pub max_weighted_growth: f64,
    /// Whether evaluation inspects cumulative snapshot stock (`true`) vs incremental delta (`false`).
    pub cumulative: bool,
}

impl Default for ElasticDebtBudgetConfig {
    fn default() -> Self {
        Self {
            base_critical: 2,
            base_high: 5,
            base_medium: 100,
            base_low: 500,
            total_files: 200,
            composite_score: 90.0,
            max_weighted_growth: 50.0,
            cumulative: false,
        }
    }
}

/// Arbitration outcome produced by [`evaluate_elastic_debt_budget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElasticDebtVerdict {
    /// Zero critical, high, and net weighted debt growth observed.
    PermittedZeroDebt,
    /// Debt lies cleanly inside the scale- and health-calibrated elastic envelope.
    PermittedElastic,
    /// One or more tiers or net weighted growth breached the dynamic envelope.
    BlockedExceededBudget,
}

/// Complete quantitative evaluation of elastic debt limits vs observed delta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElasticDebtEvaluation {
    /// True when the candidate state stays within every tier limit and growth budget.
    pub is_within_budget: bool,
    /// Canonical arbitration verdict (`PermittedZeroDebt`, `PermittedElastic`, or `BlockedExceededBudget`).
    pub verdict: ElasticDebtVerdict,
    /// Dynamic scaled limits computed for each tier.
    pub dynamic_limits: DebtTierCounts,
    /// Non-negative delta additions over baseline counts.
    pub delta_debt: DebtTierCounts,
    /// Observed weighted debt score.
    pub weighted_debt_score: f64,
    /// Weighted growth above baseline (floored at `0.0`).
    pub weighted_growth: f64,
    /// Square-root file scale multiplier $\max(1.0, \text{round}_2(\sqrt{N / 200}))$.
    pub scale_factor: f64,
    /// Health-tier elasticity multiplier (`0.4` .. `1.25`).
    pub health_elasticity_factor: f64,
}

fn health_elasticity(composite_score: f64) -> f64 {
    if !composite_score.is_finite() {
        return 0.4;
    }
    if composite_score >= 98.0 {
        1.25
    } else if composite_score >= 95.0 {
        1.1
    } else if composite_score >= 90.0 {
        1.0
    } else if composite_score >= 80.0 {
        0.7
    } else {
        0.4
    }
}

fn scale_tier_limit(base: usize, combined_factor: f64, min_floor: usize) -> usize {
    let scaled = ((base as f64) * combined_factor).floor();
    let bounded = if scaled.is_finite() && scaled >= 0.0 {
        scaled as usize
    } else {
        min_floor
    };
    bounded.max(min_floor)
}

/// Evaluates observed tiered debt against baseline counts under scale-aware elastic budgets.
#[must_use]
pub fn evaluate_elastic_debt_budget(
    observed: DebtTierCounts,
    baseline: DebtTierCounts,
    config: &ElasticDebtBudgetConfig,
) -> ElasticDebtEvaluation {
    let raw_scale = ((config.total_files.max(1) as f64) / REFERENCE_FILE_SCALE).sqrt();
    let scale_factor = round_two(raw_scale).max(1.0);
    let health_factor = health_elasticity(config.composite_score);
    let combined = scale_factor * health_factor;

    let base_med = if config.cumulative {
        config
            .base_medium
            .max((config.total_files.saturating_mul(3)) / 2)
    } else {
        config.base_medium
    };
    let base_low = if config.cumulative {
        config.base_low.max(config.total_files.saturating_mul(10))
    } else {
        config.base_low
    };
    let dynamic_limits = DebtTierCounts {
        critical: scale_tier_limit(config.base_critical, combined, 1),
        high: scale_tier_limit(config.base_high, combined, 2),
        medium: scale_tier_limit(base_med, combined, 10),
        low: scale_tier_limit(base_low, combined, 50),
    };

    let delta_debt = DebtTierCounts {
        critical: observed.critical.saturating_sub(baseline.critical),
        high: observed.high.saturating_sub(baseline.high),
        medium: observed.medium.saturating_sub(baseline.medium),
        low: observed.low.saturating_sub(baseline.low),
    };

    let weighted_debt_score = observed.weighted_score();
    let weighted_growth = round_two((weighted_debt_score - baseline.weighted_score()).max(0.0));
    let growth_cap = if config.cumulative {
        config
            .max_weighted_growth
            .max(dynamic_limits.weighted_score())
    } else {
        config.max_weighted_growth * combined
    };

    let tier_ok = delta_debt.critical <= dynamic_limits.critical
        && delta_debt.high <= dynamic_limits.high
        && delta_debt.medium <= dynamic_limits.medium
        && delta_debt.low <= dynamic_limits.low;
    let is_within_budget = tier_ok && weighted_growth <= growth_cap;

    let verdict = if !is_within_budget {
        ElasticDebtVerdict::BlockedExceededBudget
    } else if delta_debt.critical == 0 && delta_debt.high == 0 && weighted_growth <= 0.0 {
        ElasticDebtVerdict::PermittedZeroDebt
    } else {
        ElasticDebtVerdict::PermittedElastic
    };

    ElasticDebtEvaluation {
        is_within_budget,
        verdict,
        dynamic_limits,
        delta_debt,
        weighted_debt_score,
        weighted_growth,
        scale_factor,
        health_elasticity_factor: health_factor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_healthy_repo_scales_allowance_without_false_block() {
        let base = DebtTierCounts {
            critical: 0,
            high: 4,
            medium: 20,
            low: 100,
        };
        let obs = DebtTierCounts {
            critical: 1,
            high: 6,
            medium: 28,
            low: 112,
        };
        let eval = evaluate_elastic_debt_budget(
            obs,
            base,
            &ElasticDebtBudgetConfig {
                total_files: 800,
                composite_score: 98.2,
                ..ElasticDebtBudgetConfig::default()
            },
        );
        assert_eq!(eval.scale_factor, 2.0);
        assert_eq!(eval.health_elasticity_factor, 1.25);
        assert!(eval.is_within_budget);
        assert_eq!(eval.verdict, ElasticDebtVerdict::PermittedElastic);
    }

    #[test]
    fn critical_spike_blocks_excess_debt() {
        let eval = evaluate_elastic_debt_budget(
            DebtTierCounts {
                critical: 12,
                ..DebtTierCounts::default()
            },
            DebtTierCounts::default(),
            &ElasticDebtBudgetConfig::default(),
        );
        assert!(!eval.is_within_budget);
        assert_eq!(eval.verdict, ElasticDebtVerdict::BlockedExceededBudget);
    }
}
