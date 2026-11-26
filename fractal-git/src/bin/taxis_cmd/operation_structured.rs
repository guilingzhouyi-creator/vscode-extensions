//! Module: taxis_cmd::operation_structured — Structured Operation Log, GC & JJ-Style Rendering
//! File Path: src/bin/taxis_cmd/operation_structured.rs
//! Architecture Role: Records structured operation trace entries with daily throttled disk-GC,
//!   parses operation query options, merges `OperationGraph` history with `LogTimelineItem`, and
//!   renders JJ-style compact or anomaly-pinned timeline views.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use fg_core::fs_atomic::write_file_atomic;
use fg_core::models::Oid;
use fg_storage::log_gc::{format_compact_utc, truncate_summary, unix_secs_to_day_key};
use fg_storage::{
    record_structured_op, run_tiered_disk_gc, LogOutcome, LogRecordClass, LogTimelineItem,
    StructuredOpLogRecord,
};
use fractal_git::Operation;

use super::super::common::{fail_usage, is_compact_output_mode};
use super::super::pipeline_hooks::load_vault_hook_bundle;

pub(super) struct StructuredOpMeta<'a> {
    pub(super) git_dir: &'a Path,
    pub(super) op_id: Oid,
    pub(super) command: &'a str,
    pub(super) branch_or_ref: Option<&'a str>,
    pub(super) summary: &'a str,
    pub(super) now_secs: i64,
}

pub(super) struct OperationOptions {
    pub(super) limit: usize,
    pub(super) anomalies_only: bool,
    pub(super) compact: bool,
}

enum CombinedOpEntry {
    Timeline(LogTimelineItem),
    GraphOp {
        ts_secs: i64,
        op_id_hex: String,
        command: String,
        description: String,
    },
}

/// Appends a structured operation record and runs daily throttled tiered disk-GC if enabled.
pub(super) fn record_structured_and_daily_gc(meta: &StructuredOpMeta<'_>) {
    let bundle = load_vault_hook_bundle(meta.git_dir);
    let record = StructuredOpLogRecord {
        ts_secs: meta.now_secs,
        op_id: meta.op_id.to_hex(),
        cmd: meta.command.to_owned(),
        outcome: LogOutcome::Ok,
        is_mutating: true,
        rule_id: None,
        ref_name: meta.branch_or_ref.map(str::to_owned),
        summary: meta.summary.to_owned(),
        class: LogRecordClass::Normal,
    };
    let _ = record_structured_op(meta.git_dir, &bundle.log_retention, record);
    if !bundle.log_retention.auto_gc_enabled {
        return;
    }
    let today_key = unix_secs_to_day_key(meta.now_secs);
    let diag_dir = meta.git_dir.join("diagnostics");
    let stamp_path = diag_dir.join(".gc-last-day");
    if fs::read_to_string(&stamp_path)
        .ok()
        .is_some_and(|s| s.trim() == today_key)
    {
        return;
    }
    let _ = fs::create_dir_all(&diag_dir);
    if run_tiered_disk_gc(
        meta.git_dir,
        &bundle.log_retention,
        meta.now_secs,
        false,
        false,
    )
    .is_ok()
    {
        let _ = write_file_atomic(&stamp_path, today_key.as_bytes(), false);
    }
}

pub(super) fn parse_operation_options(args: &[String]) -> OperationOptions {
    let (mut limit, mut anomalies_only, mut compact, mut cursor) =
        (20usize, false, is_compact_output_mode(), 0usize);
    while let Some(arg) = args.get(cursor).map(String::as_str) {
        if cursor == 0 && arg == "log" {
            cursor += 1;
            continue;
        }
        match arg {
            "--anomalies" => anomalies_only = true,
            "--compact" => compact = true,
            "--limit" => {
                let raw = args.get(cursor + 1).map(String::as_str).unwrap_or_else(|| {
                    fail_usage("operation: --limit requires a positive integer")
                });
                limit = parse_positive_limit(raw);
                cursor += 1;
            }
            _ => match arg.strip_prefix("--limit=") {
                Some(raw) => limit = parse_positive_limit(raw),
                None => fail_usage(format!("operation: unknown argument '{arg}'")),
            },
        }
        cursor += 1;
    }
    OperationOptions {
        limit,
        anomalies_only,
        compact,
    }
}

