//! Module: fg-storage::log_gc::engine — Anomaly ±3d Pinning & Automated 7d/14d Disk GC
//! File Path: crates/fg-storage/src/log_gc/engine.rs
//! Architecture Role: Records structured JJ-style operations, separates hit anomaly records and
//!   their ±3-day adjacent operation history into an immune partition, enforces hot-disk ceilings,
//!   and executes automated time-tiered disk compression (7d) and progressive reclamation (14d).

use std::fs;
use std::path::Path;

use fg_core::models::LogRetentionPolicy;
use serde::{Deserialize, Serialize};

use super::engine_gc::compact_ops_directory;
use super::query::{
    append_anomaly_record_dedup, count_anomaly_trace_files, load_anomaly_windows,
    pin_adjacent_normal_records, PinDirs,
};
use super::{
    append_json_line, date_of_unix_secs, unix_secs_to_day_key, LogRecordClass,
    StructuredOpLogRecord, ANOMALY_TRACE_SUBDIR, ANOMALY_WINDOWS_FILE, NORMAL_OPS_LOG_SUBDIR,
    SECONDS_PER_DAY,
};

/// One anomaly preservation window `[start_ts_secs, end_ts_secs]` (`T_a ± window_days`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnomalyWindow {
    /// Timestamp of the triggering anomaly (Unix seconds).
    pub anomaly_ts_secs: i64,
    /// Inclusive lower bound (`anomaly_ts_secs - window_days * 86400`).
    pub start_ts_secs: i64,
    /// Inclusive upper bound (`anomaly_ts_secs + window_days * 86400`).
    pub end_ts_secs: i64,
    /// Triggering operation or trace ID.
    pub anomaly_op_id: String,
    /// Triggering rule or error identifier if present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
}

impl AnomalyWindow {
    /// Reports whether `ts_secs` lies inside this `[start, end]` pinning window.
    #[must_use]
    pub const fn contains(&self, ts_secs: i64) -> bool {
        ts_secs >= self.start_ts_secs && ts_secs <= self.end_ts_secs
    }
}

/// Disk-reclamation summary produced by [`run_tiered_disk_gc`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogGcReport {
    /// True when automatic GC was skipped because `auto_gc_enabled == false`.
    pub skipped_disabled: bool,
    /// True when executed in dry-run preview mode without modifying disk files.
    pub dry_run: bool,
    /// Number of ±3-day adjacent normal records or archives newly pinned into anomalies/.
    pub anomaly_context_pinned: usize,
    /// Number of hot normal daily segments (`< 7d`) retained uncompressed.
    pub hot_segments_kept: usize,
    /// Number of aged or hot-capped normal segments compressed or progressively decayed on disk.
    pub lossy_compressed_segments: usize,
    /// Number of expired normal segments (`>= 14d` full closed days) deleted from disk.
    pub expired_segments_deleted: usize,
    /// Total physical disk bytes reclaimed during this GC pass.
    pub reclaimed_bytes: u64,
    /// Count of immune anomaly trace files preserved untouched under `diagnostics/anomalies/`.
    pub anomaly_files_preserved: usize,
}

/// Appends one structured operation record, automatically pinning anomalies and ±3-day neighbors.
///
/// # Errors
///
/// Returns `std::io::Error` if directory creation or log append fails.
pub fn record_structured_op(
    git_dir: &Path,
    policy: &LogRetentionPolicy,
    mut record: StructuredOpLogRecord,
) -> std::io::Result<()> {
    let ops_dir = git_dir.join(NORMAL_OPS_LOG_SUBDIR);
    let anom_dir = git_dir.join(ANOMALY_TRACE_SUBDIR);
    fs::create_dir_all(&ops_dir)?;
    let day_key = unix_secs_to_day_key(record.ts_secs);

    if record.outcome.triggers_anomaly_pin() || record.class == LogRecordClass::Anomaly {
        record.class = LogRecordClass::Anomaly;
        fs::create_dir_all(&anom_dir)?;
        let half_span = i64::from(policy.anomaly_window_days).saturating_mul(SECONDS_PER_DAY);
        let window = AnomalyWindow {
            anomaly_ts_secs: record.ts_secs,
            start_ts_secs: record.ts_secs.saturating_sub(half_span),
            end_ts_secs: record.ts_secs.saturating_add(half_span),
            anomaly_op_id: record.op_id.clone(),
            rule_id: record.rule_id.clone(),
        };
        append_json_line(&anom_dir.join(ANOMALY_WINDOWS_FILE), &window)?;
        append_anomaly_record_dedup(&anom_dir, &day_key, &record)?;
        let dirs = PinDirs {
            ops_dir: &ops_dir,
            anom_dir: &anom_dir,
        };
        let _ = pin_adjacent_normal_records(dirs, &[window], false);
        return Ok(());
    }

    record.class = LogRecordClass::Normal;
    append_json_line(&ops_dir.join(format!("{day_key}.ndjson")), &record)?;
    if load_anomaly_windows(&anom_dir)
        .iter()
        .any(|win| win.contains(record.ts_secs))
    {
        fs::create_dir_all(&anom_dir)?;
        let mut pinned = record;
        pinned.class = LogRecordClass::AnomalyContext;
        append_anomaly_record_dedup(&anom_dir, &day_key, &pinned)?;
    }
    Ok(())
}

/// Runs automated time-tiered disk GC over `diagnostics/ops/` while keeping `diagnostics/anomalies/`
/// completely immune to lossy compression and 14-day deletion.
///
/// # Errors
///
/// Returns `std::io::Error` on filesystem read/write errors.
pub fn run_tiered_disk_gc(
    git_dir: &Path,
    policy: &LogRetentionPolicy,
    now_secs: i64,
    force_when_disabled: bool,
    dry_run: bool,
) -> std::io::Result<LogGcReport> {
    if !policy.auto_gc_enabled && !force_when_disabled {
        return Ok(LogGcReport {
            skipped_disabled: true,
            dry_run,
            ..LogGcReport::default()
        });
    }
    let ops_dir = git_dir.join(NORMAL_OPS_LOG_SUBDIR);
    let anom_dir = git_dir.join(ANOMALY_TRACE_SUBDIR);
    let mut report = LogGcReport {
        dry_run,
        ..LogGcReport::default()
    };

    let windows = load_anomaly_windows(&anom_dir);
    if !windows.is_empty() && ops_dir.is_dir() {
        let dirs = PinDirs {
            ops_dir: &ops_dir,
            anom_dir: &anom_dir,
        };
        report.anomaly_context_pinned = pin_adjacent_normal_records(dirs, &windows, dry_run)?;
    }
    if anom_dir.is_dir() {
        report.anomaly_files_preserved = count_anomaly_trace_files(&anom_dir);
    }
    let Some(today) = date_of_unix_secs(now_secs) else {
        return Ok(report);
    };
    if !ops_dir.is_dir() {
        return Ok(report);
    }

    compact_ops_directory(
        &ops_dir,
        policy,
        &windows,
        (now_secs, today, dry_run),
        &mut report,
    )?;
    Ok(report)
}
