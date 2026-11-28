//! Module: fg-storage::log_gc — JJ-Style Structured Agent Log & Tiered Disk-GC Engine
//! File Path: crates/fg-storage/src/log_gc/mod.rs
//! Architecture Role: Stores compact, token-efficient JJ-style structured operation & diagnostic
//!   traces separated into normal rolling segments (`diagnostics/ops/`) and anomaly-pinned traces
//!   (`diagnostics/anomalies/`), with automated ±3-day anomaly pinning, 7-day lossy compression,
//!   and progressive 14-day disk reclamation.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-STO-001`: Crash-safe atomic log persistence
//! - `FGT-PRF-001`: Bounded disk footprint & token-lean formatting

mod codec;
mod codec_wire;
mod engine;
mod engine_gc;
#[cfg(test)]
mod gc_tests;
mod query;
mod query_pin;
#[cfg(test)]
mod tests;

pub use self::codec::{
    decode_lossy_archive, encode_lossy_archive, LossyDayArchive, LossyOpBucket, LossyStage,
    LOSSY_ARCHIVE_MAGIC, MAX_LOSSY_ARCHIVE_BYTES,
};
pub use self::engine::{record_structured_op, run_tiered_disk_gc, AnomalyWindow, LogGcReport};
pub use self::query::{list_anomaly_traces, query_agent_log_timeline, LogTimelineItem};

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Subdirectory inside `.taxis/diagnostics/` storing normal rolling daily segments.
pub const NORMAL_OPS_LOG_SUBDIR: &str = "diagnostics/ops";
/// Subdirectory inside `.taxis/diagnostics/` storing immune anomaly + ±3-day context traces.
pub const ANOMALY_TRACE_SUBDIR: &str = "diagnostics/anomalies";
/// File inside `anomalies/` recording pinned `[T_a - N days, T_a + N days]` anchor windows.
pub const ANOMALY_WINDOWS_FILE: &str = "windows.ndjson";
/// Seconds per calendar day.
pub const SECONDS_PER_DAY: i64 = 86_400;

/// Outcome classification of one structured operation record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogOutcome {
    /// Operation succeeded normally.
    Ok,
    /// Non-blocking warning emitted.
    Warn,
    /// Operation was blocked by a governance gate or custom hook.
    Blocked,
    /// Security breach, tamper, timeout, corruption, or unexpected fatal anomaly.
    Anomaly,
}

impl LogOutcome {
    /// Compact 3-4 char uppercase token for agent-readable single-line views.
    #[must_use]
    pub const fn compact_tag(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Warn => "WARN",
            Self::Blocked => "BLK",
            Self::Anomaly => "ANOM",
        }
    }

    /// True when this outcome triggers ±3-day anomaly trace pinning.
    #[must_use]
    pub const fn triggers_anomaly_pin(self) -> bool {
        matches!(self, Self::Anomaly | Self::Blocked)
    }
}

/// Partition class distinguishing normal rolling logs from GC-immune anomaly traces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogRecordClass {
    /// Routine operation subject to 7d lossy compression and 14d progressive disk eviction.
    #[default]
    Normal,
    /// Direct anomaly record permanently exempt from automated normal-log GC.
    Anomaly,
    /// Normal operation captured within ±3 days of an anomaly and pinned immune to GC.
    AnomalyContext,
}

/// Compact JJ-inspired structured operation & diagnostic record optimized for AI Agent token budgets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredOpLogRecord {
    /// Unix timestamp in seconds.
    pub ts_secs: i64,
    /// Short operation or correlation trace identifier.
    pub op_id: String,
    /// Command or lifecycle phase (e.g., `"commit"`, `"pre-commit"`, `"merge"`, `"hook:fmt"`).
    pub cmd: String,
    /// Outcome classification.
    pub outcome: LogOutcome,
    /// True for repository state-mutating operations; false for read-only inspections.
    pub is_mutating: bool,
    /// Optional rule or error code (e.g., `"FGT-SEC-HOOK-TAMPER"`, `"HC-SECRET"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    /// Optional active reference / branch name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_name: Option<String>,
    /// Concise sanitized summary (token-lean).
    pub summary: String,
    /// Partition class (`normal` vs `anomaly` vs `anomaly_context`).
    #[serde(default)]
    pub class: LogRecordClass,
}

