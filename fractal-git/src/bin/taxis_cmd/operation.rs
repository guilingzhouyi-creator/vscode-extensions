//! Module: taxis_cmd::operation — Operation Log Inspection & Recording
//! File Path: src/bin/taxis_cmd/operation.rs
//! Architecture Role: Displays recorded Operation Log DAG history, outputs JSON arrays of
//!   historical repository mutations, and provides the unified helper for recording HEAD-advancing
//!   operations across commit, reset, merge, rebase, cherry-pick, and revert.
//! Dependencies & Triggers: Dispatched by `taxis operation` / `taxis op`, and called by mutating
//!   commands to append snapshots to `OperationGraph`.
//! Responsibilities: Formats and outputs the repository's chronological operation ledger and
//!   captures atomic branch/HEAD snapshots.
//! Exit Semantics & Design Rationale: Exits 0 on query; displays informative message if empty.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use fg_storage::query_agent_log_timeline;
use fractal_git::constants::cli::CliTag;
use fractal_git::OperationGraph;

use super::common::{print_json, CliContext};

#[path = "operation_structured.rs"]
mod structured;

use structured::{parse_operation_options, print_timeline_entry, render_combined_history};

/// Displays recorded operation log or outputs JSON array of historical operations.
pub fn handle_operation(ctx: &CliContext) {
    let options = parse_operation_options(&ctx.args);
    if options.anomalies_only {
        let timeline = query_agent_log_timeline(&ctx.git_dir, options.limit, true);
        if ctx.json_mode {
            print_json(&timeline);
        } else {
            if !options.compact {
                println!("=== Taxis Pinned Anomaly & ±3d Context Traces ===");
            }
            if timeline.is_empty() && !options.compact {
                println!("  (No pinned anomaly traces recorded)");
            }
            for (idx, entry) in timeline.iter().enumerate() {
                print_timeline_entry(entry, idx == 0);
            }
        }
        return;
    }

    let op_graph = match OperationGraph::load_or_init(&ctx.git_dir) {
        Ok(graph) => graph,
        Err(load_err) => {
            eprintln!(
                "{} Failed to load operation graph: {}",
                CliTag::ERROR,
                load_err
            );
            return;
        }
    };

    let history_list = op_graph.history(options.limit);
    if ctx.json_mode {
        print_json(&history_to_json(&history_list));
    } else {
        let timeline = query_agent_log_timeline(&ctx.git_dir, options.limit, false);
        render_combined_history(&history_list, timeline, &options);
    }
}

fn history_to_json(history_list: &[&fractal_git::Operation]) -> Vec<serde_json::Value> {
    history_list
        .iter()
        .map(|op_node| {
            serde_json::json!({
                "operation_id": op_node.op_id.to_hex(),
                "actor": op_node.metadata.actor,
                "command": op_node.metadata.command,
                "description": op_node.metadata.description,
                "timestamp_ms": op_node.metadata.timestamp_ms,
            })
        })
        .collect()
}
