//! Module: taxis_cmd::view_cmd::explain — Path Visibility Explanation (`taxis view explain`)
//! File Path: src/bin/taxis_cmd/view_cmd/explain.rs
//! Architecture Role: Evaluates and explains why a candidate repository path is admitted or hidden
//!   under active `--scope` / worktree rules, `--fileset`, and overlay layers.

use std::collections::BTreeMap;

use fg_algorithms::query::FilesetExpr;
use fg_core::models::{Oid, ProjectionScope, ProjectionTier};
use fg_storage::{vfs_stat, EphemeralOverlay, OverlaySource};
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_fatal, print_json, reject, CliContext};
use super::super::repo_view::RepoView;
use super::scope::{build_effective_scope, load_base_tree_map, load_optional_overlay};
use super::tree::parse_view_tree_args;

#[derive(serde::Serialize)]
struct ViewExplainJson {
    ok: bool,
    engine: &'static str,
    operation: &'static str,
    path: String,
    visible: bool,
    rule_verdict: String,
    matched_rule: Option<String>,
    fileset_matched: Option<bool>,
    in_tree: bool,
    overlay_source: Option<&'static str>,
    tier: &'static str,
}

/// Executes `taxis view explain <path>`.
pub(super) fn handle_view_explain(ctx: &CliContext, args: &[String]) {
    let query = match parse_view_tree_args(args, true) {
        Ok(parsed) => parsed,
        Err(reason) => reject(CliTag::ERROR, reason),
    };
    let target_path = query.target_path.as_deref().unwrap_or("");
    let fileset = match query
        .fileset_raw
        .as_deref()
        .map(FilesetExpr::parse)
        .transpose()
    {
        Ok(expr) => expr,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(err) => fail_fatal(err),
    };
    let scope = match build_effective_scope(&view, &query.scope_rules) {
        Ok(built) => built.unwrap_or_else(|| ProjectionScope::whole(ProjectionTier::SystemTrunk)),
        Err(err) => reject(CliTag::ERROR, err),
    };
    let explain = scope.explain_path(target_path);
    let fileset_matched = fileset.as_ref().map(|expr| expr.matches(&explain.path));
    let combined_visible = explain.visible && fileset_matched.unwrap_or(true);

    let (base_map, base_commit) = match view.resolve_commit_and_tree(&query.revision) {
        Ok((commit_opt, tree_oid)) => {
            let loaded = load_base_tree_map(&view, &tree_oid).unwrap_or_else(|_| BTreeMap::new());
            (loaded, commit_opt.unwrap_or(Oid::ZERO))
        }
        Err(_) => (BTreeMap::new(), Oid::ZERO),
    };
    let overlay_opt = match load_optional_overlay(&view, query.session.as_deref(), base_commit) {
        Ok(loaded) => loaded,
        Err(err) => reject(CliTag::ERROR, err),
    };
    let empty_overlay = EphemeralOverlay::empty(base_commit, 0);
    let active_overlay = overlay_opt.as_ref().unwrap_or(&empty_overlay);
    let stat_opt = vfs_stat(&base_map, active_overlay, view.odb_router(), &explain.path)
        .ok()
        .flatten();
    let overlay_source = stat_opt.map(|stat| match stat.source {
        OverlaySource::Base => "base",
        OverlaySource::Overlay => "overlay",
    });
    let in_tree = stat_opt.is_some();

    let verdict_label = serde_json::to_value(explain.verdict)
        .ok()
        .and_then(|json_v| json_v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned());

    if ctx.json_mode {
        print_json(&ViewExplainJson {
            ok: true,
            engine: "taxis",
            operation: "view_explain",
            path: explain.path,
            visible: combined_visible,
            rule_verdict: verdict_label,
            matched_rule: explain.matched_rule,
            fileset_matched,
            in_tree,
            overlay_source,
            tier: explain.tier.as_str(),
        });
        return;
    }

    println!("Path Visibility Explanation:");
    println!("  path           : {}", explain.path);
    println!("  visible        : {combined_visible}");
    println!("  rule_verdict   : {verdict_label}");
    println!(
        "  matched_rule   : {}",
        explain.matched_rule.as_deref().unwrap_or("none")
    );
    if let Some(matched) = fileset_matched {
        println!("  fileset_match  : {matched}");
    }
    println!(
        "  tree_state     : {} ({})",
        if in_tree { "present" } else { "absent" },
        overlay_source.unwrap_or("none")
    );
}
