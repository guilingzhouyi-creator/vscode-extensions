//! Module: taxis_cmd::vfs_ops — Handlers for `taxis vfs` Read/Write/Flush Operations
//! File Path: src/bin/taxis_cmd/vfs_ops.rs
//! Architecture Role: Executes overlay queries, buffered writes/edits with scope jail guards,
//!   and incremental Detach-on-Write flushes to physical worktrees.

use std::collections::BTreeMap;

use fg_storage::{
    vfs_diff_summary, vfs_grep, vfs_list, vfs_read, vfs_stat, BaseTreeEntry, EphemeralOverlay,
    OverlaySource, OverlayStore,
};
use fg_topology::ScopeProjection;
use fractal_git::constants::cli::CliTag;

use super::common::{fail_io, fail_usage, print_json, CliContext};
use super::repo_view::RepoView;
use super::vfs_cmd::VfsOptions;

pub(super) struct VfsContext<'a> {
    pub(super) cli: &'a CliContext,
    pub(super) view: &'a RepoView,
    pub(super) store: &'a OverlayStore,
    pub(super) opts: &'a VfsOptions,
    pub(super) base: &'a BTreeMap<String, BaseTreeEntry>,
    pub(super) scope: &'a ScopeProjection,
    pub(super) overlay: EphemeralOverlay,
}

pub(super) fn run_vfs_sessions(ctx: &CliContext, store: &OverlayStore) {
    let sessions = store
        .list_sessions()
        .unwrap_or_else(|err| fail_io("list VFS overlay sessions", err));
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_sessions",
            "sessions": sessions,
        }));
    } else if sessions.is_empty() {
        println!("(no active ephemeral overlay sessions)");
    } else {
        for session_id in &sessions {
            println!("{session_id}");
        }
    }
}

pub(super) fn run_vfs_clear(ctx: &CliContext, store: &OverlayStore, session_id: &str) {
    let cleared = store
        .clear(session_id)
        .unwrap_or_else(|err| fail_io("clear VFS overlay session", err));
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_clear",
            "session": session_id,
            "cleared": cleared,
        }));
    } else {
        println!(
            "{} Overlay session '{}' cleared={cleared}",
            CliTag::INFO,
            session_id
        );
    }
}

pub(super) fn run_vfs_read(vctx: &VfsContext<'_>) {
    let rel_path = require_pos(vctx.opts, 0, "vfs read <path>");
    let bytes = vfs_read(vctx.base, &vctx.overlay, vctx.view.odb_router(), rel_path)
        .unwrap_or_else(|err| fail_io("read VFS path", err))
        .unwrap_or_else(|| fail_io("read VFS path", "file does not exist in effective tree"));
    if vctx.cli.json_mode {
        let text = String::from_utf8_lossy(&bytes);
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_read",
            "session": vctx.opts.session_id,
            "path": rel_path,
            "bytes": bytes.len(),
            "content": text,
        }));
    } else {
        print!("{}", String::from_utf8_lossy(&bytes));
    }
}

pub(super) fn run_vfs_list(vctx: &VfsContext<'_>) {
    let prefix = vctx.opts.positionals.first().map_or("", String::as_str);
    let paths = vfs_list(vctx.base, &vctx.overlay, prefix);
    if vctx.cli.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_list",
            "session": vctx.opts.session_id,
            "paths": paths,
        }));
    } else {
        for rel_path in &paths {
            println!("{rel_path}");
        }
    }
}

pub(super) fn run_vfs_stat(vctx: &VfsContext<'_>) {
    let rel_path = require_pos(vctx.opts, 0, "vfs stat <path>");
    let st = vfs_stat(vctx.base, &vctx.overlay, vctx.view.odb_router(), rel_path)
        .unwrap_or_else(|err| fail_io("stat VFS path", err))
        .unwrap_or_else(|| fail_io("stat VFS path", "file does not exist in effective tree"));
    let src_label = match st.source {
        OverlaySource::Base => "base",
        OverlaySource::Overlay => "overlay",
    };
    if vctx.cli.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_stat",
            "path": rel_path,
            "oid": st.oid.to_hex(),
            "size": st.size,
            "mode": format!("{:?}", st.mode),
            "source": src_label,
        }));
    } else {
        println!(
            "{} {} bytes={} source={}",
            st.oid.to_hex(),
            rel_path,
            st.size,
            src_label
        );
    }
}

pub(super) fn run_vfs_grep(vctx: &VfsContext<'_>) {
    let pattern = require_pos(vctx.opts, 0, "vfs grep <pattern> [prefix]");
    let prefix = vctx.opts.positionals.get(1).map_or("", String::as_str);
    let hits = vfs_grep(
        vctx.base,
        &vctx.overlay,
        vctx.view.odb_router(),
        pattern,
        prefix,
    )
    .unwrap_or_else(|err| fail_io("grep VFS tree", err));
    if vctx.cli.json_mode {
        let json_hits: Vec<serde_json::Value> = hits
            .iter()
            .map(|hit| {
                serde_json::json!({
                    "path": hit.rel_path,
                    "line_number": hit.line_number,
                    "line": hit.line,
                })
            })
            .collect();
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_grep",
            "hits": json_hits,
        }));
    } else {
        for hit in &hits {
            println!("{}:{}:{}", hit.rel_path, hit.line_number, hit.line);
        }
    }
}

pub(super) fn run_vfs_diff(vctx: &VfsContext<'_>) {
    let summary = vfs_diff_summary(vctx.base, &vctx.overlay);
    if vctx.cli.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_diff",
            "session": vctx.opts.session_id,
            "added": summary.added,
            "modified": summary.modified,
            "deleted": summary.deleted,
        }));
    } else {
        for rel_path in &summary.added {
            println!("A\t{rel_path}");
        }
        for rel_path in &summary.modified {
            println!("M\t{rel_path}");
        }
        for rel_path in &summary.deleted {
            println!("D\t{rel_path}");
        }
    }
}

pub(super) fn require_pos<'a>(opts: &'a VfsOptions, idx: usize, usage: &str) -> &'a str {
    opts.positionals
        .get(idx)
        .map(String::as_str)
        .unwrap_or_else(|| fail_usage(format!("Usage: taxis {usage}")))
}
