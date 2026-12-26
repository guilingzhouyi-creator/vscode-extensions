//! Module: taxis_cmd::view_cmd::op_diff — Operation Log Snapshot Diff (`OPLG`)
//! File Path: src/bin/taxis_cmd/view_cmd/op_diff.rs
//! Architecture Role: Implements `taxis view op-diff [<op_a> [<op_b>]] [--json]`.
//! Dependencies & Triggers: Invoked by `view_cmd::handle_view`; reads `fg_topology::OperationGraph`.
//! Responsibilities: Resolve operation IDs (supporting hex prefixes or defaulting to latest op vs
//!   its first parent) and compute branch/HEAD/promotion snapshot deltas.

use std::collections::BTreeMap;

use fg_core::models::Oid;
use fg_topology::{Operation, OperationGraph};
use fractal_git::constants::cli::CliTag;

use super::super::common::{print_json, reject, CliContext};

#[derive(serde::Serialize)]
struct BranchMoveJson {
    branch: String,
    from: String,
    to: String,
}

#[derive(serde::Serialize)]
struct ViewOpDiffJson {
    ok: bool,
    engine: &'static str,
    operation: &'static str,
    from_op_id: Option<String>,
    to_op_id: String,
    to_command: String,
    to_description: String,
    head_before: Option<String>,
    head_after: Option<String>,
    head_changed: bool,
    branches_added: BTreeMap<String, String>,
    branches_removed: BTreeMap<String, String>,
    branches_moved: Vec<BranchMoveJson>,
    promotions_added: Vec<String>,
    promotions_removed: Vec<String>,
}

/// Executes `taxis view op-diff [<op_a> [<op_b>]] [--json]`.
pub(super) fn handle_view_op_diff(ctx: &CliContext, args: &[String]) {
    if args.len() > 2 {
        reject(
            CliTag::ERROR,
            "usage: taxis view op-diff [<op_a> [<op_b>]] [--json]",
        );
    }
    let graph = match OperationGraph::load_or_init(&ctx.git_dir) {
        Ok(loaded) => loaded,
        Err(err) => reject(CliTag::ERROR, format!("load operation graph: {err}")),
    };

    let (before_opt, after): (Option<&Operation>, &Operation) = match args.len() {
        0 => {
            let Some(head_id) = graph.current_head else {
                reject(
                    CliTag::ERROR,
                    "operation log has no recorded operations yet",
                );
            };
            let Some(latest) = graph.operations.get(&head_id) else {
                reject(CliTag::ERROR, "latest operation id missing from OPLG index");
            };
            let parent = latest
                .parent_ids
                .first()
                .and_then(|pid| graph.operations.get(pid));
            (parent, latest)
        }
        1 => {
            let target = resolve_op_prefix(&graph, &args[0]);
            let parent = target
                .parent_ids
                .first()
                .and_then(|pid| graph.operations.get(pid));
            (parent, target)
        }
        2 => {
            let from_op = resolve_op_prefix(&graph, &args[0]);
            let to_op = resolve_op_prefix(&graph, &args[1]);
            (Some(from_op), to_op)
        }
        _ => reject(
            CliTag::ERROR,
            "usage: taxis view op-diff [<op_a> [<op_b>]] [--json]",
        ),
    };

    let head_before = before_opt.and_then(|op| op.view.head_oid);
    let head_after = after.view.head_oid;
    let head_changed = head_before != head_after;

    let empty_branches: BTreeMap<String, Oid> = BTreeMap::new();
    let before_branches = before_opt
        .map(|op| &op.view.branches)
        .unwrap_or(&empty_branches);
    let after_branches = &after.view.branches;

    let mut branches_added = BTreeMap::new();
    let mut branches_removed = BTreeMap::new();
    let mut branches_moved = Vec::new();

    for (branch_name, new_oid) in after_branches {
        match before_branches.get(branch_name) {
            None => {
                branches_added.insert(branch_name.clone(), new_oid.to_hex());
            }
            Some(old_oid) if old_oid != new_oid => {
                branches_moved.push(BranchMoveJson {
                    branch: branch_name.clone(),
                    from: old_oid.to_hex(),
                    to: new_oid.to_hex(),
                });
            }
            Some(_) => {}
        }
    }
    for (branch_name, old_oid) in before_branches {
        if !after_branches.contains_key(branch_name) {
            branches_removed.insert(branch_name.clone(), old_oid.to_hex());
        }
    }

    let empty_promos: Vec<String> = Vec::new();
    let before_promos = before_opt
        .map(|op| &op.view.staged_promotions)
        .unwrap_or(&empty_promos);
    let after_promos = &after.view.staged_promotions;
    let promotions_added: Vec<String> = after_promos
        .iter()
        .filter(|promo| !before_promos.contains(*promo))
        .cloned()
        .collect();
    let promotions_removed: Vec<String> = before_promos
        .iter()
        .filter(|promo| !after_promos.contains(*promo))
        .cloned()
        .collect();

    if ctx.json_mode {
        print_json(&ViewOpDiffJson {
            ok: true,
            engine: "taxis",
            operation: "view_op_diff",
            from_op_id: before_opt.map(|op| op.op_id.to_hex()),
            to_op_id: after.op_id.to_hex(),
            to_command: after.metadata.command.clone(),
            to_description: after.metadata.description.clone(),
            head_before: head_before.map(|oid| oid.to_hex()),
            head_after: head_after.map(|oid| oid.to_hex()),
            head_changed,
            branches_added,
            branches_removed,
            branches_moved,
            promotions_added,
            promotions_removed,
        });
        return;
    }

    let before_short = before_opt.map_or_else(
        || "<empty>".to_owned(),
        |op| op.op_id.to_hex()[..12].to_owned(),
    );
    println!(
        "Operation View Diff ({before_short} -> {}):",
        &after.op_id.to_hex()[..12]
    );
    println!(
        "  command        : {} ({})",
        after.metadata.command, after.metadata.description
    );
    println!(
        "  head           : {} -> {} (changed={head_changed})",
        head_before.map_or_else(|| "none".to_owned(), |oid| oid.to_hex()),
        head_after.map_or_else(|| "none".to_owned(), |oid| oid.to_hex())
    );
    println!(
        "  branches       : +{} -{} moved={}",
        branches_added.len(),
        branches_removed.len(),
        branches_moved.len()
    );
    for (name, oid) in &branches_added {
        println!("    + {name} -> {oid}");
    }
    for (name, oid) in &branches_removed {
        println!("    - {name} (was {oid})");
    }
    for moved in &branches_moved {
        println!("    ~ {}: {} -> {}", moved.branch, moved.from, moved.to);
    }
}

fn resolve_op_prefix<'a>(graph: &'a OperationGraph, query: &str) -> &'a Operation {
    let needle = query.trim().to_ascii_lowercase();
    let matches: Vec<&Operation> = graph
        .operations
        .values()
        .filter(|op| op.op_id.to_hex().starts_with(&needle))
        .collect();
    match matches.len() {
        1 => matches[0],
        0 => reject(
            CliTag::ERROR,
            format!("no operation id matches prefix '{query}'"),
        ),
        count => reject(
            CliTag::ERROR,
            format!("ambiguous operation prefix '{query}' matches {count} operations"),
        ),
    }
}