/// Renders pinned anomaly traces (`--anomalies`) in JJ-style human format.
pub(super) fn render_combined_history(
    history_list: &[&Operation],
    timeline: Vec<LogTimelineItem>,
    options: &OperationOptions,
) {
    let combined = combine_history_and_timeline(history_list, timeline, options.limit);
    if !options.compact {
        println!("=== Taxis Operation History (Most Recent First) ===");
    }
    if combined.is_empty() {
        if !options.compact {
            println!("  (No recorded operations)");
        }
        return;
    }
    for (idx, entry) in combined.iter().enumerate() {
        print_combined_entry(entry, idx == 0);
    }
}

fn parse_positive_limit(raw: &str) -> usize {
    raw.trim()
        .parse::<usize>()
        .ok()
        .filter(|val| *val > 0)
        .unwrap_or_else(|| fail_usage(format!("operation: invalid --limit value '{raw}'")))
}

fn timeline_item_timestamp(entry: &LogTimelineItem) -> i64 {
    match entry {
        LogTimelineItem::Record(rec) => rec.ts_secs,
        LogTimelineItem::LossySummary { archive, .. } => {
            chrono::NaiveDate::parse_from_str(&archive.day, "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(23, 59, 59))
                .map_or(0, |dt| dt.and_utc().timestamp())
        }
    }
}

fn combine_history_and_timeline(
    history_list: &[&Operation],
    timeline: Vec<LogTimelineItem>,
    limit: usize,
) -> Vec<CombinedOpEntry> {
    let mut combined: Vec<(i64, CombinedOpEntry)> = timeline
        .into_iter()
        .map(|entry| {
            (
                timeline_item_timestamp(&entry),
                CombinedOpEntry::Timeline(entry),
            )
        })
        .collect();

    let seen_ids: HashSet<String> = combined
        .iter()
        .filter_map(|(_, entry)| match entry {
            CombinedOpEntry::Timeline(LogTimelineItem::Record(rec)) => Some(rec.op_id.clone()),
            _ => None,
        })
        .collect();

    for op_node in history_list {
        let op_id_hex = op_node.op_id.to_hex();
        if seen_ids.contains(op_id_hex.as_str()) {
            continue;
        }
        let ts_secs = op_node.metadata.timestamp_ms / 1000;
        combined.push((
            ts_secs,
            CombinedOpEntry::GraphOp {
                ts_secs,
                op_id_hex,
                command: op_node.metadata.command.clone(),
                description: op_node.metadata.description.clone(),
            },
        ));
    }
    combined.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    combined.truncate(limit);
    combined.into_iter().map(|(_, entry)| entry).collect()
}

pub(super) fn print_timeline_entry(entry: &LogTimelineItem, is_latest: bool) {
    match entry {
        LogTimelineItem::Record(rec) => {
            println!("{}", rec.format_agent_line(is_latest));
        }
        LogTimelineItem::LossySummary {
            archive,
            compressed_bytes,
        } => {
            println!("{}", archive.format_agent_line(*compressed_bytes));
        }
    }
}

fn print_combined_entry(entry: &CombinedOpEntry, is_latest: bool) {
    match entry {
        CombinedOpEntry::Timeline(timeline_entry) => {
            print_timeline_entry(timeline_entry, is_latest)
        }
        CombinedOpEntry::GraphOp {
            ts_secs,
            op_id_hex,
            command,
            description,
        } => {
            let glyph = if is_latest { '@' } else { 'o' };
            let short_id = match op_id_hex.char_indices().nth(8) {
                Some((byte_idx, _)) => &op_id_hex[..byte_idx],
                None => op_id_hex.as_str(),
            };
            let ts_compact = format_compact_utc(*ts_secs);
            let summary = truncate_summary(description, 96);
            if summary.is_empty() {
                println!("{glyph} {short_id:8} {ts_compact} {command:12} OK  ");
            } else {
                println!("{glyph} {short_id:8} {ts_compact} {command:12} OK   \"{summary}\"");
            }
        }
    }
}
