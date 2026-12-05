//! Module: fg-algorithms — Online Quality Drift & Change-Point Monitor
//! File Path: crates/fg-algorithms/src/scoring/quant_risk/drift.rs
//! Architecture Role: Pure-Rust zero-allocation Page-Hinkley downward quality drift detector
//!   and Exponentially Weighted Moving Average (EWMA) control chart (`LCL`/`UCL`).
//! Dependencies & Triggers: Pairs with `quant_risk::adrq_stats`; zero external crate deps.
//! Responsibilities: Detect statistically significant downward regime shifts in historical quality
//!   trajectories using strict chronological order.
//! Exit Semantics & Design Rationale: O(N) single-pass stack-only computation with Welford variance.

use crate::scoring::round_two;

const MIN_STD_FLOOR: f64 = 0.05;

/// Hyperparameters controlling online Page-Hinkley and EWMA drift monitoring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageHinkleyConfig {
    /// Allowable slack magnitude $\delta > 0$ before drift accumulates.
    pub delta: f64,
    /// Detection threshold $\lambda > 0$ for the cumulative Page-Hinkley statistic.
    pub lambda: f64,
    /// Minimum finite observations required before signaling a shift.
    pub min_samples: usize,
    /// EWMA smoothing constant $\alpha \in (0, 1]$.
    pub ewma_alpha: f64,
    /// Control-limit sigma multiplier $k > 0$ for `[LCL, UCL]`.
    pub ewma_sigma_k: f64,
}

impl Default for PageHinkleyConfig {
    fn default() -> Self {
        Self {
            delta: 0.25,
            lambda: 3.5,
            min_samples: 4,
            ewma_alpha: 0.3,
            ewma_sigma_k: 2.0,
        }
    }
}

/// Output summary produced by [`evaluate_quality_drift`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftReport {
    /// True when the cumulative downward Page-Hinkley statistic exceeds `lambda`.
    pub drift_detected: bool,
    /// Maximum cumulative downward Page-Hinkley statistic observed across valid samples.
    pub ph_statistic: f64,
    /// Zero-based index into `scores` where downward drift first triggered, if any.
    pub change_point_index: Option<usize>,
    /// Final smoothed EWMA score level.
    pub ewma_latest: f64,
    /// Lower EWMA control limit (`mean - k * std * sqrt(alpha / (2 - alpha))`).
    pub ewma_lcl: f64,
    /// Upper EWMA control limit (`mean + k * std * sqrt(alpha / (2 - alpha))`).
    pub ewma_ucl: f64,
    /// Count of finite scores included in the analysis.
    pub sample_count: usize,
}

/// Evaluates chronological `scores` for sustained quality regression via the downward
/// Page-Hinkley sequential change-point test and EWMA control bounds.
#[must_use]
pub fn evaluate_quality_drift(scores: &[f64], config: &PageHinkleyConfig) -> DriftReport {
    let alpha = if config.ewma_alpha.is_finite() {
        config.ewma_alpha.clamp(0.01, 1.0)
    } else {
        0.3
    };
    let delta = if config.delta.is_finite() && config.delta >= 0.0 {
        config.delta
    } else {
        0.25
    };
    let lambda = if config.lambda.is_finite() && config.lambda > 0.0 {
        config.lambda
    } else {
        3.5
    };
    let sigma_k = if config.ewma_sigma_k.is_finite() && config.ewma_sigma_k > 0.0 {
        config.ewma_sigma_k
    } else {
        2.0
    };

    let mut sample_count = 0usize;
    let mut running_mean = 0.0_f64;
    let mut m2 = 0.0_f64;
    let mut ewma = 0.0_f64;

    // For downward regression detection we track upper-running cumulative deficit:
    // U_t = sum_{i=1..t} (running_mean_i - x_i - delta), M_t = min_{0 <= k <= t} U_k, PH_t = U_t - M_t.
    let mut cum_u = 0.0_f64;
    let mut min_u = 0.0_f64;
    let mut max_ph = 0.0_f64;
    let mut change_point: Option<usize> = None;

    for (raw_idx, &score) in scores.iter().enumerate() {
        if !score.is_finite() {
            continue;
        }
        sample_count += 1;
        if sample_count == 1 {
            running_mean = score;
            ewma = score;
            continue;
        }
        let d1 = score - running_mean;
        running_mean += d1 / (sample_count as f64);
        let d2 = score - running_mean;
        m2 += d1 * d2;

        ewma = alpha * score + (1.0 - alpha) * ewma;
        cum_u += (running_mean - score) - delta;
        if cum_u < min_u {
            min_u = cum_u;
        }
        let ph = (cum_u - min_u).max(0.0);
        if ph > max_ph {
            max_ph = ph;
        }
        if sample_count >= config.min_samples.max(2) && ph > lambda && change_point.is_none() {
            change_point = Some(raw_idx);
        }
    }

    if sample_count == 0 {
        return DriftReport {
            drift_detected: false,
            ph_statistic: 0.0,
            change_point_index: None,
            ewma_latest: 0.0,
            ewma_lcl: 0.0,
            ewma_ucl: 0.0,
            sample_count: 0,
        };
    }

    let std_dev = if sample_count > 1 {
        (m2 / ((sample_count - 1) as f64)).max(0.0).sqrt()
    } else {
        0.0
    };
    let sigma_ewma = std_dev.max(MIN_STD_FLOOR) * (alpha / (2.0 - alpha)).sqrt();
    let half_band = sigma_k * sigma_ewma;

    DriftReport {
        drift_detected: change_point.is_some(),
        ph_statistic: round_two(max_ph),
        change_point_index: change_point,
        ewma_latest: round_two(ewma),
        ewma_lcl: round_two((running_mean - half_band).clamp(0.0, 100.0)),
        ewma_ucl: round_two((running_mean + half_band).clamp(0.0, 100.0)),
        sample_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stationary_series_stays_within_control_band_without_drift() {
        let scores = [95.0, 94.8, 95.2, 95.1, 94.9, 95.0, 95.1];
        let report = evaluate_quality_drift(&scores, &PageHinkleyConfig::default());
        assert!(!report.drift_detected);
        assert_eq!(report.change_point_index, None);
        assert!(report.ewma_latest >= report.ewma_lcl && report.ewma_latest <= report.ewma_ucl);
    }

    #[test]
    fn sustained_quality_drop_triggers_page_hinkley_change_point() {
        let scores = [96.0, 96.1, 95.9, 96.0, 86.0, 84.5, 83.0];
        let report = evaluate_quality_drift(&scores, &PageHinkleyConfig::default());
        assert!(report.drift_detected);
        assert!(report.change_point_index.is_some());
        assert!(report.ph_statistic > 3.5);
    }
}
