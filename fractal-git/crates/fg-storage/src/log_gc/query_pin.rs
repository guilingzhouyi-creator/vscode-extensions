//! Module: fg-storage::log_gc::query_pin — ±3-Day Anomaly Context Pinning & Window Helpers
//! File Path: crates/fg-storage/src/log_gc/query_pin.rs
//! Architecture Role: Pins normal `.ndjson` records and `.lzc` day archives overlapping anomaly
//!   windows into the GC-immune `diagnostics/anomalies/` partition with deduplication.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use chrono::NaiveDate;
use fg_core::fs_atomic::write_file_atomic;

use super::engine::AnomalyWindow;
use super::query::{day_overlaps_windows, PinDirs};
use super::{
    append_json_line, collect_sorted_dir_entries, date_of_unix_secs, parse_day_key,
    read_ndjson_records, LogRecordClass, StructuredOpLogRecord, ANOMALY_WINDOWS_FILE,
};

pub(in crate::log_gc) fn pin_adjacent_normal_records(
    dirs: PinDirs<'_>,
    windows: &[AnomalyWindow],
    dry_run: bool,
) -> std::io::Result<usize> {
    if !dirs.ops_dir.is_dir() || windows.is_empty() {
        return Ok(0);
    }
    let Some((min_day, max_day)) = window_day_span(windows) else {
        return Ok(0);
    };
    let mut newly_pinned = 0usize;
    for path in collect_sorted_dir_entries(dirs.ops_dir)? {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(day_stem) = name.strip_suffix(".ndjson") {
            let Some(seg_date) = parse_day_key(day_stem) else {
                continue;
            };
            if seg_date < min_day || seg_date > max_day {
                continue;
            }
            newly_pinned += pin_day_ndjson(&path, dirs.anom_dir, (day_stem, windows, dry_run))?;
        } else if let Some(day_stem) = name.strip_suffix(".lzc") {
            let Some(seg_date) = parse_day_key(day_stem) else {
                continue;
            };
            if seg_date < min_day
                || seg_date > max_day
                || !day_overlaps_windows(seg_date, windows)
                || path.with_extension("ndjson").is_file()
            {
                continue;
            }
            newly_pinned += pin_day_lzc(&path, dirs.anom_dir, (day_stem, dry_run))?;
        }
    }
    Ok(newly_pinned)
}

fn pin_day_ndjson(
    ops_path: &Path,
    anom_dir: &Path,
    params: (&str, &[AnomalyWindow], bool),
) -> std::io::Result<usize> {
    let (day_stem, windows, dry_run) = params;
    let target = anom_dir.join(format!("anom-{day_stem}.ndjson"));
    let mut seen: HashSet<(i64, String, String)> = HashSet::new();
    if target.is_file() {
        for existing in read_ndjson_records(&target) {
            seen.insert((existing.ts_secs, existing.op_id, existing.cmd));
        }
    }
    let mut pending_buf = String::new();
    let mut pinned_count = 0usize;
    for mut rec in read_ndjson_records(ops_path) {
        if windows.iter().any(|win| win.contains(rec.ts_secs)) {
            rec.class = LogRecordClass::AnomalyContext;
            if buffer_if_unseen(&mut seen, &mut pending_buf, &rec)? {
                pinned_count += 1;
            }
        }
    }
    if !dry_run && !pending_buf.is_empty() {
        fs::create_dir_all(anom_dir)?;
        let mut file = OpenOptions::new().create(true).append(true).open(&target)?;
        file.write_all(pending_buf.as_bytes())?;
    }
    Ok(pinned_count)
}

fn pin_day_lzc(ops_lzc: &Path, anom_dir: &Path, params: (&str, bool)) -> std::io::Result<usize> {
    let (day_stem, dry_run) = params;
    let dest = anom_dir.join(format!("anom-{day_stem}.lzc"));
    if dest.is_file() {
        return Ok(0);
    }
    if !dry_run {
        fs::create_dir_all(anom_dir)?;
        let raw = fs::read(ops_lzc)?;
        write_file_atomic(&dest, &raw, false)?;
    }
    Ok(1)
}

fn buffer_if_unseen(
    seen: &mut HashSet<(i64, String, String)>,
    out_buf: &mut String,
    rec: &StructuredOpLogRecord,
) -> std::io::Result<bool> {
    if !seen.insert((rec.ts_secs, rec.op_id.clone(), rec.cmd.clone())) {
        return Ok(false);
    }
    out_buf.push_str(&serde_json::to_string(rec).map_err(std::io::Error::other)?);
    out_buf.push('\n');
    Ok(true)
}

pub(in crate::log_gc) fn append_anomaly_record_dedup(
    anom_dir: &Path,
    day_key: &str,
    record: &StructuredOpLogRecord,
) -> std::io::Result<bool> {
    let target = anom_dir.join(format!("anom-{day_key}.ndjson"));
    if target.is_file()
        && read_ndjson_records(&target)
            .iter()
            .any(|e| e.ts_secs == record.ts_secs && e.op_id == record.op_id && e.cmd == record.cmd)
    {
        return Ok(false);
    }
    append_json_line(&target, record)?;
    Ok(true)
}

fn window_day_span(windows: &[AnomalyWindow]) -> Option<(NaiveDate, NaiveDate)> {
    let (mut min_ts, mut max_ts) = (i64::MAX, i64::MIN);
    for win in windows {
        min_ts = min_ts.min(win.start_ts_secs);
        max_ts = max_ts.max(win.end_ts_secs);
    }
    Some((date_of_unix_secs(min_ts)?, date_of_unix_secs(max_ts)?))
}

pub(in crate::log_gc) fn load_anomaly_windows(anom_dir: &Path) -> Vec<AnomalyWindow> {
    fs::read_to_string(anom_dir.join(ANOMALY_WINDOWS_FILE)).map_or_else(
        |_| Vec::new(),
        |raw| {
            raw.lines()
                .filter_map(|l| serde_json::from_str::<AnomalyWindow>(l).ok())
                .collect()
        },
    )
}
