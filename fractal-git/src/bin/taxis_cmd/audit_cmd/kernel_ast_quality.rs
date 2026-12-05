//! Module: taxis_cmd::audit_cmd::kernel_ast_quality — Pure-Rust & TypeScript Native AST Evaluator
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_ast_quality.rs
//! Architecture Role: Evaluates snapshot AST metrics across native Rust and TypeScript sources
//!   for `taxis audit kernel --quality-report` with fail-closed slim build handling.

use std::path::Path;

use fg_core::models::quality_contracts::TenDimensions;
use serde_json::Value;

use crate::taxis_cmd::common::CliContext;

#[derive(Default)]
pub(super) struct AstSummary {
    pub(super) available: bool,
    pub(super) composite_score: Option<f64>,
    pub(super) cai_index: Option<f64>,
    pub(super) credible_lower_bound: Option<f64>,
    pub(super) anti_gaming_passed: Option<bool>,
    pub(super) error_count: usize,
    pub(super) blocked: bool,
    pub(super) ast_issues: Value,
    pub(super) ten_dimensions: Option<TenDimensions>,
    pub(super) sqale_minutes: Option<f64>,
    pub(super) uncertainty: Option<Value>,
    pub(super) adrq: Option<Value>,
    pub(super) tail_risk: Option<Value>,
    pub(super) drift_report: Option<Value>,
    pub(super) elastic_debt: Option<Value>,
    pub(super) failure_reason: Option<String>,
}

