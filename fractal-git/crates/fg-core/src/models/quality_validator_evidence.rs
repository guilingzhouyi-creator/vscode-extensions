//! Module: fg-core — Analysis Evidence Structural Validator
//! File Path: crates/fg-core/src/models/quality_validator_evidence.rs
//! Architecture Role: Enforces analysis-evidence, execution, diagnostic, and measurement bounds
//!   matching `quality-evidence.schema.json` without external schema crates.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001.

use serde_json::Value;

use crate::models::quality_contracts::{
    AnalysisEvidence, CapabilityCoverage, Diagnostic, EngineVersion, Execution, Measurements,
    NumberMeasurement, Provenance, QuantMetrics, TenDimensions, Timing, TrialMeasurement,
};
use crate::models::quality_validator::{
    are_strings_unique, has_no_null_optionals, is_char_len_in_range, is_valid_identifier,
    validate_binding, validate_digest, validate_failure, MAX_ITEMS_LARGE, MAX_ITEMS_MEDIUM,
    MAX_SAFE_INT_F64, MAX_SAFE_INT_U64,
};

fn is_finite_scalar(value: f64) -> bool {
    value.is_finite() && (-MAX_SAFE_INT_F64..=MAX_SAFE_INT_F64).contains(&value)
}

fn is_score_percent(value: f64) -> bool {
    value.is_finite() && (0.0..=100.0).contains(&value)
}

