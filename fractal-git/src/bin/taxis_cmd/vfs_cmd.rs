//! Module: taxis_cmd::vfs_cmd — Zero-Disk Ephemeral Overlay VFS Dispatcher
//! File Path: src/bin/taxis_cmd/vfs_cmd.rs
//! Architecture Role: Parses `taxis vfs` subcommands (`read`, `list`, `stat`, `grep`, `write`,
//!   `edit`, `rm`, `diff`, `flush`, `clear`, `sessions`), resolves immutable commit base trees
//!   plus active worktree scope boundaries, and dispatches to `vfs_ops`.

use std::collections::BTreeMap;

use fg_core::models::Oid;
use fg_storage::BaseTreeEntry;
use fg_topology::ScopeProjection;

use super::common::{fail_io, fail_usage, CliContext};
use super::repo_view::RepoView;
use super::vfs_ops::{
    run_vfs_clear, run_vfs_diff, run_vfs_grep, run_vfs_list, run_vfs_read, run_vfs_sessions,
    run_vfs_stat, VfsContext,
};
use super::vfs_write::{run_vfs_edit, run_vfs_flush, run_vfs_remove, run_vfs_write};

const VFS_USAGE: &str = "Usage: taxis vfs <read|list|stat|grep|write|edit|rm|diff|flush|clear|sessions> [args...] [--session <id>] [--scope <prefix>...] [--commit <rev>]";

pub(super) struct VfsOptions {
    pub(super) subcmd: String,
    pub(super) session_id: String,
    pub(super) commit_rev: Option<String>,
    pub(super) scopes: Vec<String>,
    pub(super) positionals: Vec<String>,
    pub(super) content: Option<String>,
    pub(super) file_src: Option<String>,
    pub(super) find: Option<String>,
    pub(super) replace: Option<String>,
    pub(super) offset: Option<usize>,
    pub(super) delete_len: Option<usize>,
    pub(super) insert: Option<String>,
    pub(super) worktree: Option<String>,
    pub(super) clear_after_flush: bool,
    pub(super) executable: bool,
}

fn parse_vfs_options(args: &[String]) -> VfsOptions {
    let Some(first) = args.first() else {
        fail_usage(VFS_USAGE);
    };
    let mut opts = VfsOptions {
        subcmd: first.clone(),
        session_id: "default".to_owned(),
        commit_rev: None,
        scopes: Vec::new(),
        positionals: Vec::new(),
        content: None,
        file_src: None,
        find: None,
        replace: None,
        offset: None,
        delete_len: None,
        insert: None,
        worktree: None,
        clear_after_flush: false,
        executable: false,
    };
    let mut cursor = 1usize;
    while cursor < args.len() {
        match args[cursor].as_str() {
            "--session" if cursor + 1 < args.len() => {
                opts.session_id = args[cursor + 1].clone();
                cursor += 2;
            }
            "--commit" | "-c" | "--ref" if cursor + 1 < args.len() => {
                opts.commit_rev = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--scope" if cursor + 1 < args.len() => {
                opts.scopes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--content" if cursor + 1 < args.len() => {
                opts.content = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--file" if cursor + 1 < args.len() => {
                opts.file_src = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--find" if cursor + 1 < args.len() => {
                opts.find = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--replace" if cursor + 1 < args.len() => {
                opts.replace = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--offset" if cursor + 1 < args.len() => {
                opts.offset = Some(
                    args[cursor + 1]
                        .parse::<usize>()
                        .unwrap_or_else(|_| fail_usage("vfs: invalid --offset integer")),
                );
                cursor += 2;
            }
            "--delete" if cursor + 1 < args.len() => {
                opts.delete_len = Some(
                    args[cursor + 1]
                        .parse::<usize>()
                        .unwrap_or_else(|_| fail_usage("vfs: invalid --delete integer")),
                );
                cursor += 2;
            }
            "--insert" if cursor + 1 < args.len() => {
                opts.insert = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--worktree" if cursor + 1 < args.len() => {
                opts.worktree = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--clear" => {
                opts.clear_after_flush = true;
                cursor += 1;
            }
            "--executable" | "-x" => {
                opts.executable = true;
                cursor += 1;
            }
            other if other.starts_with('-') => {
                fail_usage(format!("vfs: unknown flag '{other}'"));
            }
            positional => {
                opts.positionals.push(positional.to_owned());
                cursor += 1;
            }
        }
    }
    opts
}