#[cfg(feature = "ast-gate")]
pub(super) fn evaluate_native_ast_quality(
    ctx: &CliContext,
    project_root: &Path,
    archetype_label: &str,
    scale_mode_label: &str,
) -> AstSummary {
    use fg_algorithms::scoring::{ProjectAggregationMode, ProjectArchetype};
    use fg_core::models::quality_contracts::ReceiptPayloadDecision;
    use fg_core::models::{FileArtifactKind, FileTaxonomyPolicy};
    use fg_gate::audit_engine::SnapshotFileSlice;
    use fractal_git::audit_runner::{evaluate_and_seal_snapshot_with_mode, SnapshotAuditRequest};
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    let all_files = super::super::snapshot_walk::collect_snapshot_files(project_root);
    let taxonomy = FileTaxonomyPolicy::default();
    let owned_code: Vec<(String, Vec<u8>)> = all_files
        .into_iter()
        .filter(|(rel, _)| {
            taxonomy.classify_path(rel, false).kind == FileArtifactKind::SourceCode
                && is_kernel_ast_source_ext(rel)
        })
        .collect();
    if owned_code.is_empty() {
        return AstSummary {
            available: false,
            failure_reason: Some("Native AST audit scanned 0 source files".to_owned()),
            ..AstSummary::default()
        };
    }

    let mut slices = Vec::with_capacity(owned_code.len());
    for (rel, content) in &owned_code {
        slices.push(SnapshotFileSlice {
            rel_path: rel.as_str(),
            content: content.as_slice(),
        });
    }

    let tree_oid = super::super::snapshot_walk::compute_snapshot_tree_oid(&owned_code);
    let now_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0u128, |dur| dur.as_millis()),
    )
    .unwrap_or(0);
    let secret = super::super::snapshot_preview::resolve_snapshot_secret(&ctx.git_dir);
    let review_id = format!("rev-kernel-{now_ms}");
    let operation_id = format!("op-kernel-{now_ms}");
    let archetype = ProjectArchetype::from_label(archetype_label);
    let scale_mode = ProjectAggregationMode::from_label(scale_mode_label);

    let outcome = match evaluate_and_seal_snapshot_with_mode(
        &SnapshotAuditRequest {
            repository_id: "fractal-git",
            review_id: &review_id,
            operation_id: &operation_id,
            tree_oid,
            parent_oids: &[],
            archetype,
            previous_scores: &[],
            previous_evidence_digest: None,
            authority_secret: &secret,
            key_id: "kernel-self-audit",
            now_ms,
            changed_eloc: 0,
            net_debt_eliminated: 0.0,
            claims_score_gain: false,
            previous_sqale_minutes: None,
            previous_composite_score: None,
            slices: &slices,
        },
        scale_mode,
    ) {
        Ok(res_outcome) => res_outcome,
        Err(err) => {
            return AstSummary {
                available: false,
                failure_reason: Some(format!("Native AST audit failed: {err}")),
                ..AstSummary::default()
            };
        }
    };

    let dims = outcome.evidence.measurements.ten_dimensions.as_ref();
    let qm = outcome.evidence.measurements.quant_metrics.as_ref();
    let composite = dims.map(|d| (d.composite_score * 100.0).round() / 100.0);
    let cai = qm.map(|q| ((q.autonomy_rate * 100.0) * 100.0).round() / 100.0);
    let ci_lower = composite.map(|score| {
        let prob = (score / 100.0).clamp(0.0, 1.0);
        let sample_n = owned_code.len().max(1) as f64;
        let post = fg_core::jeffreys_beta_from_counts(prob * sample_n, (1.0 - prob) * sample_n);
        ((post.ci95_lower * 100.0) * 100.0).round() / 100.0
    });
    let uq = &outcome.uncertainty;
    let uncertainty_json = json!({
        "composite": {
            "score": uq.composite.score,
            "stdError": uq.composite.std_error,
            "lower95": uq.composite.lower_95,
            "upper95": uq.composite.upper_95,
        },
        "dimensions": uq.dimensions.iter().map(|d| json!({
            "score": d.score,
            "stdError": d.std_error,
            "lower95": d.lower_95,
            "upper95": d.upper_95,
        })).collect::<Vec<_>>(),
    });
    let adrq_json = qm.map(|q| {
        json!({
            "rcr": q.rcr,
            "erq": q.erq,
            "ddr": q.ddr,
            "edb95": q.edb95,
            "ptd": q.ptd,
            "dsi": q.dsi,
            "rcd": q.rcd,
            "ehl": q.ehl,
            "tdr": q.tdr,
            "confidence": q.confidence,
        })
    });
    let tr = &outcome.tail_risk;
    let tail_risk_json = json!({
        "edb95Gaussian": tr.edb95_gaussian,
        "edb95CornishFisher": tr.edb95_cornish_fisher,
        "cvar95": tr.cvar95,
        "ptd": tr.ptd,
    });
    let dr = &outcome.drift_report;
    let drift_json = json!({
        "driftDetected": dr.drift_detected,
        "phStatistic": dr.ph_statistic,
        "changePointIndex": dr.change_point_index,
        "ewmaLatest": dr.ewma_latest,
        "ewmaLcl": dr.ewma_lcl,
        "ewmaUcl": dr.ewma_ucl,
        "sampleCount": dr.sample_count,
    });
    let ed = &outcome.elastic_debt;
    let elastic_debt_json = json!({
        "isWithinBudget": ed.is_within_budget,
        "verdict": format!("{:?}", ed.verdict),
        "weightedDebtScore": ed.weighted_debt_score,
        "weightedGrowth": ed.weighted_growth,
        "scaleFactor": ed.scale_factor,
        "healthElasticityFactor": ed.health_elasticity_factor,
        "dynamicLimits": {
            "critical": ed.dynamic_limits.critical,
            "high": ed.dynamic_limits.high,
            "medium": ed.dynamic_limits.medium,
            "low": ed.dynamic_limits.low,
        },
    });

    AstSummary {
        available: true,
        composite_score: composite,
        cai_index: cai,
        credible_lower_bound: ci_lower,
        anti_gaming_passed: Some(outcome.anti_gaming_passed),
        error_count: outcome.error_count,
        blocked: matches!(
            outcome.receipt.payload.decision,
            ReceiptPayloadDecision::Blocked
        ),
        ast_issues: json!({
            "issuesTotal": outcome.error_count + outcome.warning_count,
            "bySeverity": {
                "error": outcome.error_count,
                "warning": outcome.warning_count,
            },
        }),
        ten_dimensions: dims.cloned(),
        sqale_minutes: qm.map(|q| (q.sqale_minutes * 100.0).round() / 100.0),
        uncertainty: Some(uncertainty_json),
        adrq: adrq_json,
        tail_risk: Some(tail_risk_json),
        drift_report: Some(drift_json),
        elastic_debt: Some(elastic_debt_json),
        failure_reason: None,
    }
}

#[cfg(feature = "ast-gate")]
fn is_kernel_ast_source_ext(rel_path: &str) -> bool {
    Path::new(rel_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("rs")
                || ext.eq_ignore_ascii_case("ts")
                || ext.eq_ignore_ascii_case("tsx")
                || ext.eq_ignore_ascii_case("mts")
                || ext.eq_ignore_ascii_case("cts")
        })
}

#[cfg(not(feature = "ast-gate"))]
pub(super) fn evaluate_native_ast_quality(
    _ctx: &CliContext,
    _project_root: &Path,
    _archetype_label: &str,
    _scale_mode_label: &str,
) -> AstSummary {
    AstSummary {
        available: false,
        failure_reason: Some(
            "Native AST scanner unavailable in slim build (compile with 'ast-gate' feature)"
                .to_owned(),
        ),
        ..AstSummary::default()
    }
}
