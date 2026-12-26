//! Module: fg-algorithms — ADR-Q Return, Volatility & Tail Drawdown Ratios
//! File Path: crates/fg-algorithms/src/scoring/quant_risk/adrq_ratios.rs
//! Architecture Role: Evaluates Refactoring Coverage Ratio (`rcr`), Sharpe/Sortino quality
//!   ratios (`erq`, `ddr`), parametric VaR 95% (`edb95`), and peak-to-trough drawdown (`ptd`).
//! Dependencies & Triggers: Consumed by `quant_risk::adrq_stats`.
//! Responsibilities: Compute time-series quality stability indicators parity-matched with TS model.
//! Exit Semantics & Design Rationale: Bounded sliding window caps complexity at linear cost.

use fg_core::Z_SCORE_90;

use crate::scoring::round_two;

const RATIO_SATURATION_CEILING: f64 = 100.0;
const EPSILON_FLOAT: f64 = 1e-6;
const MIN_RISK_DEV_EPSILON: f64 = 0.01;
const MIN_RISK_SAMPLE_SIZE: usize = 3;
const RISK_WINDOW_SIZE: usize = 50;
const PERCENT_SCALE: f64 = 100.0;
const LOSS_STEP_CAP: usize = RISK_WINDOW_SIZE;

/// Parametric, Cornish-Fisher skewness/kurtosis-adjusted tail risk, and empirical CVaR-95 summary.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TailRiskEnvelope {
    /// Gaussian one-sided 95% score loss bound (`VaR-95`).
    pub edb95_gaussian: f64,
    /// Cornish-Fisher higher-moment adjusted 95% score loss bound (`VaR-95 CF`).
    pub edb95_cornish_fisher: f64,
    /// Empirical Expected Shortfall (`CVaR-95`): average loss across worst 5% score deltas.
    pub cvar95: f64,
    /// Peak-to-trough percentage drawdown across the evaluated score series.
    pub ptd: f64,
}

pub(crate) fn compute_rcr(
    file_debts: &[f64],
    yield_min: Option<f64>,
    accrual_min: Option<f64>,
) -> f64 {
    if yield_min.is_none() && accrual_min.is_none() {
        return 0.0;
    }
    let debt_sum: f64 = file_debts
        .iter()
        .copied()
        .filter(|d| d.is_finite() && *d > 0.0)
        .sum();
    let drag_minutes = debt_sum * 0.08;
    let safe_yield = yield_min.unwrap_or(0.0).max(0.0);
    let safe_accrual = accrual_min.unwrap_or(0.0).max(0.0);
    let raw = if safe_accrual > 0.0 {
        safe_yield / (safe_accrual + EPSILON_FLOAT)
    } else if safe_yield > 0.0 {
        safe_yield / drag_minutes.max(1.0)
    } else {
        1.0
    };
    round_two(raw.min(RATIO_SATURATION_CEILING))
}

fn scale_excess_ratio(excess: f64, deviation: f64) -> f64 {
    if deviation < EPSILON_FLOAT {
        if excess > 0.0 {
            round_two(excess / MIN_RISK_DEV_EPSILON)
        } else {
            0.0
        }
    } else {
        round_two((excess / deviation).clamp(0.0, RATIO_SATURATION_CEILING))
    }
}

