//! Module: taxis_cmd::daemon_scheduler — Scheduler Telemetry & Baseline State Updates
//! File Path: src/bin/taxis_cmd/daemon_scheduler/wal_telemetry.rs
//! Architecture Role: Reads and updates [`SchedulerTelemetry`] score histories and per-ref
//!   audited baselines cleanly around sealed snapshot audits.
//! Dependencies & Triggers: Invoked by `materialize.rs`.
//! Responsibilities: Maintain 64-entry rolling score history and snapshot blob maps.
//! Exit Semantics & Design Rationale: Never panics on poisoned mutexes; returns fallback state.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use fg_core::models::Oid;
use fractal_git::audit_runner::NativeAuditOutcome;

use super::{AuditedSnapshotBaseline, SchedulerTelemetry};

pub(super) const MAX_AUDITED_BASELINES: usize = 64;
const MAX_TRACKED_TELEMETRY_INSTANCES: usize = 64;

static BASELINE_LRU_REGISTRY: OnceLock<Mutex<HashMap<usize, VecDeque<String>>>> = OnceLock::new();

fn baseline_registry() -> &'static Mutex<HashMap<usize, VecDeque<String>>> {
    BASELINE_LRU_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) struct TelemetryUpdate<'a> {
    pub(super) telemetry: &'a Arc<Mutex<SchedulerTelemetry>>,
    pub(super) audit_ref_key: String,
    pub(super) review_id: String,
    pub(super) tree_oid: Oid,
    pub(super) commit_oid: Oid,
    pub(super) target_ref: String,
    pub(super) blobs: BTreeMap<String, Oid>,
    pub(super) outcome: &'a NativeAuditOutcome,
}

/// Checks the tree identity under the telemetry lock, touching the same LRU as a full read.
pub(super) fn touch_matching_tree_baseline(
    telemetry: &Arc<Mutex<SchedulerTelemetry>>,
    audit_ref_key: &str,
    tree_oid: Oid,
) -> bool {
    let Ok(guard) = telemetry.lock() else {
        return false;
    };
    let matches = guard
        .audited_baselines
        .get(audit_ref_key)
        .is_some_and(|baseline| baseline.tree_oid == tree_oid);
    if matches {
        touch_lru_key(Arc::as_ptr(telemetry) as usize, audit_ref_key);
    }
    matches
}

pub(super) fn read_telemetry_inputs(
    telemetry: &Arc<Mutex<SchedulerTelemetry>>,
    audit_ref_key: &str,
) -> (Vec<f64>, Option<String>, Option<AuditedSnapshotBaseline>) {
    let instance_key = Arc::as_ptr(telemetry) as usize;
    let baseline = match telemetry.lock() {
        Ok(guard) => {
            let entry = guard.audited_baselines.get(audit_ref_key).cloned();
            if entry.is_some() {
                touch_lru_key(instance_key, audit_ref_key);
            }
            return (
                guard.score_history.clone(),
                guard.last_evidence_digest.clone(),
                entry,
            );
        }
        Err(_) => None,
    };
    (Vec::new(), None, baseline)
}

pub(super) fn update_telemetry_after_audit(update: TelemetryUpdate<'_>) {
    let Ok(mut guard) = update.telemetry.lock() else {
        return;
    };
    let comp = update
        .outcome
        .evidence
        .measurements
        .ten_dimensions
        .as_ref()
        .map_or(0.0, |dims| dims.composite_score);
    let sqale_minutes = update
        .outcome
        .evidence
        .measurements
        .quant_metrics
        .as_ref()
        .map_or(0.0, |quant| quant.sqale_minutes);
    guard.last_review_id = Some(update.review_id);
    guard.last_tree_oid = Some(update.tree_oid.to_hex());
    guard.last_audit_commit_oid = Some(update.commit_oid.to_hex());
    guard.last_audit_ref = Some(update.target_ref);
    guard.last_composite_score = Some(comp);
    guard.last_decision =
        Some(format!("{:?}", update.outcome.receipt.payload.decision).to_lowercase());
    guard.last_evidence_digest = Some(update.outcome.evidence_digest_hex.clone());
    guard.score_history.push(comp);
    if guard.score_history.len() > 64 {
        guard.score_history.remove(0);
    }
    let instance_key = Arc::as_ptr(update.telemetry) as usize;
    insert_bounded_baseline(
        instance_key,
        &mut guard.audited_baselines,
        update.audit_ref_key,
        AuditedSnapshotBaseline {
            tree_oid: update.tree_oid,
            composite_score: comp,
            sqale_minutes,
            blobs: update.blobs,
        },
    );
}

fn touch_lru_key(instance_key: usize, audit_ref_key: &str) {
    let Ok(mut registry) = baseline_registry().lock() else {
        return;
    };
    if let Some(order) = registry.get_mut(&instance_key) {
        order.retain(|existing| existing != audit_ref_key);
        order.push_back(audit_ref_key.to_owned());
    }
}

pub(super) fn insert_bounded_baseline(
    instance_key: usize,
    baselines: &mut BTreeMap<String, AuditedSnapshotBaseline>,
    audit_ref_key: String,
    baseline: AuditedSnapshotBaseline,
) {
    let Ok(mut registry) = baseline_registry().lock() else {
        evict_without_order(baselines, &audit_ref_key);
        baselines.insert(audit_ref_key, baseline);
        return;
    };
    if registry.len() >= MAX_TRACKED_TELEMETRY_INSTANCES && !registry.contains_key(&instance_key) {
        registry.clear();
    }
    let order = registry.entry(instance_key).or_default();
    order.retain(|existing| existing != &audit_ref_key);
    let needs_eviction = !baselines.contains_key(&audit_ref_key);
    while (needs_eviction && baselines.len() >= MAX_AUDITED_BASELINES)
        || baselines.len() > MAX_AUDITED_BASELINES
    {
        if let Some(oldest_key) = order.pop_front() {
            if baselines.remove(&oldest_key).is_some() {
                continue;
            }
        }
        if baselines.pop_first().is_none() {
            break;
        }
    }
    order.push_back(audit_ref_key.clone());
    baselines.insert(audit_ref_key, baseline);
}

fn evict_without_order(
    baselines: &mut BTreeMap<String, AuditedSnapshotBaseline>,
    incoming_key: &str,
) {
    let needs_eviction = !baselines.contains_key(incoming_key);
    while (needs_eviction && baselines.len() >= MAX_AUDITED_BASELINES)
        || baselines.len() > MAX_AUDITED_BASELINES
    {
        if baselines.pop_first().is_none() {
            break;
        }
    }
}
