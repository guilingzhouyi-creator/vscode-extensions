//! Module: taxis_cmd::bench_gate_stats — 3-Layer SLA Baseline Schema & Statistical Math
//! File Path: src/bin/taxis_cmd/bench_gate_stats.rs
//! Architecture Role: Loads/persists `baselines/production-sla-baseline.json`, computes p50/p95
//!   latency distributions, and evaluates dual relative+floor anti-flake ratchets (Maint model).
//! Dependencies & Triggers: Used by `bench_gate::handle_bench_gate` (`dev-ops` only).
//! Responsibilities: Guarantee `--record` never relaxes frozen `maxBytes`/`maxUs`/`maxMs` limits.
//! Exit Semantics & Design Rationale: Pure value types and math with zero panics.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToleranceSpec {
    pub binary_regression_pct: f64,
    pub binary_min_delta_bytes: u64,
    pub micro_regression_pct: f64,
    pub micro_min_delta_us: f64,
    pub cli_regression_pct: f64,
    pub cli_min_delta_ms: f64,
}

impl Default for ToleranceSpec {
    fn default() -> Self {
        Self {
            binary_regression_pct: 5.0,
            binary_min_delta_bytes: 65_536,
            micro_regression_pct: 50.0,
            micro_min_delta_us: 150.0,
            cli_regression_pct: 45.0,
            cli_min_delta_ms: 40.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BinaryBudget {
    pub baseline_bytes: u64,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MicroBudget {
    pub baseline_us: f64,
    pub max_us: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CliBudget {
    pub baseline_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SlaBaselineDoc {
    pub schema: String,
    pub updated_at_utc: String,
    pub tolerance: ToleranceSpec,
    #[serde(default)]
    pub binaries: BTreeMap<String, BinaryBudget>,
    #[serde(default)]
    pub microbenchmarks: BTreeMap<String, MicroBudget>,
    #[serde(default)]
    pub sandbox_cli: BTreeMap<String, CliBudget>,
}

impl Default for SlaBaselineDoc {
    fn default() -> Self {
        Self {
            schema: String::from("taxis-production-sla-v1"),
            updated_at_utc: String::new(),
            tolerance: ToleranceSpec::default(),
            binaries: BTreeMap::new(),
            microbenchmarks: BTreeMap::new(),
            sandbox_cli: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(super) struct TimingSummary {
    pub min: f64,
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

#[derive(Serialize)]
pub(super) struct FloatMeasurement {
    pub name: String,
    pub summary: TimingSummary,
    pub passed: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_float_budget_entry(
    name: String,
    unit: &str,
    summary: TimingSummary,
    record_mode: bool,
    current: &mut Option<(f64, f64)>,
    default_ceil_mult: f64,
    default_ceil_pad: f64,
    regression_pct: f64,
    min_delta: f64,
    violations: &mut Vec<String>,
) -> FloatMeasurement {
    let mut passed = true;
    if record_mode {
        let default_ceil = (summary.p50 * default_ceil_mult).max(summary.p50 + default_ceil_pad);
        let entry = current.get_or_insert((summary.p50, default_ceil));
        entry.0 = summary.p50;
        if entry.1 <= 0.0 {
            entry.1 = default_ceil;
        }
    } else if let Some((baseline, ceiling)) = *current {
        if let Some(msg) = evaluate_float_budget(
            &name,
            unit,
            summary.p50,
            baseline,
            ceiling,
            regression_pct,
            min_delta,
        ) {
            violations.push(msg);
            passed = false;
        }
    } else {
        violations.push(format!("{name}: unbaselined {unit} SLA metric"));
        passed = false;
    }
    FloatMeasurement {
        name,
        summary,
        passed,
    }
}

pub(super) fn summarize_samples(samples: &[f64]) -> TimingSummary {
    if samples.is_empty() {
        return TimingSummary {
            min: 0.0,
            p50: 0.0,
            p95: 0.0,
            max: 0.0,
        };
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let len = sorted.len();
    let p50 = sorted[len / 2];
    let p95_idx = ((len.saturating_sub(1)) * 95) / 100;
    TimingSummary {
        min: sorted[0],
        p50,
        p95: sorted[p95_idx],
        max: sorted[len - 1],
    }
}

pub(super) fn evaluate_float_budget(
    name: &str,
    unit: &str,
    actual: f64,
    baseline: f64,
    ceiling: f64,
    regression_pct: f64,
    min_delta: f64,
) -> Option<String> {
    if ceiling > 0.0 && actual > ceiling {
        return Some(format!(
            "{name}: {actual:.2}{unit} exceeds frozen ceiling {ceiling:.2}{unit}"
        ));
    }
    if baseline > 0.0 {
        let rel_limit = baseline * (1.0 + regression_pct / 100.0);
        let delta = actual - baseline;
        if actual > rel_limit && delta > min_delta {
            return Some(format!(
                "{name}: {actual:.2}{unit} regressed vs baseline {baseline:.2}{unit} (limit {rel_limit:.2}{unit}, +{delta:.2}{unit} > floor {min_delta:.2}{unit})"
            ));
        }
    }
    None
}

pub(super) fn evaluate_binary_budget(
    name: &str,
    actual_bytes: u64,
    budget: BinaryBudget,
    tol: &ToleranceSpec,
) -> Option<String> {
    if budget.max_bytes > 0 && actual_bytes > budget.max_bytes {
        return Some(format!(
            "{name}: {actual_bytes} bytes exceeds frozen maxBytes {}",
            budget.max_bytes
        ));
    }
    if budget.baseline_bytes > 0 {
        let rel_limit = (budget.baseline_bytes as f64) * (1.0 + tol.binary_regression_pct / 100.0);
        let delta = actual_bytes.saturating_sub(budget.baseline_bytes);
        if (actual_bytes as f64) > rel_limit && delta > tol.binary_min_delta_bytes {
            return Some(format!(
                "{name}: {actual_bytes} bytes grew beyond baseline {} (+{} bytes)",
                budget.baseline_bytes, delta
            ));
        }
    }
    None
}

pub(super) fn load_baseline_doc(path: &Path) -> Result<SlaBaselineDoc, String> {
    let raw = fs::read_to_string(path)
        .map_err(|err| format!("failed reading {}: {err}", path.display()))?;
    serde_json::from_str(&raw)
        .map_err(|err| format!("invalid SLA baseline {}: {err}", path.display()))
}

pub(super) fn save_baseline_doc(path: &Path, doc: &SlaBaselineDoc) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed creating {}: {err}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(doc)
        .map_err(|err| format!("failed serializing baseline: {err}"))?;
    fs::write(path, format!("{body}\n"))
        .map_err(|err| format!("failed writing {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_floor_suppresses_sub_threshold_micro_jitter() {
        let suppressed = evaluate_float_budget("crc32c", "us", 25.0, 10.0, 200.0, 50.0, 150.0);
        assert!(suppressed.is_none());
        let regressed = evaluate_float_budget("crc32c", "us", 180.0, 10.0, 200.0, 50.0, 150.0);
        assert!(regressed.is_some());
    }

    #[test]
    fn frozen_ceiling_fails_even_below_relative_floor() {
        let ceiling_hit = evaluate_float_budget("cli_help", "ms", 120.0, 110.0, 115.0, 45.0, 40.0);
        assert!(ceiling_hit.is_some());
    }
}
