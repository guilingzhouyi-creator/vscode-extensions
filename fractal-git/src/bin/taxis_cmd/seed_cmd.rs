//! Module: taxis_cmd::seed_cmd — Orthogonal Dependency Seed CLI Dispatcher
//! File Path: src/bin/taxis_cmd/seed_cmd.rs
//! Architecture Role: Routes `taxis seed <create|list|mount|prune>` to manage lockfile-hashed
//!   dependency trees outside Git history and mount them safely into worktrees.

use std::fs;
use std::path::{Path, PathBuf};

use fg_storage::EnvSeedStore;
use fractal_git::constants::cli::CliTag;

use super::common::{fail_io, fail_usage, find_arg_value, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::repo_view_locate::resolve_common_dir;
use super::tree_view::flatten_commit_tree;

const SEED_USAGE: &str = "Usage: taxis seed <create|list|mount|prune> [args...]";

/// Dispatches `taxis seed`.
pub fn handle_seed(ctx: &CliContext) {
    let Some(subcmd) = ctx.args.first().map(String::as_str) else {
        fail_usage(SEED_USAGE);
    };
    let rest = &ctx.args[1..];
    let common_dir = resolve_common_dir(&ctx.git_dir);
    let store = EnvSeedStore::open_for_repo(&common_dir);

    match subcmd {
        "create" => run_seed_create(ctx, &store, rest),
        "list" | "ls" => run_seed_list(ctx, &store),
        "mount" => run_seed_mount(ctx, &store, rest),
        "prune" => run_seed_prune(ctx, &store, rest),
        other => fail_usage(format!("seed: unknown subcommand '{other}'\n{SEED_USAGE}")),
    }
}

fn run_seed_create(ctx: &CliContext, store: &EnvSeedStore, args: &[String]) {
    let kind = find_arg_value(args, &["--kind"])
        .unwrap_or_else(|| fail_usage("seed create requires '--kind <node|cargo|python|...>'"));
    let lockfile_path = find_arg_value(args, &["--lockfile"])
        .unwrap_or_else(|| fail_usage("seed create requires '--lockfile <path>'"));
    let source_dir = find_arg_value(args, &["--from"])
        .unwrap_or_else(|| fail_usage("seed create requires '--from <dir>'"));
    let mount_rel =
        find_arg_value(args, &["--mount-path"]).unwrap_or_else(|| default_mount_for_kind(kind));

    let lock_bytes =
        fs::read(lockfile_path).unwrap_or_else(|err| fail_io("read seed lockfile", err));
    let record = store
        .create_seed(kind, &lock_bytes, Path::new(source_dir), mount_rel)
        .unwrap_or_else(|err| fail_io("create env seed", err));

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "seed_create",
            "seed_id": record.seed_id,
            "kind": record.kind,
            "lockfile_hash": record.lockfile_hash,
            "default_mount_path": record.default_mount_path,
            "total_bytes": record.total_bytes,
        }));
    } else {
        println!(
            "{} Created env seed '{}' -> mount '{}' ({} B)",
            CliTag::INFO,
            record.seed_id,
            record.default_mount_path,
            record.total_bytes
        );
    }
}

fn run_seed_list(ctx: &CliContext, store: &EnvSeedStore) {
    let records = store
        .list_seeds()
        .unwrap_or_else(|err| fail_io("list env seeds", err));
    if ctx.json_mode {
        let rows: Vec<serde_json::Value> = records
            .iter()
            .map(|rec| {
                serde_json::json!({
                    "seed_id": rec.seed_id,
                    "kind": rec.kind,
                    "lockfile_hash": rec.lockfile_hash,
                    "default_mount_path": rec.default_mount_path,
                    "total_bytes": rec.total_bytes,
                })
            })
            .collect();
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "seed_list",
            "seeds": rows,
        }));
    } else if records.is_empty() {
        println!("(no environment seeds stored)");
    } else {
        for rec in &records {
            println!(
                "{} [{}] -> {} ({} B)",
                rec.seed_id, rec.kind, rec.default_mount_path, rec.total_bytes
            );
        }
    }
}

fn run_seed_mount(ctx: &CliContext, store: &EnvSeedStore, args: &[String]) {
    let seed_id = args
        .iter()
        .find(|token| !token.starts_with('-'))
        .map(String::as_str)
        .unwrap_or_else(|| fail_usage("seed mount requires <seed-id> --worktree <path>"));
    let wt_raw = find_arg_value(args, &["--worktree"])
        .unwrap_or_else(|| fail_usage("seed mount requires '--worktree <path>'"));
    let mount_override = find_arg_value(args, &["--mount-path"]);
    let writable_copy = args.iter().any(|arg| arg == "--writable");
    let wt_path = PathBuf::from(wt_raw);
    let tracked = collect_tracked_paths(ctx, &wt_path);

    let outcome = store
        .mount_seed(seed_id, &wt_path, mount_override, writable_copy, &tracked)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err));

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "seed_mount",
            "seed_id": outcome.seed_id,
            "mount_rel_path": outcome.mount_rel_path,
            "method": outcome.method,
            "payload_bytes": outcome.payload_bytes,
        }));
    } else {
        println!(
            "{} Mounted '{}' at '{}' via {} ({} B)",
            CliTag::WORKTREE_OK,
            outcome.seed_id,
            outcome.mount_rel_path,
            outcome.method,
            outcome.payload_bytes
        );
    }
}

fn run_seed_prune(ctx: &CliContext, store: &EnvSeedStore, args: &[String]) {
    let report = if let Some(seed_id) = find_arg_value(args, &["--id"]) {
        store.prune_seed(seed_id)
    } else {
        store.prune_all()
    }
    .unwrap_or_else(|err| fail_io("prune env seeds", err));

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "seed_prune",
            "removed_seeds": report.removed_seeds,
            "freed_bytes": report.freed_bytes,
        }));
    } else {
        println!(
            "{} Pruned {} env seed(s), freed {} B",
            CliTag::INFO,
            report.removed_seeds,
            report.freed_bytes
        );
    }
}

fn default_mount_for_kind(kind: &str) -> &'static str {
    match kind {
        "node" | "npm" | "pnpm" | "yarn" => "node_modules",
        "cargo" | "rust" => "target",
        "python" | "venv" | "uv" => ".venv",
        _ => "vendor",
    }
}

fn collect_tracked_paths(ctx: &CliContext, wt_path: &Path) -> Vec<String> {
    let wt_ctx = CliContext {
        git_dir: wt_path.join(".taxis"),
        json_mode: false,
        args: Vec::new(),
    };
    let opened = RepoView::open(&wt_ctx).or_else(|_| RepoView::open(ctx));
    let Ok(view) = opened else {
        return Vec::new();
    };
    let Ok(Some((_, head_oid))) = view.effective_head_commit() else {
        return Vec::new();
    };
    flatten_commit_tree(&view, &head_oid)
        .map(|tree| tree.into_keys().collect())
        .unwrap_or_default()
}
