//! Module: taxis_cmd::view_cmd — First-Class Projection & Visibility Inspection (`taxis view`)
//! File Path: src/bin/taxis_cmd/view_cmd/mod.rs
//! Architecture Role: Exposes unified visibility inspection across fractal projection scopes,
//!   composable `fileset`/`revset` queries, LayerFS-style `.txo` overlay stacks, and `OPLG` state diffs.
//! Dependencies & Triggers: Dispatched by `taxis view [status|tree|explain|commits|layers|op-diff]`.
//! Responsibilities: Parse subcommand selection and report `view status` summaries cleanly.
//! Exit Semantics & Design Rationale: Read-only across both `Normal` and `Strict` repositories; never
//!   mutates container sections, ODB objects, or overlay sessions.

mod commits;
mod explain;
mod layers;
mod op_diff;
mod revset_graph;
mod scope;
mod tree;

use fg_core::models::RepoMode;
use fg_storage::OverlayStore;
use fg_topology::OperationGraph;

use super::common::{fail_fatal, print_json, reject, CliContext};
use super::repo_mode::resolve_repo_mode;
use super::repo_view::RepoView;
use scope::{relative_worktree_key, resolve_worktree_scope};

/// Dispatches `taxis view [status|tree|explain|commits|layers|op-diff]`.
pub fn handle_view(ctx: &CliContext) {
    let sub = ctx.args.first().map(String::as_str).unwrap_or("status");
    match sub {
        "status" => {
            let tail = if ctx.args.is_empty() {
                &[][..]
            } else {
                &ctx.args[1..]
            };
            handle_view_status(ctx, tail);
        }
        "tree" => tree::handle_view_tree(ctx, &ctx.args[1..]),
        "explain" => explain::handle_view_explain(ctx, &ctx.args[1..]),
        "commits" => commits::handle_view_commits(ctx, &ctx.args[1..]),
        "layers" => layers::handle_view_layers(ctx, &ctx.args[1..]),
        "op-diff" | "opdiff" => op_diff::handle_view_op_diff(ctx, &ctx.args[1..]),
        "-h" | "--help" | "help" => print_view_help(),
        other if other.starts_with('-') => handle_view_status(ctx, &ctx.args),
        other => reject(
            fractal_git::constants::cli::CliTag::ERROR,
            format!(
                "unknown 'taxis view' subcommand '{other}'; expected one of: \
                 status, tree, explain, commits, layers, op-diff"
            ),
        ),
    }
}

fn print_view_help() {
    println!("Usage: taxis view <subcommand> [options]");
    println!();
    println!("Subcommands:");
    println!("  status                                      Summarize mode, active scope, layers, and latest op");
    println!("  tree [--rev R] [--scope S]... [--fileset F] [--session ID] [--hidden]");
    println!("                                              List visible paths (and hidden counts) under projection");
    println!("  explain <path> [--scope S]... [--fileset F] [--session ID]");
    println!(
        "                                              Explain why <path> is visible or excluded"
    );
    println!("  commits [--revset R] [--fileset F] [--scope S]... [-n N]");
    println!("                                              Evaluate composable revset/fileset history queries");
    println!("  layers [--session ID]                       Inspect LayerFS-style ephemeral overlay stack");
    println!("  op-diff [<op_a> [<op_b>]]                   Diff repository views between OPLG operations");
}

#[derive(serde::Serialize)]
struct ViewStatusJson {
    ok: bool,
    engine: &'static str,
    operation: &'static str,
    repo_mode: &'static str,
    branch: Option<String>,
    head_oid: Option<String>,
    worktree_rel: String,
    scope_tier: Option<&'static str>,
    scope_includes: Vec<String>,
    scope_excludes: Vec<String>,
    overlay_layer_count: usize,
    latest_op_id: Option<String>,
}

fn handle_view_status(ctx: &CliContext, args: &[String]) {
    if !args.is_empty() {
        reject(
            fractal_git::constants::cli::CliTag::ERROR,
            format!(
                "'taxis view status' does not accept unexpected argument '{}'",
                args[0]
            ),
        );
    }
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(err) => fail_fatal(err),
    };
    let mode = resolve_repo_mode(view.git_dir()).unwrap_or(RepoMode::Strict);
    let head_branch = view.head_branch().ok().flatten().map(|(name, _)| name);
    let head_oid = view.head_commit().ok().flatten().map(|oid| oid.to_hex());
    let worktree_rel = relative_worktree_key(&view);
    let active_scope = resolve_worktree_scope(&view, &worktree_rel);
    let overlay_layer_count = if mode.is_strict() {
        OverlayStore::open_default(view.common_dir())
            .inspect_layer_stack()
            .map_or(0, |layers| layers.len())
    } else {
        0
    };
    let latest_op_id = OperationGraph::load_or_init(view.git_dir())
        .ok()
        .and_then(|graph| graph.current_head)
        .map(|oid| oid.to_hex());

    let (scope_tier, scope_includes, scope_excludes) = match &active_scope {
        Some(scope) => (
            Some(scope.tier.as_str()),
            scope.include_patterns.clone(),
            scope.exclude_patterns.clone(),
        ),
        None => (None, Vec::new(), Vec::new()),
    };

    if ctx.json_mode {
        print_json(&ViewStatusJson {
            ok: true,
            engine: "taxis",
            operation: "view_status",
            repo_mode: mode.as_str(),
            branch: head_branch,
            head_oid,
            worktree_rel,
            scope_tier,
            scope_includes,
            scope_excludes,
            overlay_layer_count,
            latest_op_id,
        });
        return;
    }

    println!("Taxis View Status:");
    println!("  repo_mode      : {}", mode.as_str());
    println!(
        "  head           : {} ({})",
        head_branch.as_deref().unwrap_or("detached"),
        head_oid.as_deref().unwrap_or("unborn")
    );
    println!(
        "  worktree       : {}",
        if worktree_rel.is_empty() {
            "<main>"
        } else {
            &worktree_rel
        }
    );
    match active_scope {
        Some(scope) if !scope.is_whole() => {
            println!("  scope_tier     : {}", scope.tier.as_str());
            println!("  includes       : {}", scope.include_patterns.join(", "));
            if !scope.exclude_patterns.is_empty() {
                println!("  excludes       : {}", scope.exclude_patterns.join(", "));
            }
        }
        Some(scope) => {
            println!("  scope_tier     : {} (whole tree)", scope.tier.as_str());
        }
        None => println!("  scope          : unrestricted"),
    }
    println!("  overlay_layers : {overlay_layer_count}");
    println!(
        "  latest_op      : {}",
        latest_op_id.as_deref().unwrap_or("none")
    );
}
