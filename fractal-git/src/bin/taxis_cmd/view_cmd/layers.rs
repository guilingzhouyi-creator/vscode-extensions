//! Module: taxis_cmd::view_cmd::layers — LayerFS-Style Overlay Stack Viewer
//! File Path: src/bin/taxis_cmd/view_cmd/layers.rs
//! Architecture Role: Implements `taxis view layers [--session <id>] [--json]` for non-destructive
//!   inspection of `.txo` overlay layers and per-session file deltas.
//! Dependencies & Triggers: Invoked by `view_cmd::handle_view`.
//! Responsibilities: Enumerate overlay sessions via `OverlayStore::inspect_layer_stack` and report
//!   per-path `VfsDiffSummary` when `--session` is requested.

use std::collections::BTreeMap;

use fg_core::models::{Oid, RepoMode};
use fg_storage::{vfs_diff_summary, OverlayStore, VfsDiffSummary};
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_fatal, print_json, reject, CliContext};
use super::super::repo_mode::resolve_repo_mode;
use super::super::repo_view::RepoView;
use super::scope::load_base_tree_map;

#[derive(serde::Serialize)]
struct LayerSummaryJson {
    session: String,
    base_commit: String,
    scope_hash: u64,
    upsert_count: usize,
    delete_count: usize,
    total_overlay_bytes: usize,
    healthy: bool,
    detail: Option<String>,
}

#[derive(serde::Serialize)]
struct SessionDeltaJson {
    session: String,
    added: Vec<String>,
    modified: Vec<String>,
    deleted: Vec<String>,
}

#[derive(serde::Serialize)]
struct ViewLayersJson {
    ok: bool,
    engine: &'static str,
    operation: &'static str,
    repo_mode: &'static str,
    overlays_supported: bool,
    layers: Vec<LayerSummaryJson>,
    session_delta: Option<SessionDeltaJson>,
}

/// Executes `taxis view layers [--session <id>] [--json]`.
pub(super) fn handle_view_layers(ctx: &CliContext, args: &[String]) {
    let mut session_filter: Option<String> = None;
    let mut unsupported_arg: Option<&str> = None;
    let mut cursor = 0usize;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        if arg == "--session" {
            let Some(next_id) = args.get(cursor) else {
                reject(CliTag::ERROR, "--session requires an overlay session id");
            };
            session_filter = Some(next_id.clone());
            cursor += 1;
        } else if let Some(raw_id) = arg.strip_prefix("--session=") {
            session_filter = Some(raw_id.to_owned());
        } else {
            unsupported_arg = Some(arg);
            break;
        }
    }
    if let Some(arg) = unsupported_arg {
        reject(
            CliTag::ERROR,
            format!("unsupported option '{arg}' for 'taxis view layers'"),
        );
    }

    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(err) => fail_fatal(err),
    };
    let mode = resolve_repo_mode(view.git_dir()).unwrap_or(RepoMode::Strict);
    if !mode.is_strict() {
        if ctx.json_mode {
            print_json(&ViewLayersJson {
                ok: true,
                engine: "taxis",
                operation: "view_layers",
                repo_mode: mode.as_str(),
                overlays_supported: false,
                layers: Vec::new(),
                session_delta: None,
            });
            return;
        }
        println!(
            "Overlay layer stack: inactive (repository initialized in immutable 'normal' mode)"
        );
        return;
    }

    let store = OverlayStore::open_default(view.common_dir());
    let stack = match store.inspect_layer_stack() {
        Ok(found) => found,
        Err(err) => reject(CliTag::ERROR, format!("inspect overlay layers: {err}")),
    };

    let layers: Vec<LayerSummaryJson> = stack
        .into_iter()
        .map(|summary| LayerSummaryJson {
            session: summary.session,
            base_commit: summary.base_commit.to_hex(),
            scope_hash: summary.scope_hash,
            upsert_count: summary.upsert_count,
            delete_count: summary.delete_count,
            total_overlay_bytes: summary.total_overlay_bytes,
            healthy: summary.healthy,
            detail: summary.detail,
        })
        .collect();

    let session_delta = session_filter
        .as_deref()
        .map(|session_id| compute_session_delta(&view, &store, session_id));

    if ctx.json_mode {
        print_json(&ViewLayersJson {
            ok: true,
            engine: "taxis",
            operation: "view_layers",
            repo_mode: mode.as_str(),
            overlays_supported: true,
            layers,
            session_delta,
        });
        return;
    }

    if layers.is_empty() {
        println!("Overlay layer stack: 0 active sessions");
    } else {
        println!("Overlay layer stack ({} session(s)):", layers.len());
        for layer in &layers {
            println!(
                "  {} base={} upserts={} deletes={} bytes={} healthy={}",
                layer.session,
                &layer.base_commit[..12.min(layer.base_commit.len())],
                layer.upsert_count,
                layer.delete_count,
                layer.total_overlay_bytes,
                layer.healthy
            );
        }
    }

    if let Some(delta) = session_delta {
        println!("Session '{}' delta:", delta.session);
        println!(
            "  added={} modified={} deleted={}",
            delta.added.len(),
            delta.modified.len(),
            delta.deleted.len()
        );
        for path in &delta.added {
            println!("    + {path}");
        }
        for path in &delta.modified {
            println!("    ~ {path}");
        }
        for path in &delta.deleted {
            println!("    - {path}");
        }
    }
}

fn compute_session_delta(
    view: &RepoView,
    store: &OverlayStore,
    session_id: &str,
) -> SessionDeltaJson {
    let head_base = view.head_commit().ok().flatten().unwrap_or(Oid::ZERO);
    let overlay = match store.load_or_init(session_id, head_base, 0) {
        Ok(loaded) => loaded,
        Err(err) => reject(CliTag::ERROR, format!("load overlay '{session_id}': {err}")),
    };
    let anchor = if overlay.base_commit == Oid::ZERO {
        head_base
    } else {
        overlay.base_commit
    };
    let base_map = if anchor == Oid::ZERO {
        BTreeMap::new()
    } else {
        view.object(&anchor)
            .ok()
            .and_then(|commit_obj| {
                fg_algorithms::traverse::commit_tree_oid(&commit_obj.payload).ok()
            })
            .and_then(|tree_oid| load_base_tree_map(view, &tree_oid).ok())
            .unwrap_or_default()
    };
    let diff: VfsDiffSummary = vfs_diff_summary(&base_map, &overlay);
    SessionDeltaJson {
        session: session_id.to_owned(),
        added: diff.added,
        modified: diff.modified,
        deleted: diff.deleted,
    }
}
