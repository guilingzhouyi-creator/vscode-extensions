//! Module: taxis_cmd::diagnostics_log_gc — Structured Timeline, Anomalies & Tiered Disk-GC
//! File Path: src/bin/taxis_cmd/diagnostics_log_gc.rs
//! Architecture Role: Implements `taxis diagnostics timeline | anomalies | gc | config`
//!   option parsing, query execution, and structured/JSON rendering for `diagnostics_tool`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

use fg_core::constants::cli::CliTag;
use fg_core::models::current_unix_seconds;
use fg_storage::{
    list_anomaly_traces, query_agent_log_timeline, run_tiered_disk_gc, LogTimelineItem,
};

use super::super::common::{fail_usage, is_compact_output_mode, print_json, reject, CliContext};
use super::super::pipeline_hooks::load_vault_hook_bundle;

struct TimelineQueryOptions {
    limit: usize,
    anomalies_only: bool,
    compact: bool,
    json_mode: bool,
}

fn parse_timeline_options(ctx: &CliContext, allow_anomalies_flag: bool) -> TimelineQueryOptions {
    let args = ctx.args.get(1..).unwrap_or(&[]);
    let (mut limit, mut anomalies_only, mut compact, mut json_mode, mut cursor) = (
        20usize,
        false,
        is_compact_output_mode(),
        ctx.json_mode,
        0usize,
    );
    while let Some(arg) = args.get(cursor).map(String::as_str) {
        match arg {
            "--anomalies" if allow_anomalies_flag => anomalies_only = true,
            "--compact" => compact = true,
            "--json" => json_mode = true,
            "--limit" => {
                let raw = args
                    .get(cursor + 1)
                    .map(String::as_str)
                    .unwrap_or_else(|| fail_diag_missing_limit());
                limit = parse_diag_positive_limit(raw);
                cursor += 1;
            }
            _ => match arg.strip_prefix("--limit=") {
                Some(raw) => limit = parse_diag_positive_limit(raw),
                None => fail_unknown_diag_option(arg),
            },
        }
        cursor += 1;
    }
    TimelineQueryOptions {
        limit,
        anomalies_only,
        compact,
        json_mode,
    }
}

#[cold]
fn fail_diag_missing_limit() -> ! {
    fail_usage("diagnostics: --limit requires a positive integer")
}

#[cold]
fn fail_unknown_diag_option(arg: &str) -> ! {
    fail_usage(format!("diagnostics: unknown option '{arg}'"))
}

fn parse_diag_positive_limit(raw: &str) -> usize {
    match raw.trim().parse::<usize>() {
        Ok(val) if val > 0 => val,
        _ => fail_usage(format!("diagnostics: invalid --limit value '{raw}'")),
    }
}

fn print_timeline_item(entry: &LogTimelineItem, is_latest: bool) {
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

/// Renders `taxis diagnostics timeline` in human, compact, or JSON format.
pub(super) fn handle_diagnostics_timeline(ctx: &CliContext) {
    let options = parse_timeline_options(ctx, true);
    let timeline = query_agent_log_timeline(&ctx.git_dir, options.limit, options.anomalies_only);

    if options.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "diagnostics_timeline",
            "anomalies_only": options.anomalies_only,
            "count": timeline.len(),
            "items": timeline,
        }));
        return;
    }

    if !options.compact {
        println!(
            "=== Taxis Agent Log Timeline (limit={}, anomalies_only={}) ===",
            options.limit, options.anomalies_only
        );
    }
    if timeline.is_empty() {
        if !options.compact {
            println!("  (No structured operation or anomaly traces recorded)");
        }
        return;
    }
    for (idx, entry) in timeline.iter().enumerate() {
        print_timeline_item(entry, idx == 0);
    }
}