pub(crate) fn compute_risk_ratios(history_scores: &[f64]) -> (f64, f64, f64, f64) {
    if history_scores.len() < MIN_RISK_SAMPLE_SIZE {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let window_start = history_scores.len().saturating_sub(RISK_WINDOW_SIZE);
    let samples = &history_scores[window_start..];
    let (mut sum, mut finite_count) = (0.0_f64, 0usize);
    for &val in samples {
        if val.is_finite() {
            sum += val;
            finite_count += 1;
        }
    }
    if finite_count < MIN_RISK_SAMPLE_SIZE {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let baseline = compute_fifth_percentile_baseline(samples);
    let mean = sum / (finite_count as f64);
    let (mut sum_var, mut sum_down) = (0.0_f64, 0.0_f64);
    for &score in samples {
        if score.is_finite() {
            let diff = score - mean;
            sum_var += diff * diff;
            let down = (score - baseline).min(0.0);
            sum_down += down * down;
        }
    }
    let std_dev = (sum_var / ((finite_count - 1) as f64)).sqrt();
    let downside_dev = (sum_down / (finite_count as f64)).sqrt();
    let excess = mean - baseline;
    let tail = compute_tail_risk_envelope(samples);
    (
        scale_excess_ratio(excess, std_dev),
        scale_excess_ratio(excess, downside_dev),
        tail.edb95_gaussian,
        tail.ptd,
    )
}

fn compute_fifth_percentile_baseline(samples: &[f64]) -> f64 {
    let mut stack_buf = [0.0_f64; RISK_WINDOW_SIZE];
    let mut count = 0usize;
    for &val in samples {
        if val.is_finite() && count < RISK_WINDOW_SIZE {
            stack_buf[count] = val;
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    let slice = &mut stack_buf[..count];
    slice.sort_by(f64::total_cmp);
    if count < MIN_RISK_SAMPLE_SIZE {
        let total: f64 = slice.iter().copied().sum();
        return round_two(total / (count as f64));
    }
    let rank = 0.05 * ((count - 1) as f64);
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    let weight = rank - (lower as f64);
    round_two(slice[lower] + weight * (slice[upper] - slice[lower]))
}

/// Evaluates Gaussian VaR-95, Cornish-Fisher skewness/kurtosis-adjusted VaR-95,
/// empirical Expected Shortfall (`CVaR-95`), and peak-to-trough drawdown with zero heap allocs.
#[must_use]
pub fn compute_tail_risk_envelope(samples: &[f64]) -> TailRiskEnvelope {
    let window_start = samples.len().saturating_sub(RISK_WINDOW_SIZE);
    let window = &samples[window_start..];
    if window.len() < 2 {
        return TailRiskEnvelope::default();
    }

    let mut peak: Option<f64> = None;
    let mut max_dd = 0.0_f64;
    let mut losses = [0.0_f64; LOSS_STEP_CAP];
    let mut loss_count = 0usize;
    let mut delta_sum = 0.0_f64;
    let mut prev_finite: Option<f64> = None;

    for &cur in window {
        if !cur.is_finite() {
            prev_finite = None;
            continue;
        }
        let pk = match peak {
            Some(prev_pk) if cur <= prev_pk => prev_pk,
            _ => cur,
        };
        peak = Some(pk);
        if pk > 0.0 {
            max_dd = max_dd.max(((pk - cur) / pk) * PERCENT_SCALE);
        }
        if let Some(prev) = prev_finite {
            let delta = cur - prev;
            delta_sum += delta;
            if loss_count < LOSS_STEP_CAP {
                losses[loss_count] = (-delta).max(0.0);
                loss_count += 1;
            }
        }
        prev_finite = Some(cur);
    }

    let ptd = round_two(max_dd);
    if loss_count < 2 {
        return TailRiskEnvelope {
            ptd,
            ..TailRiskEnvelope::default()
        };
    }

    let n_f = loss_count as f64;
    let delta_mean = delta_sum / n_f;
    let (mut m2, mut m3, mut m4) = (0.0_f64, 0.0_f64, 0.0_f64);
    prev_finite = None;
    for &cur in window {
        if !cur.is_finite() {
            prev_finite = None;
            continue;
        }
        if let Some(prev) = prev_finite {
            let dev = (cur - prev) - delta_mean;
            let d2 = dev * dev;
            m2 += d2;
            m3 += d2 * dev;
            m4 += d2 * d2;
        }
        prev_finite = Some(cur);
    }

    let delta_std = (m2 / ((loss_count - 1) as f64)).max(0.0).sqrt();
    let var_pop = (m2 / n_f).max(0.0);
    let edb95_gaussian = round_two(-(delta_mean - Z_SCORE_90 * delta_std)).max(0.0);

    let edb95_cornish_fisher = if var_pop > EPSILON_FLOAT && delta_std > EPSILON_FLOAT {
        let sigma_pop = var_pop.sqrt();
        let skew = ((m3 / n_f) / (sigma_pop * sigma_pop * sigma_pop)).clamp(-3.0, 3.0);
        let ex_kurt = ((m4 / n_f) / (var_pop * var_pop) - 3.0).clamp(-2.0, 6.0);
        // Apply Cornish-Fisher expansion on left-tail quantile z_left = -Z_SCORE_90.
        let z = -Z_SCORE_90;
        let z2 = z * z;
        let z3 = z2 * z;
        let z_cf = z + ((z2 - 1.0) / 6.0) * skew + ((z3 - 3.0 * z) / 24.0) * ex_kurt
            - ((2.0 * z3 - 5.0 * z) / 36.0) * (skew * skew);
        round_two(-(delta_mean + z_cf * delta_std)).max(0.0)
    } else {
        edb95_gaussian
    };

    let loss_slice = &mut losses[..loss_count];
    loss_slice.sort_by(|a, b| b.total_cmp(a));
    let tail_count = ((n_f * 0.05).ceil() as usize).clamp(1, loss_count);
    let tail_sum: f64 = loss_slice[..tail_count].iter().copied().sum();
    let cvar95 = round_two(tail_sum / (tail_count as f64));

    TailRiskEnvelope {
        edb95_gaussian,
        edb95_cornish_fisher,
        cvar95,
        ptd,
    }
}
