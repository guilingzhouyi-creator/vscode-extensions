//! Module: taxis_cmd::checkpoint_ops — Fork, Rewind & Diff Handlers for Checkpoints
//! File Path: src/bin/taxis_cmd/checkpoint_ops.rs
//! Architecture Role: Implements O(1) ref forking, worktree/VFS incremental rewind, and
//!   tree diffs for `taxis checkpoint`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use fg_core::models::Oid;
use fg_core::traits::RefStore;
use fg_storage::{vfs_remove, vfs_write, EphemeralOverlay, OverlayStore};
use fg_topology::DiskRefStore;
use fractal_git::constants::cli::CliTag;

use super::checkpoint_rewind::apply_tree_to_worktree;
use super::checkpoint_tree::{build_checkpoint_ref, resolve_coords, resolve_head_oid_and_tree};
use super::common::{fail_io, fail_usage, find_arg_value, print_json, CliContext};
use super::repo_view::RepoView;
use super::repo_view_locate::resolve_common_dir;
use super::tree_view::flatten_commit_tree;

pub(super) fn run_fork(ctx: &CliContext, view: &RepoView, args: &[String]) {
    let coords = resolve_coords(view, args);
    let src_id = positional(args, 0, "checkpoint fork <src-id> --to <new-id>");
    let dst_id = find_arg_value(args, &["--to"])
        .unwrap_or_else(|| fail_usage("checkpoint fork requires '--to <new-id>'"));
    let src_ref = build_checkpoint_ref(&coords, src_id);
    let dst_ref = build_checkpoint_ref(&coords, dst_id);
    let src_oid = resolve_ckpt_oid(view, &src_ref, src_id);
    DiskRefStore::new(view.git_dir())
        .update_ref(&dst_ref, &src_oid, Some(&Oid::ZERO))
        .unwrap_or_else(|err| fail_io("fork ephemeral checkpoint ref", err));
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis", "operation": "checkpoint_fork",
            "source_ref": src_ref, "target_ref": dst_ref, "commit_oid": src_oid.to_hex(),
        }));
    } else {
        println!(
            "{} Forked '{src_id}' -> '{dst_id}' ({})",
            CliTag::INFO,
            src_oid.to_hex()
        );
    }
}

pub(super) fn run_rewind(ctx: &CliContext, view: &RepoView, args: &[String]) {
    let coords = resolve_coords(view, args);
    let ckpt_id = positional(
        args,
        0,
        "checkpoint rewind <id> [--worktree <path>] [--to-vfs <session>]",
    );
    let full_ref = build_checkpoint_ref(&coords, ckpt_id);
    let ckpt_oid = resolve_ckpt_oid(view, &full_ref, ckpt_id);
    if let Some(session_id) = find_arg_value(args, &["--to-vfs"]) {
        let (head_oid_opt, head_tree) = resolve_head_oid_and_tree(view);
        let ckpt_tree = flatten_commit_tree(view, &ckpt_oid)
            .unwrap_or_else(|err| fail_io("flatten checkpoint tree for VFS rewind", err));
        let mut overlay = EphemeralOverlay::empty(head_oid_opt.unwrap_or(Oid::ZERO), 0);
        for (rel_path, entry) in &ckpt_tree {
            if head_tree.get(rel_path).map(|h| (h.oid, h.mode)) != Some((entry.oid, entry.mode)) {
                let bytes = view
                    .blob_payload(&entry.oid)
                    .unwrap_or_else(|err| fail_io("read checkpoint blob for VFS rewind", err));
                vfs_write(&mut overlay, rel_path, bytes, entry.mode)
                    .unwrap_or_else(|err| fail_io("write rewound VFS entry", err));
            }
        }
        for rel_path in head_tree.keys() {
            if !ckpt_tree.contains_key(rel_path) {
                let _ = vfs_remove(&mut overlay, rel_path);
            }
        }
        OverlayStore::open_default(&resolve_common_dir(view.git_dir()))
            .save(session_id, &overlay)
            .unwrap_or_else(|err| fail_io("save rewound VFS overlay", err));
        if ctx.json_mode {
            print_json(&serde_json::json!({
                "engine": "taxis", "operation": "checkpoint_rewind",
                "checkpoint_ref": full_ref, "vfs_session": session_id, "entries": overlay.entries.len(),
            }));
        }
        return;
    }
    let wt_root = find_arg_value(args, &["--worktree"])
        .map(PathBuf::from)
        .unwrap_or_else(|| view.work_root().to_path_buf());
    let (diff_written, removed, noop_files) = apply_tree_to_worktree(ctx, view, &wt_root, ckpt_oid);
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis", "operation": "checkpoint_rewind",
            "checkpoint_ref": full_ref, "worktree": wt_root.display().to_string(),
            "diff_written": diff_written, "removed": removed, "noop_files": noop_files,
        }));
    } else {
        println!(
            "{} Rewound '{}' (written={diff_written}, removed={removed})",
            CliTag::WORKTREE_OK,
            ckpt_id
        );
    }
}