impl StructuredOpLogRecord {
    /// Renders one ultra-dense JJ-style line optimized for AI Agent consumption (~15-25 tokens).
    #[must_use]
    pub fn format_agent_line(&self, is_latest: bool) -> String {
        let glyph = match self.class {
            LogRecordClass::Anomaly => '!',
            LogRecordClass::AnomalyContext => '+',
            LogRecordClass::Normal if is_latest => '@',
            LogRecordClass::Normal => 'o',
        };
        let short_id = self
            .op_id
            .char_indices()
            .nth(8)
            .map_or(self.op_id.as_str(), |(idx, _)| &self.op_id[..idx]);
        let ts_compact = format_compact_utc(self.ts_secs);
        let mut line = format!(
            "{glyph} {short_id:8} {ts_compact} {:12} {:4}",
            self.cmd,
            self.outcome.compact_tag()
        );
        if let Some(ref rule) = self.rule_id {
            line.push_str(" [");
            line.push_str(rule);
            line.push(']');
        }
        if let Some(ref target_ref) = self.ref_name {
            line.push(' ');
            line.push_str(compact_ref_label(target_ref));
        }
        match self.class {
            LogRecordClass::Anomaly => line.push_str(" [ANOMALY±3d]"),
            LogRecordClass::AnomalyContext => line.push_str(" [PINNED-CTX]"),
            LogRecordClass::Normal => {}
        }
        if !self.summary.is_empty() {
            line.push_str(" \"");
            line.push_str(&truncate_summary(&self.summary, 96));
            line.push('"');
        }
        line
    }
}

/// Formats a Unix timestamp in seconds into UTC calendar day string `YYYY-MM-DD`.
#[must_use]
pub fn unix_secs_to_day_key(ts_secs: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts_secs, 0).map_or_else(
        || "1970-01-01".to_owned(),
        |dt| dt.format("%Y-%m-%d").to_string(),
    )
}

/// Parses a `YYYY-MM-DD` segment stem into a [`NaiveDate`].
#[must_use]
pub fn parse_day_key(stem: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(stem, "%Y-%m-%d").ok()
}

pub(super) fn date_of_unix_secs(ts_secs: i64) -> Option<NaiveDate> {
    DateTime::<Utc>::from_timestamp(ts_secs, 0).map(|dt| dt.date_naive())
}

pub(super) fn day_bounds_secs(date: NaiveDate) -> Option<(i64, i64)> {
    let start = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    let end = start.checked_add(SECONDS_PER_DAY)?;
    Some((start, end))
}

pub(super) fn read_ndjson_records(path: &Path) -> Vec<StructuredOpLogRecord> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| serde_json::from_str::<StructuredOpLogRecord>(line).ok())
        .collect()
}

pub(super) fn append_json_line<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_string(value).map_err(std::io::Error::other)?;
    line.push('\n');
    let mut file = match OpenOptions::new().create(true).append(true).open(path) {
        Ok(opened) => opened,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            OpenOptions::new().create(true).append(true).open(path)?
        }
        Err(err) => return Err(err),
    };
    file.write_all(line.as_bytes())
}

pub(super) fn collect_sorted_dir_entries(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(collect_sorted_dir_entries_with_sizes(dir)?
        .into_iter()
        .map(|(path, _)| path)
        .collect())
}

pub(super) fn collect_sorted_dir_entries_with_sizes(
    dir: &Path,
) -> std::io::Result<Vec<(PathBuf, u64)>> {
    let entries = match fs::read_dir(dir) {
        Ok(iter) => iter,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut items = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            items.push((entry.path(), meta.len()));
        }
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(items)
}

/// Converts a Unix timestamp to compact UTC `MM-DDTHH:MMZ` for token-lean agent views.
#[must_use]
pub fn format_compact_utc(ts_secs: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts_secs, 0).map_or_else(
        || "00-00T00:00Z".to_owned(),
        |dt| dt.format("%m-%dT%H:%MZ").to_string(),
    )
}

/// Shortens long `refs/fractal/cell/...` or `refs/heads/...` names to save agent tokens.
#[must_use]
pub fn compact_ref_label(ref_name: &str) -> &str {
    ref_name
        .strip_prefix("refs/fractal/cell/")
        .or_else(|| ref_name.strip_prefix("refs/heads/"))
        .unwrap_or(ref_name)
}

/// Truncates summary text cleanly at a UTF-8 char boundary.
#[must_use]
pub fn truncate_summary(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars + 3));
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        if ch == '\n' || ch == '\r' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}
