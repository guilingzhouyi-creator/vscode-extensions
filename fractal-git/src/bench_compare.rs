//! Module: fractal-git — Benchmark Baseline Comparison & Metric Construction
//! File Path: src/bench_compare.rs
//! Architecture Role: Submodule of `bench` implementing `compare_with_baseline`, noise-floor
//!   scaling, profile compatibility guards, and metric averaging calculations.
//! Dependencies & Triggers: Consumed by `src/bench.rs`, `src/bench/guard.rs`, and `taxis bench`.
//! Responsibilities: Enforce TB-REGRESSION baseline verification without false jitter trips.
//! Exit Semantics & Design Rationale: Deterministic pure comparison with exhaustive mismatch reporting.

use std::time::Duration;

use super::{BaselineComparisonVerdict, BenchmarkMetric, BenchmarkProfile, TaxisBenchmarkSuite};

impl TaxisBenchmarkSuite {
    /// Compares this benchmark suite against a baseline, returning violations
    /// if regression > tolerance_pct.
    ///
    /// Three ways to fail, and all three are reported rather than short-circuited so one run tells
    /// the whole story:
    ///
    /// 1. a metric is slower than the baseline beyond tolerance *and* beyond its own noise scale;
    /// 2. a metric has no baseline entry at all, so the ratchet cannot speak about it;
    /// 3. the baseline came from a different build profile, which makes every ratio meaningless.
    pub fn compare_with_baseline(
        &self,
        baseline: &TaxisBenchmarkSuite,
        tolerance_pct: f64,
    ) -> BaselineComparisonVerdict {
        let mut passed = true;
        let mut regressions = Vec::new();
        let mut improvements = Vec::new();
        let mut unbaselined = Vec::new();
        let profile_mismatch = Self::describe_profile_mismatch(self.profile, baseline.profile);
        if profile_mismatch.is_some() {
            passed = false;
        }

        for current in &self.metrics {
            let Some(base) = baseline
                .metrics
                .iter()
                .find(|metric| metric.name == current.name)
            else {
                passed = false;
                unbaselined.push(current.name.clone());
                continue;
            };
            // A zero baseline can never be exceeded in ratio terms, so it silently disables the
            // ratchet for that metric. Report it instead of pretending it was checked.
            if base.avg_latency_ns == 0 {
                passed = false;
                unbaselined.push(current.name.clone());
                continue;
            }

            let max_allowed_ns =
                (base.avg_latency_ns as f64 * (1.0 + tolerance_pct / 100.0)) as u64;
            let noise_ns = Self::noise_threshold_ns(current, base, tolerance_pct);
            if current.avg_latency_ns > max_allowed_ns
                && current.avg_latency_ns.saturating_sub(base.avg_latency_ns) > noise_ns
            {
                passed = false;
                Self::push_regression_entry(
                    &mut regressions,
                    (current, base),
                    (max_allowed_ns, tolerance_pct, noise_ns),
                );
            } else if (current.avg_latency_ns as f64) < (base.avg_latency_ns as f64 * 0.8) {
                Self::push_improvement_entry(&mut improvements, current, base);
            }
        }

        BaselineComparisonVerdict {
            passed,
            regressions,
            improvements,
            unbaselined,
            profile_mismatch,
        }
    }

    #[cold]
    fn push_regression_entry(
        regressions: &mut Vec<String>,
        metrics: (&BenchmarkMetric, &BenchmarkMetric),
        limits: (u64, f64, u64),
    ) {
        let (current, base) = metrics;
        let (max_allowed_ns, tolerance_pct, noise_ns) = limits;
        regressions.push(format!(
            "{}: current {} ns > baseline {} ns (max allowed: {} ns, +{:.1}%, noise floor {} ns)",
            current.name,
            current.avg_latency_ns,
            base.avg_latency_ns,
            max_allowed_ns,
            tolerance_pct,
            noise_ns
        ));
    }

    fn push_improvement_entry(
        improvements: &mut Vec<String>,
        current: &BenchmarkMetric,
        base: &BenchmarkMetric,
    ) {
        improvements.push(format!(
            "{}: current {} ns improved vs baseline {} ns (-{:.1}%)",
            current.name,
            current.avg_latency_ns,
            base.avg_latency_ns,
            (1.0 - current.avg_latency_ns as f64 / base.avg_latency_ns as f64) * 100.0
        ));
    }

    /// Derives the minimum absolute change worth calling a regression for one metric.
    ///
    /// A single fixed floor cannot serve both a 2 ns cutoff test and a 32 µs guard: 3000 ns either
    /// hides a 100x regression on the former or is meaningless for the latter. This scales the
    /// threshold with the measurement instead:
    ///
    /// * `observed spread` — the recorded slowest-minus-fastest sample, which is exactly the
    ///   run-to-run noise that made a fixed floor necessary;
    /// * `relative tolerance` — the same percentage the ratio check uses, so a metric whose
    ///   samples are tight gets a proportionally tight absolute bound;
    /// * `1 ns` — the finest resolution the metric itself carries once averaged per iteration.
    ///
    /// The maximum of those three is used. For a 2 ns metric with no recorded spread that is 1 ns,
    /// so a jump to 200 ns is caught; for a 32 µs guard with 4 µs of spread it is 4 µs, so ordinary
    /// scheduling jitter does not trip it.
    fn noise_threshold_ns(
        current: &BenchmarkMetric,
        base: &BenchmarkMetric,
        tolerance_pct: f64,
    ) -> u64 {
        let spread = current.observed_spread_ns().max(base.observed_spread_ns());
        let relative = (base.avg_latency_ns as f64 * tolerance_pct / 100.0) as u64;
        spread.max(relative).max(1)
    }

    /// Explains why two profiles cannot be compared, or `None` when they can.
    ///
    /// An `unspecified` baseline is not treated as a mismatch: it is the format written before the
    /// profile was recorded, and rejecting it would invalidate every existing frozen file without
    /// proving anything. The two concrete profiles, however, are never interchangeable.
    fn describe_profile_mismatch(
        measured: BenchmarkProfile,
        recorded: BenchmarkProfile,
    ) -> Option<String> {
        if recorded == BenchmarkProfile::Unspecified || measured == recorded {
            return None;
        }
        Some(format!(
            "baseline recorded in '{}' profile but this run is '{}'; re-freeze with \
             `taxis bench --save-baseline` in the same profile before comparing",
            recorded.as_str(),
            measured.as_str()
        ))
    }

    pub(super) fn calculate_metric(
        name: &str,
        iterations: usize,
        elapsed: Duration,
    ) -> BenchmarkMetric {
        let total_us = elapsed.as_micros() as u64;
        let total_ns = elapsed.as_nanos() as u64;
        let avg_ns = if iterations > 0 {
            total_ns / iterations as u64
        } else {
            0
        };
        let secs = elapsed.as_secs_f64();
        let ops_per_sec = if secs > 0.0 {
            iterations as f64 / secs
        } else {
            0.0
        };

        BenchmarkMetric {
            name: name.to_string(),
            iterations,
            total_duration_us: total_us,
            avg_latency_ns: avg_ns,
            ops_per_sec,
            // A single timing run has no spread to report. `fastest_of_samples` overwrites these
            // when it combines several runs; leaving them zero keeps the fields honest rather
            // than claiming a distribution that was never measured.
            sample_count: 1,
            observed_min_ns: avg_ns,
            observed_max_ns: avg_ns,
        }
    }
}
