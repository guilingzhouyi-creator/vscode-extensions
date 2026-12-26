//! Module: taxis_cmd::vfs_write — Mutating & Flush Handlers for `taxis vfs`
//! File Path: src/bin/taxis_cmd/vfs_write.rs
//! Architecture Role: Executes buffered VFS mutations (`write`, `edit`, `rm`), fail-closed
//!   projection scope confinement checks, and incremental Detach-on-Write worktree flushes.

use std::fs;
use std::path::PathBuf;

use fg_core::models::FileMode;
use fg_storage::ephemeral_overlay::normalize_overlay_rel_path;
use fg_storage::{
    flush_overlay_to_worktree, vfs_edit_replace, vfs_edit_splice, vfs_remove, vfs_write,
};
use fg_topology::ScopeProjection;
use fractal_git::constants::cli::CliTag;

use super::common::{fail_io, fail_usage, print_json, reject, CliContext};
use super::vfs_ops::{require_pos, VfsContext};

pub(super) fn run_vfs_write(vctx: &mut VfsContext<'_>) {
    let rel_path = require_pos(
        vctx.opts,
        0,
        "vfs write <path> --content <text>|--file <src>",
    );
    let norm = check_writable_scope(vctx.scope, rel_path);
    let bytes = match (&vctx.opts.content, &vctx.opts.file_src) {
        (Some(text), _) => text.as_bytes().to_vec(),
        (None, Some(src)) => fs::read(src).unwrap_or_else(|err| fail_io("read --file input", err)),
        (None, None) => fail_usage("vfs write requires --content <text> or --file <src>"),
    };
    let mode = if vctx.opts.executable {
        FileMode::ExecutableFile
    } else {
        FileMode::RegularFile
    };
    vfs_write(&mut vctx.overlay, &norm, bytes.clone(), mode)
        .unwrap_or_else(|err| fail_io("write VFS overlay", err));
    vctx.store
        .save(&vctx.opts.session_id, &vctx.overlay)
        .unwrap_or_else(|err| fail_io("persist VFS overlay", err));
    emit_mutation_json(
        vctx.cli,
        "vfs_write",
        &vctx.opts.session_id,
        &norm,
        bytes.len(),
    );
}

pub(super) fn run_vfs_edit(vctx: &mut VfsContext<'_>) {
    let rel_path = require_pos(
        vctx.opts,
        0,
        "vfs edit <path> (--find <old> --replace <new> | --offset <n> --delete <n> --insert <text>)",
    );
    let norm = check_writable_scope(vctx.scope, rel_path);
    let new_len = if let (Some(find), Some(replace)) = (&vctx.opts.find, &vctx.opts.replace) {
        vfs_edit_replace(
            vctx.base,
            &mut vctx.overlay,
            vctx.view.odb_router(),
            (&norm, find, replace),
        )
        .unwrap_or_else(|err| fail_io("edit VFS file", err))
        .new_bytes
    } else if let Some(offset) = vctx.opts.offset {
        let delete_len = vctx.opts.delete_len.unwrap_or(0);
        let insert = vctx.opts.insert.as_deref().unwrap_or("");
        vfs_edit_splice(
            vctx.base,
            &mut vctx.overlay,
            vctx.view.odb_router(),
            &norm,
            (offset, delete_len, insert.as_bytes()),
        )
        .unwrap_or_else(|err| fail_io("splice VFS file", err))
    } else {
        fail_usage("vfs edit requires --find/--replace or --offset/--delete/--insert");
    };
    vctx.store
        .save(&vctx.opts.session_id, &vctx.overlay)
        .unwrap_or_else(|err| fail_io("persist VFS overlay after edit", err));
    emit_mutation_json(vctx.cli, "vfs_edit", &vctx.opts.session_id, &norm, new_len);
}

pub(super) fn run_vfs_remove(vctx: &mut VfsContext<'_>) {
    let rel_path = require_pos(vctx.opts, 0, "vfs rm <path>");
    let norm = check_writable_scope(vctx.scope, rel_path);
    vfs_remove(&mut vctx.overlay, &norm).unwrap_or_else(|err| fail_io("remove VFS path", err));
    vctx.store
        .save(&vctx.opts.session_id, &vctx.overlay)
        .unwrap_or_else(|err| fail_io("persist VFS removal", err));
    emit_mutation_json(vctx.cli, "vfs_rm", &vctx.opts.session_id, &norm, 0);
}

pub(super) fn run_vfs_flush(vctx: &VfsContext<'_>) {
    let target_root = match &vctx.opts.worktree {
        Some(raw) => {
            let candidate = PathBuf::from(raw);
            if candidate.is_absolute() {
                candidate
            } else {
                vctx.view.work_root().join(candidate)
            }
        }
        None => vctx.view.work_root().to_path_buf(),
    };
    let stats = flush_overlay_to_worktree(&target_root, &vctx.overlay)
        .unwrap_or_else(|err| fail_io("flush VFS overlay to worktree", err));
    if vctx.opts.clear_after_flush {
        let _ = vctx.store.clear(&vctx.opts.session_id);
    }
    if vctx.cli.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "vfs_flush",
            "session": vctx.opts.session_id,
            "worktree": target_root.display().to_string(),
            "written": stats.written,
            "detached": stats.detached,
            "deleted": stats.deleted,
            "cleared": vctx.opts.clear_after_flush,
        }));
    } else {
        println!(
            "{} Flushed overlay '{}' (written={}, detached={}, deleted={})",
            CliTag::WORKTREE_OK,
            vctx.opts.session_id,
            stats.written,
            stats.detached,
            stats.deleted
        );
    }
}

pub(super) fn check_writable_scope(scope: &ScopeProjection, raw_path: &str) -> String {
    let norm = normalize_overlay_rel_path(raw_path).unwrap_or_else(|err| {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("unsafe VFS path '{raw_path}': {err}"),
        )
    });
    if !scope.is_full && !scope.contains_path(&norm) {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("FGT-TOP-001: VFS mutation '{norm}' falls outside active projection scope"),
        );
    }
    norm
}

pub(super) fn emit_mutation_json(
    cli: &CliContext,
    operation: &str,
    session_id: &str,
    rel_path: &str,
    bytes: usize,
) {
    if cli.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": operation,
            "session": session_id,
            "path": rel_path,
            "bytes": bytes,
        }));
    } else {
        println!("{} {} {} ({} B)", CliTag::INFO, operation, rel_path, bytes);
    }
}