/// Renders `taxis diagnostics anomalies` in human, compact, or JSON format.
pub(super) fn handle_diagnostics_anomalies(ctx: &CliContext) {
    let options = parse_timeline_options(ctx, false);
    let traces = list_anomaly_traces(&ctx.git_dir, options.limit);

    if options.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "diagnostics_anomalies",
            "count": traces.len(),
            "traces": traces,
        }));
        return;
    }

    if !options.compact {
        println!("=== Taxis Immune Anomaly & ±3d Context Traces ===");
    }
    if traces.is_empty() {
        if !options.compact {
            println!("  (No anomaly traces recorded)");
        }
        return;
    }
    for rec in &traces {
        println!("{}", rec.format_agent_line(false));
    }
}

/// Executes `taxis diagnostics gc` tiered disk garbage collection and prints the summary.
pub(super) fn handle_diagnostics_gc(ctx: &CliContext) {
    let args = ctx.args.get(1..).unwrap_or(&[]);
    let mut dry_run = false;
    let mut force = false;
    let mut json_mode = ctx.json_mode;

    for arg in args {
        match arg.as_str() {
            "--dry-run" | "-n" => dry_run = true,
            "--force" | "-f" => force = true,
            "--json" => json_mode = true,
            _ => fail_unknown_diag_option(arg),
        }
    }

    let policy = load_vault_hook_bundle(&ctx.git_dir).log_retention;
    let report = match run_tiered_disk_gc(
        &ctx.git_dir,
        &policy,
        current_unix_seconds(),
        force,
        dry_run,
    ) {
        Ok(report) => report,
        Err(err) => reject(CliTag::ERROR, format!("run tiered disk gc: {err}")),
    };

    if json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "diagnostics_gc",
            "dry_run": report.dry_run,
            "skipped_disabled": report.skipped_disabled,
            "anomaly_context_pinned": report.anomaly_context_pinned,
            "hot_segments_kept": report.hot_segments_kept,
            "lossy_compressed_segments": report.lossy_compressed_segments,
            "expired_segments_deleted": report.expired_segments_deleted,
            "reclaimed_bytes": report.reclaimed_bytes,
            "anomaly_files_preserved": report.anomaly_files_preserved,
        }));
        return;
    }

    println!("=== Taxis Tiered Log Disk-GC Report ===");
    println!("  dry_run                   : {}", report.dry_run);
    println!("  skipped_disabled          : {}", report.skipped_disabled);
    println!(
        "  anomaly_context_pinned    : {}",
        report.anomaly_context_pinned
    );
    println!("  hot_segments_kept         : {}", report.hot_segments_kept);
    println!(
        "  lossy_compressed_segments : {}",
        report.lossy_compressed_segments
    );
    println!(
        "  expired_segments_deleted  : {}",
        report.expired_segments_deleted
    );
    println!("  reclaimed_bytes           : {}", report.reclaimed_bytes);
    println!(
        "  anomaly_files_preserved   : {}",
        report.anomaly_files_preserved
    );
}

/// Prints the active `LogRetentionPolicy` for `taxis diagnostics config`.
pub(super) fn handle_diagnostics_config(ctx: &CliContext) {
    let args = ctx.args.get(1..).unwrap_or(&[]);
    let mut json_mode = ctx.json_mode;
    for arg in args {
        match arg.as_str() {
            "--json" => json_mode = true,
            _ => fail_unknown_diag_option(arg),
        }
    }

    let policy = load_vault_hook_bundle(&ctx.git_dir).log_retention;
    if json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "diagnostics_config",
            "auto_gc_enabled": policy.auto_gc_enabled,
            "anomaly_window_days": policy.anomaly_window_days,
            "lossy_compress_after_days": policy.lossy_compress_after_days,
            "expire_after_days": policy.expire_after_days,
            "max_hot_disk_bytes": policy.max_hot_disk_bytes,
        }));
        return;
    }

    println!("=== Taxis Diagnostics Log-Retention Config ===");
    println!("  auto_gc_enabled           : {}", policy.auto_gc_enabled);
    println!(
        "  anomaly_window_days       : {}",
        policy.anomaly_window_days
    );
    println!(
        "  lossy_compress_after_days : {}",
        policy.lossy_compress_after_days
    );
    println!("  expire_after_days         : {}", policy.expire_after_days);
    println!(
        "  max_hot_disk_bytes        : {}",
        policy.max_hot_disk_bytes
    );
}
