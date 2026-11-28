//! Module: fg-storage::log_gc::query — Anomaly Window Pinning & Agent Timeline Queries
//! File Path: crates/fg-storage/src/log_gc/query.rs
//! Architecture Role: Performs O(N) anomaly-window context pinning (for both `.ndjson` and
//!   `.lzc`-only days), immune file counting, and unified agent timeline queries with deduplication.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::codec::{decode_lossy_archive, LossyDayArchive};
use super::engine::AnomalyWindow;
use super::{
    collect_sorted_dir_entries, day_bounds_secs, parse_day_key, read_ndjson_records,
    StructuredOpLogRecord, ANOMALY_TRACE_SUBDIR, NORMAL_OPS_LOG_SUBDIR,
};

pub(super) use super::query_pin::{
    append_anomaly_record_live, load_anomaly_windows_cached, pin_adjacent_normal_records,
};

/// Unified timeline entry returned to CLI/Agent inspection tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entry_kind", rename_all = "snake_case")]
pub enum LogTimelineItem {
    /// Full-fidelity record (hot normal, anomaly, or pinned ±3-day anomaly context).
    Record(StructuredOpLogRecord),
    /// Lossy compressed daily summary (`7..14d` aged normal log or pinned `.lzc` anomaly context).
    LossySummary {
        /// Decoded daily summary.
        archive: LossyDayArchive,
        /// Physical compressed file size on disk in bytes.
        compressed_bytes: u64,
    },
}

pub(super) struct PinDirs<'a> {
    pub(super) ops_dir: &'a Path,
    pub(super) anom_dir: &'a Path,
}

/// Lists all GC-immune anomaly records and their ±3-day context traces (most recent first).
#[must_use]
pub fn list_anomaly_traces(git_dir: &Path, limit: usize) -> Vec<StructuredOpLogRecord> {
    if limit == 0 {
        return Vec::new();
    }
    let anom_dir = git_dir.join(ANOMALY_TRACE_SUBDIR);
    let mut records = Vec::new();
    let mut seen_keys: HashSet<(i64, String, String)> = HashSet::new();
    if let Ok(paths) = collect_sorted_dir_entries(&anom_dir) {
        for path in paths.into_iter().rev() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("anom-") && name.ends_with(".ndjson") {
                for rec in read_ndjson_records(&path) {
                    push_unique_trace(&mut seen_keys, &mut records, rec);
                }
            }
        }
    }
    records.sort_by_key(|rec| std::cmp::Reverse(rec.ts_secs));
    records.truncate(limit);
    records
}

/// Queries merged JJ-style agent timeline across hot logs, lossy summaries, and pinned anomalies.
#[must_use]
pub fn query_agent_log_timeline(
    git_dir: &Path,
    limit: usize,
    anomalies_only: bool,
) -> Vec<LogTimelineItem> {
    if limit == 0 {
        return Vec::new();
    }
    let mut entries: Vec<(i64, LogTimelineItem)> = Vec::new();
    let mut seen_keys: HashSet<(i64, String, String)> = HashSet::new();
    let mut seen_lossy_days: HashSet<String> = HashSet::new();

    let anom_dir = git_dir.join(ANOMALY_TRACE_SUBDIR);
    if let Ok(paths) = collect_sorted_dir_entries(&anom_dir) {
        for path in paths.into_iter().rev() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.starts_with("anom-") {
                continue;
            }
            if name.ends_with(".ndjson") {
                for rec in read_ndjson_records(&path) {
                    push_unique_record(&mut seen_keys, &mut entries, rec);
                }
            } else if name.ends_with(".lzc") {
                push_unique_lossy(&path, &mut seen_lossy_days, &mut entries);
            }
        }
    }
    if !anomalies_only {
        let ops_dir = git_dir.join(NORMAL_OPS_LOG_SUBDIR);
        if let Ok(paths) = collect_sorted_dir_entries(&ops_dir) {
            for path in paths.into_iter().rev() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.ends_with(".ndjson") {
                    for rec in read_ndjson_records(&path) {
                        push_unique_record(&mut seen_keys, &mut entries, rec);
                    }
                } else if name.ends_with(".lzc") {
                    push_unique_lossy(&path, &mut seen_lossy_days, &mut entries);
                }
            }
        }
    }

    entries.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    entries.truncate(limit);
    entries.into_iter().map(|(_, entry)| entry).collect()
}

pub(super) fn day_overlaps_windows(date: NaiveDate, windows: &[AnomalyWindow]) -> bool {
    let Some((day_start, day_end_excl)) = day_bounds_secs(date) else {
        return false;
    };
    let day_end_incl = day_end_excl.saturating_sub(1);
    windows
        .iter()
        .any(|win| win.start_ts_secs <= day_end_incl && win.end_ts_secs >= day_start)
}

fn push_unique_trace(
    seen_keys: &mut HashSet<(i64, String, String)>,
    records: &mut Vec<StructuredOpLogRecord>,
    rec: StructuredOpLogRecord,
) {
    if seen_keys.insert((rec.ts_secs, rec.op_id.clone(), rec.cmd.clone())) {
        records.push(rec);
    }
}

fn push_unique_record(
    seen_keys: &mut HashSet<(i64, String, String)>,
    entries: &mut Vec<(i64, LogTimelineItem)>,
    rec: StructuredOpLogRecord,
) {
    if seen_keys.insert((rec.ts_secs, rec.op_id.clone(), rec.cmd.clone())) {
        entries.push((rec.ts_secs, LogTimelineItem::Record(rec)));
    }
}

fn push_unique_lossy(
    path: &Path,
    seen_lossy_days: &mut HashSet<String>,
    entries: &mut Vec<(i64, LogTimelineItem)>,
) {
    let Ok(raw) = fs::read(path) else { return };
    let compressed_bytes = raw.len() as u64;
    let Ok(archive) = decode_lossy_archive(&raw) else {
        return;
    };
    if !seen_lossy_days.insert(archive.day.clone()) {
        return;
    }
    let day_ts = parse_day_key(&archive.day)
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map_or(0, |dt| dt.and_utc().timestamp());
    entries.push((
        day_ts,
        LogTimelineItem::LossySummary {
            archive,
            compressed_bytes,
        },
    ));
}

pub(super) fn count_anomaly_trace_files(anom_dir: &Path) -> usize {
    collect_sorted_dir_entries(anom_dir).map_or(0, |paths| {
        paths
            .into_iter()
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.starts_with("anom-") && (n.ends_with(".ndjson") || n.ends_with(".lzc"))
                })
            })
            .count()
    })
}
