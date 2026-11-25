//! Module: taxis_cmd::checkpoint_cmd — MCTS Ephemeral Checkpoint CLI Dispatcher
//! File Path: src/bin/taxis_cmd/checkpoint_cmd.rs
//! Architecture Role: Routes `taxis checkpoint <save|list|fork|rewind|diff|promote>`, allowing
//!   unrestricted trial-and-error branching under `refs/fractal/ephemeral/...` while funneling
//!   every promotion onto governed branches through Ring 0 quality gates.

use fg_core::constants::refs::REF_EPHEMERAL_PREFIX;
use fg_core::models::{current_unix_seconds, Oid};
use fg_core::traits::RefStore;
use fg_topology::DiskRefStore;
use fractal_git::constants::cli::CliTag;

use super::checkpoint_ops::{positional, resolve_ckpt_oid, run_diff, run_fork, run_rewind};
use super::checkpoint_promote::{run_promote, PromoteRequest};
use super::checkpoint_tree::{
    build_checkpoint_ref, collect_snapshot_entries, persist_raw_tree_and_commit, resolve_coords,
    resolve_head_oid_and_tree,
};
use super::common::{fail_io, fail_usage, find_arg_value, print_json, CliContext};
use super::repo_view::RepoView;

const CHECKPOINT_USAGE: &str =
    "Usage: taxis checkpoint <save|list|fork|rewind|diff|promote> [args...]";

/// Dispatches `taxis checkpoint`.
pub fn handle_checkpoint(ctx: &CliContext) {
    let Some(subcmd) = ctx.args.first().map(String::as_str) else {
        fail_usage(CHECKPOINT_USAGE);
    };
    let rest = &ctx.args[1..];
    let view = RepoView::open_or_exit(ctx);

    match subcmd {
        "save" => run_save(ctx, &view, rest),
        "list" | "ls" => run_list(ctx, &view, rest),
        "fork" => run_fork(ctx, &view, rest),
        "rewind" => run_rewind(ctx, &view, rest),
        "diff" => run_diff(ctx, &view, rest),
        "promote" => {
            let coords = resolve_coords(&view, rest);
            let ckpt_id = positional(rest, 0, "checkpoint promote <id> -m <msg>");
            let msg = find_arg_value(rest, &["-m", "--message"])
                .unwrap_or_else(|| fail_usage("checkpoint promote requires -m <message>"));
            let ckpt_ref = build_checkpoint_ref(&coords, ckpt_id);
            let ckpt_oid = resolve_ckpt_oid(&view, &ckpt_ref, ckpt_id);
            run_promote(&PromoteRequest {
                ctx,
                view: &view,
                ckpt_ref_name: &ckpt_ref,
                ckpt_commit_oid: ckpt_oid,
                message: msg,
                target_ref_override: find_arg_value(rest, &["--target-ref", "--target"]),
                policy_override: find_arg_value(rest, &["--policy"]),
                token_arg: find_arg_value(rest, &["--token"]),
            });
        }
        other => fail_usage(format!(
            "checkpoint: unknown subcommand '{other}'\n{CHECKPOINT_USAGE}"
        )),
    }
}

fn run_save(ctx: &CliContext, view: &RepoView, args: &[String]) {
    let coords = resolve_coords(view, args);
    let ckpt_id = find_arg_value(args, &["--id"])
        .map(str::to_owned)
        .unwrap_or_else(|| format!("ckpt-{}", current_unix_seconds()));
    let full_ref = build_checkpoint_ref(&coords, &ckpt_id);
    let note = find_arg_value(args, &["-m", "--message"])
        .unwrap_or("ephemeral MCTS checkpoint")
        .to_owned();
    let (head_oid_opt, head_tree) = resolve_head_oid_and_tree(view);
    let entries = collect_snapshot_entries(
        view,
        head_oid_opt,
        &head_tree,
        find_arg_value(args, &["--from-vfs"]),
    );
    let parents: Vec<Oid> = head_oid_opt.into_iter().collect();
    let (commit_oid, tree_oid) =
        persist_raw_tree_and_commit(view.git_dir(), &entries, parents, note, None);

    let ref_store = DiskRefStore::new(view.git_dir());
    if let Err(err) = ref_store.update_ref(&full_ref, &commit_oid, None) {
        fail_io("write ephemeral checkpoint ref", err);
    }

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis", "operation": "checkpoint_save", "id": ckpt_id,
            "ref_name": full_ref, "commit_oid": commit_oid.to_hex(), "tree_oid": tree_oid.to_hex(),
        }));
    } else {
        println!(
            "{} Saved ephemeral checkpoint '{ckpt_id}' -> {full_ref} ({})",
            CliTag::INFO,
            commit_oid.to_hex()
        );
    }
}

fn run_list(ctx: &CliContext, view: &RepoView, args: &[String]) {
    let coords = resolve_coords(view, args);
    let all_refs = DiskRefStore::new(view.git_dir())
        .list_all()
        .unwrap_or_else(|err| fail_io("list repository refs for checkpoints", err));
    let filter_prefix = format!(
        "{REF_EPHEMERAL_PREFIX}{}/{}/{}/",
        coords.cell, coords.card, coords.agent
    );
    let explicit_filter = ctx
        .args
        .iter()
        .any(|a| matches!(a.as_str(), "--cell" | "--card" | "--agent"));
    let prefix = if explicit_filter {
        &filter_prefix
    } else {
        REF_EPHEMERAL_PREFIX
    };
    let rows: Vec<serde_json::Value> = all_refs
        .into_iter()
        .filter(|(name, _)| name.starts_with(prefix))
        .map(|(ref_name, oid)| {
            let id = ref_name.rsplit('/').next().unwrap_or(&ref_name).to_owned();
            serde_json::json!({ "id": id, "ref_name": ref_name, "commit_oid": oid.to_hex() })
        })
        .collect();
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis", "operation": "checkpoint_list", "checkpoints": rows,
        }));
    } else {
        for row in &rows {
            println!("{} {} {}", row["id"], row["commit_oid"], row["ref_name"]);
        }
    }
}