/// Dispatches `taxis vfs` across overlay read, mutate, diff, flush, and session commands.
pub fn handle_vfs(ctx: &CliContext) {
    let opts = parse_vfs_options(&ctx.args);
    let view = RepoView::open_or_exit(ctx);
    let common_dir = super::repo_view_locate::resolve_common_dir(view.git_dir());
    let store = fg_storage::OverlayStore::open_default(&common_dir);

    if opts.subcmd == "sessions" {
        run_vfs_sessions(ctx, &store);
        return;
    }
    if opts.subcmd == "clear" {
        run_vfs_clear(ctx, &store, &opts.session_id);
        return;
    }

    let base_commit = resolve_vfs_base_commit(&view, opts.commit_rev.as_deref());
    let base_tree = if base_commit == Oid::ZERO {
        BTreeMap::new()
    } else {
        super::tree_view::flatten_commit_tree(&view, &base_commit)
            .unwrap_or_else(|err| fail_io("flatten VFS base commit tree", err))
            .into_iter()
            .map(|(rel_path, tree_entry)| {
                (
                    rel_path,
                    BaseTreeEntry {
                        oid: tree_entry.oid,
                        mode: tree_entry.mode,
                    },
                )
            })
            .collect()
    };
    let scope = resolve_vfs_scope(view.git_dir(), view.work_root(), &opts.scopes);
    let scope_hash = super::worktree_projection::compute_scope_hash(&scope);
    let overlay = store
        .load_or_init(&opts.session_id, base_commit, scope_hash)
        .unwrap_or_else(|err| fail_io("load ephemeral overlay", err));

    let mut vfs_ctx = VfsContext {
        cli: ctx,
        view: &view,
        store: &store,
        opts: &opts,
        base: &base_tree,
        scope: &scope,
        overlay,
    };
    match opts.subcmd.as_str() {
        "read" => run_vfs_read(&vfs_ctx),
        "list" | "ls" => run_vfs_list(&vfs_ctx),
        "stat" => run_vfs_stat(&vfs_ctx),
        "grep" => run_vfs_grep(&vfs_ctx),
        "write" => run_vfs_write(&mut vfs_ctx),
        "edit" => run_vfs_edit(&mut vfs_ctx),
        "rm" | "remove" => run_vfs_remove(&mut vfs_ctx),
        "diff" => run_vfs_diff(&vfs_ctx),
        "flush" => run_vfs_flush(&vfs_ctx),
        other => fail_usage(format!(
            "vfs: unsupported subcommand '{other}'\n{VFS_USAGE}"
        )),
    }
}

fn resolve_vfs_base_commit(view: &RepoView, rev_opt: Option<&str>) -> Oid {
    if let Some(rev) = rev_opt {
        return match view.resolve_commit_and_tree(rev) {
            Ok((Some(commit_oid), _)) => commit_oid,
            Ok((None, _)) => fail_usage(format!("vfs: '{rev}' does not point to a commit")),
            Err(err) => fail_io(format!("resolve VFS commit '{rev}'"), err),
        };
    }
    match view.effective_head_commit() {
        Ok(Some((_, commit_oid))) => commit_oid,
        Ok(None) => Oid::ZERO,
        Err(err) => fail_io("resolve effective HEAD for VFS", err),
    }
}

fn resolve_vfs_scope(
    git_dir: &std::path::Path,
    work_root: &std::path::Path,
    explicit_scopes: &[String],
) -> ScopeProjection {
    if !explicit_scopes.is_empty() {
        return ScopeProjection::scoped(explicit_scopes.to_vec());
    }
    if let Some(record) =
        super::worktree_projection::resolve_active_worktree_record(git_dir, work_root)
    {
        let proj = if record.is_full {
            ScopeProjection::full()
        } else {
            ScopeProjection::scoped(record.scopes)
        };
        return proj.with_excludes(record.exclude_patterns);
    }
    ScopeProjection::full()
}
