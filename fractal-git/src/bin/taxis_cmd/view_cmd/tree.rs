//! Module: taxis_cmd::view_cmd::tree — Tree Projection View (`taxis view tree`)
//! File Path: src/bin/taxis_cmd/view_cmd/tree.rs
//! Architecture Role: Implements `taxis view tree` and option parsing shared with `view_cmd::explain`.

use fg_algorithms::query::FilesetExpr;
use fg_core::models::Oid;
use fg_storage::{project_overlay_tree, EphemeralOverlay, OverlaySource};
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_fatal, print_json, reject, CliContext};
use super::super::repo_view::RepoView;
use super::scope::{build_effective_scope, load_base_tree_map, load_optional_overlay};

pub(super) struct TreeQueryArgs {
    pub(super) revision: String,
    pub(super) scope_rules: Vec<String>,
    pub(super) fileset_raw: Option<String>,
    pub(super) session: Option<String>,
    pub(super) show_hidden: bool,
    pub(super) target_path: Option<String>,
}

pub(super) fn parse_view_tree_args(
    args: &[String],
    expect_path: bool,
) -> Result<TreeQueryArgs, String> {
    let mut parsed = TreeQueryArgs {
        revision: "HEAD".to_owned(),
        scope_rules: Vec::new(),
        fileset_raw: None,
        session: None,
        show_hidden: false,
        target_path: None,
    };
    let mut cursor = 0usize;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        match arg {
            "--rev" => {
                let next_val = args
                    .get(cursor)
                    .ok_or_else(|| "--rev requires a revision".to_owned())?;
                parsed.revision = next_val.clone();
                cursor += 1;
            }
            "--scope" => {
                let next_val = args
                    .get(cursor)
                    .ok_or_else(|| "--scope requires a rule or pattern".to_owned())?;
                parsed.scope_rules.push(next_val.clone());
                cursor += 1;
            }
            "--fileset" => {
                let next_val = args
                    .get(cursor)
                    .ok_or_else(|| "--fileset requires an expression".to_owned())?;
                parsed.fileset_raw = Some(next_val.clone());
                cursor += 1;
            }
            "--session" => {
                let next_val = args
                    .get(cursor)
                    .ok_or_else(|| "--session requires an overlay session id".to_owned())?;
                parsed.session = Some(next_val.clone());
                cursor += 1;
            }
            "--hidden" if !expect_path => parsed.show_hidden = true,
            other if other.starts_with("--scope=") => {
                if let Some((_, pat)) = other.split_once('=') {
                    parsed.scope_rules.push(pat.to_owned());
                }
            }
            other if other.starts_with("--fileset=") => {
                if let Some((_, expr)) = other.split_once('=') {
                    parsed.fileset_raw = Some(expr.to_owned());
                }
            }
            other if other.starts_with('-') => {
                return Err(format!("unsupported option '{other}' for taxis view"));
            }
            positional if expect_path && parsed.target_path.is_none() => {
                parsed.target_path = Some(positional.to_owned());
            }
            other => {
                return Err(format!("unexpected positional argument '{other}'"));
            }
        }
    }
    if expect_path && parsed.target_path.is_none() {
        return Err("taxis view explain requires a repository-relative <path>".to_owned());
    }
    Ok(parsed)
}

#[derive(serde::Serialize)]
struct ProjectedEntryJson {
    path: String,
    source: &'static str,
    oid: String,
    size: usize,
}

#[derive(serde::Serialize)]
struct ViewTreeJson {
    ok: bool,
    engine: &'static str,
    operation: &'static str,
    revision: String,
    tree_oid: String,
    session: Option<String>,
    visible_count: usize,
    hidden_count: usize,
    entries: Vec<ProjectedEntryJson>,
    hidden_paths: Vec<String>,
}

/// Executes `taxis view tree`.
pub(super) fn handle_view_tree(ctx: &CliContext, args: &[String]) {
    let query = match parse_view_tree_args(args, false) {
        Ok(parsed) => parsed,
        Err(reason) => reject(CliTag::ERROR, reason),
    };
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
        Ok(built) => built,
        Err(err) => reject(CliTag::ERROR, err),
    };

    let (commit_opt, tree_oid) = match view.resolve_commit_and_tree(&query.revision) {
        Ok(resolved) => resolved,
        Err(err) => reject(CliTag::ERROR, err),
    };
    let base_map = match load_base_tree_map(&view, &tree_oid) {
        Ok(loaded) => loaded,
        Err(err) => reject(CliTag::ERROR, err),
    };
    let base_commit = commit_opt.unwrap_or(Oid::ZERO);
    let overlay_opt = match load_optional_overlay(&view, query.session.as_deref(), base_commit) {
        Ok(loaded) => loaded,
        Err(err) => reject(CliTag::ERROR, err),
    };
    let empty_overlay = EphemeralOverlay::empty(base_commit, 0);
    let active_overlay = overlay_opt.as_ref().unwrap_or(&empty_overlay);

    let full_entries = project_overlay_tree(&base_map, active_overlay, None);
    let mut visible_entries = Vec::new();
    let mut hidden_paths = Vec::new();
    let mut hidden_count = 0usize;

    for entry in full_entries {
        let scope_ok = scope
            .as_ref()
            .is_none_or(|filter| filter.admits(&entry.path));
        let fileset_ok = fileset
            .as_ref()
            .is_none_or(|expr| expr.matches(&entry.path));
        if scope_ok && fileset_ok {
            visible_entries.push(ProjectedEntryJson {
                path: entry.path,
                source: match entry.source {
                    OverlaySource::Base => "base",
                    OverlaySource::Overlay => "overlay",
                },
                oid: entry.oid.to_hex(),
                size: entry.size,
            });
        } else {
            hidden_count += 1;
            if query.show_hidden {
                hidden_paths.push(entry.path);
            }
        }
    }

    if ctx.json_mode {
        print_json(&ViewTreeJson {
            ok: true,
            engine: "taxis",
            operation: "view_tree",
            revision: query.revision,
            tree_oid: tree_oid.to_hex(),
            session: query.session,
            visible_count: visible_entries.len(),
            hidden_count,
            entries: visible_entries,
            hidden_paths,
        });
        return;
    }

    println!(
        "Projected view ({}, tree={}, visible={}, hidden={}):",
        query.revision,
        &tree_oid.to_hex()[..12.min(tree_oid.to_hex().len())],
        visible_entries.len(),
        hidden_count
    );
    for entry in &visible_entries {
        println!("  [{}] {}", entry.source, entry.path);
    }
    if query.show_hidden && !hidden_paths.is_empty() {
        println!("Hidden paths ({}):", hidden_paths.len());
        for hidden in &hidden_paths {
            println!("  [hidden] {hidden}");
        }
    }
}
