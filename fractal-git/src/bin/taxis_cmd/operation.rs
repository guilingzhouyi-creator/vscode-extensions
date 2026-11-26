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

use std::collections::BTreeMap;
use std::path::Path;

use fg_core::models::{current_unix_seconds, Oid};
use fg_native::MutationOutcome;
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, OperationGraph, RepoViewSnapshot};

use super::common::{print_json, CliContext};
use super::container_transaction::{record_op_in_txn, run_container_txn};
use super::workflow_state::has_native_container;

#[path = "operation_structured.rs"]
mod structured;

use fg_storage::query_agent_log_timeline;
use structured::{
    parse_operation_options, print_timeline_entry, record_structured_and_daily_gc,
    render_combined_history, StructuredOpMeta,
};

/// Parameters for recording a HEAD-advancing repository operation.
pub(crate) struct HeadOperationSpec<'a> {
    pub git_dir: &'a Path,
    pub head_oid: Oid,
    pub branch_or_ref: Option<&'a str>,
    pub actor: &'a str,
    pub command: &'a str,
    pub description: String,
}

/// Records a repository state snapshot into the `OperationGraph` and structured log (best-effort).
pub(crate) fn record_head_operation(spec: HeadOperationSpec<'_>) {
    let now_secs = current_unix_seconds();
    let current_time_ms = now_secs.saturating_mul(1000);
    let git_dir = spec.git_dir;
    let command = spec.command;
    let branch_or_ref = spec.branch_or_ref;
    let summary = spec.description.clone();
    let persisted_op_id = if has_native_container(git_dir) {
        let description = spec.description;
        run_container_txn(git_dir, |txn| {
            let outcome = record_op_in_txn(txn, spec.head_oid, spec.actor, command, description);
            Ok(match outcome {
                Ok(op_id) => MutationOutcome::Commit(Ok(op_id)),
                Err(err) => MutationOutcome::Unchanged(Err(err)),
            })
        })
        .ok()
    } else {
        persist_disk_op_graph(spec, current_time_ms)
    };

    if let Some(op_id) = persisted_op_id {
        let meta = StructuredOpMeta {
            git_dir,
            op_id,
            command,
            branch_or_ref,
            summary: &summary,
            now_secs,
        };
        record_structured_and_daily_gc(&meta);
    }
}

fn persist_disk_op_graph(spec: HeadOperationSpec<'_>, current_time_ms: i64) -> Option<Oid> {
    let mut op_graph = OperationGraph::load_or_init(spec.git_dir).ok()?;
    let ref_store = DiskRefStore::new(spec.git_dir);
    let mut branches = BTreeMap::new();
    if let Ok(all_refs) = ref_store.list_all() {
        for (name, oid) in all_refs {
            branches.insert(name, oid);
        }
    }
    if let Some(ref_or_branch) = spec.branch_or_ref {
        let full_ref = if ref_or_branch.starts_with("refs/") {
            ref_or_branch.to_string()
        } else {
            format!("refs/heads/{ref_or_branch}")
        };
        branches.insert(full_ref, spec.head_oid);
    }

    let view_snapshot = RepoViewSnapshot {
        head_oid: Some(spec.head_oid),
        branches,
        staged_promotions: Vec::new(),
        timestamp_ms: current_time_ms,
    };

    op_graph
        .record_operation(
            view_snapshot,
            spec.actor.to_string(),
            spec.command,
            spec.description,
            current_time_ms,
        )
        .ok()
}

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