pub(super) fn run_diff(ctx: &CliContext, view: &RepoView, args: &[String]) {
    let coords = resolve_coords(view, args);
    let id_a = positional(args, 0, "checkpoint diff <id-a> <id-b>");
    let id_b = positional(args, 1, "checkpoint diff <id-a> <id-b>");
    let oid_a = resolve_ckpt_oid(view, &build_checkpoint_ref(&coords, id_a), id_a);
    let oid_b = resolve_ckpt_oid(view, &build_checkpoint_ref(&coords, id_b), id_b);
    let tree_a =
        flatten_commit_tree(view, &oid_a).unwrap_or_else(|err| fail_io("flatten tree A", err));
    let tree_b =
        flatten_commit_tree(view, &oid_b).unwrap_or_else(|err| fail_io("flatten tree B", err));
    let mut keys = BTreeSet::new();
    keys.extend(tree_a.keys().cloned());
    keys.extend(tree_b.keys().cloned());
    let (mut added, mut modified, mut deleted) = (Vec::new(), Vec::new(), Vec::new());
    for rel_path in keys {
        match (tree_a.get(&rel_path), tree_b.get(&rel_path)) {
            (None, Some(_)) => added.push(rel_path),
            (Some(_), None) => deleted.push(rel_path),
            (Some(ea), Some(eb)) if ea.oid != eb.oid || ea.mode != eb.mode => {
                modified.push(rel_path)
            }
            _ => {}
        }
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis", "operation": "checkpoint_diff",
            "added": added, "modified": modified, "deleted": deleted,
        }));
    } else {
        println!("A={added:?} M={modified:?} D={deleted:?}");
    }
}

pub(super) fn resolve_ckpt_oid(view: &RepoView, full_ref: &str, ckpt_id: &str) -> Oid {
    DiskRefStore::new(view.git_dir())
        .get_ref(full_ref)
        .unwrap_or_else(|err| fail_io("read checkpoint ref", err))
        .unwrap_or_else(|| fail_usage(format!("checkpoint '{ckpt_id}' not found at '{full_ref}'")))
}

pub(super) fn positional<'a>(args: &'a [String], nth: usize, usage: &str) -> &'a str {
    let mut cursor = 0usize;
    let mut seen = 0usize;
    while cursor < args.len() {
        let token = &args[cursor];
        if matches!(
            token.as_str(),
            "--id"
                | "--to"
                | "--cell"
                | "--card"
                | "--agent"
                | "--from-vfs"
                | "--to-vfs"
                | "--worktree"
                | "-m"
                | "--message"
                | "--target-ref"
                | "--target"
                | "--policy"
                | "--token"
        ) {
            cursor += 2;
            continue;
        }
        if token.starts_with('-') {
            cursor += 1;
            continue;
        }
        if seen == nth {
            return token.as_str();
        }
        seen += 1;
        cursor += 1;
    }
    fail_usage(usage)
}
