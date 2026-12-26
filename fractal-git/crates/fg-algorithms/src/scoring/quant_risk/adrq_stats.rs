//! Module: fg-algorithms — ADR-Q Inequality, Entropy & Stochastic Reversion Stats
//! File Path: crates/fg-algorithms/src/scoring/quant_risk/adrq_stats.rs
//! Architecture Role: Evaluates debt spatial Gini (`dsi`), rule-family Shannon entropy (`rcd`),
//!   Ornstein-Uhlenbeck reversion half-life (`ehl`), and complexity excess kurtosis (`cc_kurtosis`).
//! Dependencies & Triggers: Pairs with `adrq_ratios`; exports `AdrqRiskReport`, `AdrqInputs`, and
//!   `evaluate_adrq_risk`.
//! Responsibilities: Combine time-series ratios and distributional risk dispersion metrics.
//! Exit Semantics & Design Rationale: Zero panics; bounded inputs guard division-by-zero cleanly.

use crate::scoring::quant_risk::adrq_ratios::{compute_rcr, compute_risk_ratios};
use crate::scoring::round_two;

const EPSILON_FLOAT: f64 = 1e-6;
const MIN_RISK_SAMPLE_SIZE: usize = 3;
const MAX_RISK_WINDOW_SIZE: usize = 500;
const MIN_KURTOSIS_SAMPLES: usize = 4;
const NORMAL_KURTOSIS: f64 = 3.0;

/// Quantitative risk ledger outputs (`ADR-Q` 8 metrics).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdrqRiskReport {
    pub rcr: f64,
    pub erq: f64,
    pub ddr: f64,
    pub edb95: f64,
    pub ptd: f64,
    pub dsi: f64,
    pub rcd: f64,
    pub ehl: f64,
    pub cc_kurtosis: f64,
}

/// Inputs required to evaluate full ADR-Q risk ledger cleanly without allocating.
#[derive(Debug, Clone, Copy)]
pub struct AdrqInputs<'a> {
    pub file_debts: &'a [f64],
    pub family_counts: &'a [usize],
    pub history_scores: &'a [f64],
    pub complexity_samples: &'a [f64],
    pub refactoring_yield_minutes: Option<f64>,
    pub debt_accrual_minutes: Option<f64>,
}

/// Computes the 8-metric ADR-Q quantitative risk report.
#[must_use]
pub fn evaluate_adrq_risk(inputs: &AdrqInputs<'_>) -> AdrqRiskReport {
    let rcr = compute_rcr(
        inputs.file_debts,
        inputs.refactoring_yield_minutes,
        inputs.debt_accrual_minutes,
    );
    let (erq, ddr, edb95, ptd) = compute_risk_ratios(inputs.history_scores);
    AdrqRiskReport {
        rcr,
        erq,
        ddr,
        edb95,
        ptd,
        dsi: compute_gini(inputs.file_debts),
        rcd: compute_normalized_category_entropy(inputs.family_counts),
        ehl: compute_ou_half_life(inputs.history_scores),
        cc_kurtosis: compute_excess_kurtosis(inputs.complexity_samples),
    }
}

fn compute_gini_from_slice(slice: &mut [f64]) -> f64 {
    let total: f64 = slice.iter().copied().sum();
    if slice.is_empty() || total <= 0.0 {
        return 0.0;
    }
    slice.sort_by(f64::total_cmp);
    let count = slice.len();
    let mut numerator = 0.0_f64;
    for (idx, val) in slice.iter().enumerate() {
        let weight = 2.0 * ((idx + 1) as f64) - (count as f64) - 1.0;
        numerator += weight * val;
    }
    round_two(numerator / ((count as f64) * total)).clamp(0.0, 1.0)
}

fn compute_gini(values: &[f64]) -> f64 {
    const STACK_GINI_CAP: usize = 256;
    if values.len() <= STACK_GINI_CAP {
        let mut stack_buf = [0.0_f64; STACK_GINI_CAP];
        let mut count = 0usize;
        for &val in values {
            if val.is_finite() && val >= 0.0 {
                stack_buf[count] = val;
                count += 1;
            }
        }
        return compute_gini_from_slice(&mut stack_buf[..count]);
    }
    let mut sorted: Vec<f64> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect();
    compute_gini_from_slice(&mut sorted)
}

fn compute_normalized_category_entropy(counts: &[usize]) -> f64 {
    let (mut active, mut total) = (0usize, 0.0_f64);
    for &c in counts {
        if c > 0 {
            active += 1;
            total += c as f64;
        }
    }
    if active <= 1 || total <= 0.0 {
        return 0.0;
    }
    let shannon: f64 = counts
        .iter()
        .copied()
        .filter(|&c| c > 0)
        .map(|c| {
            let prob = (c as f64) / total;
            -prob * prob.log2()
        })
        .sum();
    let max_shannon = (active as f64).log2();
    if max_shannon <= 0.0 {
        0.0
    } else {
        round_two(shannon / max_shannon).clamp(0.0, 1.0)
    }
}

fn compute_ou_half_life(scores: &[f64]) -> f64 {
    let mut pair_count = 0usize;
    let (mut sum_prev, mut sum_cur) = (0.0_f64, 0.0_f64);
    for idx in 1..scores.len() {
        let (prev, cur) = (scores[idx - 1], scores[idx]);
        if prev.is_finite() && cur.is_finite() {
            pair_count += 1;
            sum_prev += prev;
            sum_cur += cur;
        }
    }
    if pair_count + 1 < MIN_RISK_SAMPLE_SIZE {
        return 1.0;
    }
    let mean_prev = sum_prev / (pair_count as f64);
    let mean_cur = sum_cur / (pair_count as f64);
    let (mut cov_xy, mut var_x) = (0.0_f64, 0.0_f64);
    for idx in 1..scores.len() {
        let (prev, cur) = (scores[idx - 1], scores[idx]);
        if prev.is_finite() && cur.is_finite() {
            let dx = prev - mean_prev;
            let dy = cur - mean_cur;
            cov_xy += dx * dy;
            var_x += dx * dx;
        }
    }
    if var_x < EPSILON_FLOAT {
        return 1.0;
    }
    let phi = cov_xy / var_x;
    if phi <= 0.0 {
        return 1.0;
    }
    let theta = -(phi.clamp(0.01, 0.999)).ln();
    round_two(2.0_f64.ln() / theta).clamp(0.1, MAX_RISK_WINDOW_SIZE as f64)
}

fn compute_excess_kurtosis(values: &[f64]) -> f64 {
    let mut count = 0usize;
    let mut sum = 0.0_f64;
    for &val in values {
        if val.is_finite() {
            sum += val;
            count += 1;
        }
    }
    if count < MIN_KURTOSIS_SAMPLES {
        return 0.0;
    }
    let n = count as f64;
    let mean = sum / n;
    let (mut second, mut fourth) = (0.0_f64, 0.0_f64);
    for &val in values {
        if val.is_finite() {
            let diff = val - mean;
            let diff_sq = diff * diff;
            second += diff_sq;
            fourth += diff_sq * diff_sq;
        }
    }
    let var = second / n;
    if var < EPSILON_FLOAT {
        return 0.0;
    }
    let g2 = (fourth / n) / (var * var) - NORMAL_KURTOSIS;
    let fisher = ((n - 1.0) / ((n - 2.0) * (n - 3.0))) * ((n + 1.0) * g2 + 6.0);
    round_two(fisher)
}