fn is_unit_interval(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn is_valid_grade(grade: &str) -> bool {
    matches!(grade, "A+" | "A" | "B" | "C" | "D" | "F" | "N/A")
}

pub(super) fn validate_evidence_raw_optionals(root: &serde_json::Map<String, Value>) -> bool {
    if let Some(meas) = root.get("measurements").and_then(Value::as_object) {
        if !has_no_null_optionals(meas, &["tenDimensions", "quantMetrics"]) {
            return false;
        }
        for key in [
            "qualityDelta",
            "generalization",
            "tests",
            "mutations",
            "performanceMs",
        ] {
            if let Some(err_obj) = meas
                .get(key)
                .and_then(Value::as_object)
                .and_then(|entry| entry.get("error"))
                .and_then(Value::as_object)
            {
                if !has_no_null_optionals(err_obj, &["retryable"]) {
                    return false;
                }
            }
        }
    }
    if let Some(exec) = root.get("execution").and_then(Value::as_object) {
        if let Some(cov_items) = exec.get("coverage").and_then(Value::as_array) {
            for item in cov_items {
                if let Some(cov_obj) = item.as_object() {
                    if !has_no_null_optionals(cov_obj, &["reason", "policyAllowsNotApplicable"]) {
                        return false;
                    }
                }
            }
        }
        if let Some(fail_items) = exec.get("failures").and_then(Value::as_array) {
            for item in fail_items {
                if let Some(fail_obj) = item.as_object() {
                    if !has_no_null_optionals(fail_obj, &["retryable"]) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn validate_provenance(provenance: &Provenance) -> bool {
    (1..=MAX_ITEMS_LARGE).contains(&provenance.sample_ids.len())
        && provenance
            .sample_ids
            .iter()
            .all(|sample| is_valid_identifier(sample))
        && are_strings_unique(&provenance.sample_ids)
}

fn validate_number_measurement(measurement: &NumberMeasurement) -> bool {
    match measurement {
        NumberMeasurement::MeasuredNumber(entry) => {
            is_finite_scalar(entry.value) && validate_provenance(&entry.provenance)
        }
        NumberMeasurement::Unmeasured(entry) => is_char_len_in_range(&entry.reason, 1, 4096),
        NumberMeasurement::NotApplicable(entry) => is_char_len_in_range(&entry.reason, 1, 4096),
        NumberMeasurement::FailedMeasurement(entry) => validate_failure(&entry.error),
    }
}

fn validate_trial_measurement(measurement: &TrialMeasurement) -> bool {
    match measurement {
        TrialMeasurement::MeasuredTrials(entry) => {
            entry.value.passed <= MAX_SAFE_INT_U64
                && entry.value.total <= MAX_SAFE_INT_U64
                && validate_provenance(&entry.provenance)
        }
        TrialMeasurement::Unmeasured(entry) => is_char_len_in_range(&entry.reason, 1, 4096),
        TrialMeasurement::NotApplicable(entry) => is_char_len_in_range(&entry.reason, 1, 4096),
        TrialMeasurement::FailedMeasurement(entry) => validate_failure(&entry.error),
    }
}

fn validate_ten_dimensions(dims: &TenDimensions) -> bool {
    [
        dims.architecture_consistency,
        dims.semantic_purity,
        dims.code_security,
        dims.performance_efficiency,
        dims.standardization,
        dims.modernity,
        dims.maintainability,
        dims.comment_quality,
        dims.duplication,
        dims.tech_debt_risk,
        dims.composite_score,
    ]
    .into_iter()
    .all(is_score_percent)
        && is_valid_grade(&dims.grade)
}

fn validate_quant_metrics(metrics: &QuantMetrics) -> bool {
    [
        metrics.rcr,
        metrics.erq,
        metrics.ddr,
        metrics.edb95,
        metrics.ptd,
        metrics.dsi,
        metrics.rcd,
        metrics.ehl,
        metrics.sqale_minutes,
        metrics.tdr,
    ]
    .into_iter()
    .all(is_finite_scalar)
        && is_score_percent(metrics.workspace_health_score)
        && is_score_percent(metrics.polyglot_index)
        && is_unit_interval(metrics.autonomy_rate)
        && is_unit_interval(metrics.confidence)
}

fn validate_measurements(measurements: &Measurements) -> bool {
    validate_number_measurement(&measurements.quality_delta)
        && validate_number_measurement(&measurements.generalization)
        && validate_trial_measurement(&measurements.tests)
        && validate_trial_measurement(&measurements.mutations)
        && validate_number_measurement(&measurements.performance_ms)
        && measurements
            .ten_dimensions
            .as_ref()
            .is_none_or(validate_ten_dimensions)
        && measurements
            .quant_metrics
            .as_ref()
            .is_none_or(validate_quant_metrics)
}

fn validate_coverage(item: &CapabilityCoverage) -> bool {
    is_valid_identifier(&item.analyzer)
        && is_valid_identifier(&item.capability)
        && is_valid_identifier(&item.language)
        && item
            .reason
            .as_deref()
            .is_none_or(|reason| is_char_len_in_range(reason, 1, 4096))
}

fn validate_execution(execution: &Execution) -> bool {
    execution.schema_version == 1
        && is_valid_identifier(&execution.review_id)
        && execution.coverage.len() <= MAX_ITEMS_LARGE
        && execution.coverage.iter().all(validate_coverage)
        && execution.failures.len() <= MAX_ITEMS_LARGE
        && execution.failures.iter().all(validate_failure)
}

fn validate_engine(engine: &EngineVersion) -> bool {
    is_valid_identifier(&engine.id)
        && is_char_len_in_range(&engine.version, 1, 128)
        && validate_digest(&engine.configuration_digest)
}

fn validate_diagnostic(diag: &Diagnostic) -> bool {
    is_char_len_in_range(&diag.id, 1, 512)
        && is_valid_identifier(&diag.analyzer)
        && is_char_len_in_range(&diag.rule, 1, 128)
        && is_char_len_in_range(&diag.file, 1, 1024)
        && is_char_len_in_range(&diag.message, 1, 8192)
        && (1..=MAX_SAFE_INT_U64).contains(&diag.start_line)
        && (1..=MAX_SAFE_INT_U64).contains(&diag.start_column)
        && (1..=MAX_SAFE_INT_U64).contains(&diag.end_line)
        && (1..=MAX_SAFE_INT_U64).contains(&diag.end_column)
}

fn validate_timing(timing: &Timing) -> bool {
    timing.queue_ms.is_finite()
        && (0.0..=MAX_SAFE_INT_F64).contains(&timing.queue_ms)
        && timing.elapsed_ms.is_finite()
        && (0.0..=MAX_SAFE_INT_F64).contains(&timing.elapsed_ms)
}

pub(super) fn validate_analysis_evidence(evidence: &AnalysisEvidence) -> bool {
    evidence.schema_version == 1
        && validate_binding(&evidence.binding)
        && (1..=MAX_ITEMS_MEDIUM).contains(&evidence.engines.len())
        && evidence.engines.iter().all(validate_engine)
        && validate_execution(&evidence.execution)
        && evidence.diagnostics.len() <= MAX_ITEMS_LARGE
        && evidence.diagnostics.iter().all(validate_diagnostic)
        && validate_measurements(&evidence.measurements)
        && validate_timing(&evidence.timing)
}
