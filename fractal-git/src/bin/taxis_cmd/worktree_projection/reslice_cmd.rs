//! Module: taxis_cmd::worktree_projection::reslice_cmd — `taxis worktree reslice` Handler
//! File Path: src/bin/taxis_cmd/worktree_projection/reslice_cmd.rs
//! Architecture Role: Validates quota, blackboard, and cleanliness invariants before updating
//!   an active worktree's scope or target commit in-place via [`reslice_slot_incremental`].

use fg_core::constants::runtime::WORKER_ODB_CACHE_BYTES;
use fg_core::models::Oid;
use fg_native::WorktreeMode;
use fg_storage::{reslice_slot_incremental, OdbRouter};
use fg_topology::ScopeProjection;
use fractal_git::constants::cli::CliTag;
use fractal_git::QuotaGovernor;

use super::super::common::{fail_io, fail_usage, print_json, reject, CliContext};
use super::super::repo_view::RepoView;
use super::super::worktree_lifecycle_target::{assert_worktree_clean, resolve_registered_target};
use super::reslice_state::{
    build_reslice_targets, refresh_linked_metadata_after_reslice, resolve_tier_for_record,
    update_wktr_after_reslice,
};
use super::slot_pool::{build_manifest_from_linked_worktree, build_projection_from_record};
use super::{
    compute_projection_preflight, extract_taxonomy_and_limits, open_materialized_pool_for_repo,
    ProjectionPreflightRequest,
};

const RESLICE_USAGE: &str = "Usage: taxis worktree reslice <worktree> [--scope <prefix>...] [--exclude <pat>...] [--full] [--mode <cow|sparse>] [--commit <rev>] [-f]";

struct ResliceArgs {
    target: String,
    scopes: Vec<String>,
    excludes: Vec<String>,
    is_full: Option<bool>,
    mode: Option<WorktreeMode>,
    commit: Option<String>,
    force: bool,
}

fn parse_reslice_args(args: &[String]) -> ResliceArgs {
    let mut parsed = ResliceArgs {
        target: String::new(),
        scopes: Vec::new(),
        excludes: Vec::new(),
        is_full: None,
        mode: None,
        commit: None,
        force: false,
    };
    let mut cursor = 0usize;
    while cursor < args.len() {
        match args[cursor].as_str() {
            "-f" | "--force" => {
                parsed.force = true;
                cursor += 1;
            }
            "--full" => {
                parsed.is_full = Some(true);
                cursor += 1;
            }
            "--scope" if cursor + 1 < args.len() => {
                parsed.scopes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--exclude" | "-x" if cursor + 1 < args.len() => {
                parsed.excludes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--commit" | "-c" | "--ref" if cursor + 1 < args.len() => {
                parsed.commit = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--mode" if cursor + 1 < args.len() => {
                parsed.mode = match args[cursor + 1].as_str() {
                    "cow" => Some(WorktreeMode::Cow),
                    "sparse" => Some(WorktreeMode::Sparse),
                    "virtual" => Some(WorktreeMode::Virtual),
                    other => fail_usage(format!("worktree reslice: invalid mode '{other}'")),
                };
                cursor += 2;
            }
            other if other.starts_with('-') => {
                fail_usage(format!("worktree reslice: unknown option '{other}'"));
            }
            other if parsed.target.is_empty() => {
                parsed.target = other.to_owned();
                cursor += 1;
            }
            _ => fail_usage(RESLICE_USAGE),
        }
    }
    if parsed.target.is_empty() {
        fail_usage(RESLICE_USAGE);
    }
    parsed
}

/// Dispatches `taxis worktree reslice` to update scopes/target commit incrementally in-place.
pub fn handle_worktree_reslice(ctx: &CliContext) {
    let args = parse_reslice_args(&ctx.args[1..]);
    let resolved = resolve_registered_target(ctx, &args.target);
    if !args.force && resolved.disk_path.exists() {
        assert_worktree_clean(&resolved);
    }

    let next_is_full = args.is_full.unwrap_or(false);
    let mut projection = if next_is_full {
        ScopeProjection::full()
    } else if args.scopes.is_empty() {
        build_projection_from_record(&resolved.record)
    } else {
        ScopeProjection::scoped(args.scopes.clone())
    };
    if !args.excludes.is_empty() {
        projection = projection.with_excludes(args.excludes.clone());
    }
    let next_mode = args.mode.unwrap_or(resolved.record.mode);

    let view = RepoView::open(ctx).ok();
    let work_root = super::super::repo_view::resolve_work_root(&resolved.common_dir);
    let vault_state = fg_topology::PolicyVaultStore::load_state(&resolved.common_dir);
    let (taxonomy, overrides) = extract_taxonomy_and_limits(&vault_state)
        .unwrap_or_else(|err| reject(CliTag::AUTHORITY_BREACH, err));
    let wktr = super::load_common_wktr(&resolved.common_dir);
    let global_quota = overrides.resolve_global_quota();
    let quota = QuotaGovernor::new(
        global_quota.max_concurrent_worktrees as usize,
        global_quota.max_workspace_disk_bytes,
    );
    let tier = resolve_tier_for_record(&resolved.record, &projection);
    let (prev_manifest, cur_base_commit) =
        build_manifest_from_linked_worktree(&resolved.common_dir, &resolved.record);
    let target_rev_owned = args
        .commit
        .clone()
        .or_else(|| (cur_base_commit != Oid::ZERO).then(|| cur_base_commit.to_hex()));

    let scope_refs: Vec<&str> = projection.scopes.iter().map(String::as_str).collect();
    super::super::blackboard::assert_blackboard_scope_permitted(
        &resolved.common_dir,
        if projection.is_full {
            None
        } else {
            Some(&scope_refs)
        },
        None,
        None,
    );

    let preflight = compute_projection_preflight(&ProjectionPreflightRequest {
        common_dir: &resolved.common_dir,
        work_root: &work_root,
        repo_view: view.as_ref(),
        projection: &projection,
        mode: next_mode,
        tier,
        target_commit_or_ref: target_rev_owned.as_deref(),
        from_workspace: false,
        taxonomy: &taxonomy,
        overrides: &overrides,
        wktr: wktr.as_ref(),
        quota: &quota,
    })
    .unwrap_or_else(|err| reject(CliTag::ERROR, err));

    let targets = build_reslice_targets(
        &resolved.common_dir,
        view.as_ref(),
        &preflight.plan,
        &projection,
        preflight.resolved_base_commit,
    );
    let odb_router = view.as_ref().map(RepoView::odb_router);
    let fallback_odb;
    let router = match odb_router {
        Some(shared) => shared,
        None => {
            fallback_odb = OdbRouter::with_cache_budget(
                resolved.common_dir.join("objects"),
                WORKER_ODB_CACHE_BYTES,
            )
            .unwrap_or_else(|err| fail_io("open ODB router for reslice", err));
            &fallback_odb
        }
    };
    let pool = open_materialized_pool_for_repo(&resolved.common_dir);
    let stats =
        reslice_slot_incremental(&resolved.disk_path, &prev_manifest, &targets, router, &pool)
            .unwrap_or_else(|err| fail_io("incremental worktree reslice", err));

    refresh_linked_metadata_after_reslice(
        &resolved.common_dir,
        &resolved.record.path,
        (&resolved.disk_path, &projection, next_mode, &targets),
        preflight.resolved_base_commit,
    );
    update_wktr_after_reslice(
        &resolved.common_dir,
        &resolved.record.path,
        (&projection, next_mode, &preflight),
    );

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "worktree_reslice",
            "path": resolved.record.path,
            "mode": format!("{next_mode:?}"),
            "scopes": projection.scopes,
            "is_full_universe": projection.is_full,
            "reslice_stats": {
                "noop_files": stats.noop_files,
                "scope_flipped_to_writable": stats.scope_flipped_to_writable,
                "scope_flipped_to_readonly": stats.scope_flipped_to_readonly,
                "diff_written": stats.diff_written,
                "removed": stats.removed,
                "cas_hits": stats.cas_hits,
            }
        }));
    } else {
        println!(
            "{} Resliced '{}' (noop={}, diff={}, +writable={}, +readonly={}, removed={})",
            CliTag::WORKTREE_OK,
            resolved.record.path,
            stats.noop_files,
            stats.diff_written,
            stats.scope_flipped_to_writable,
            stats.scope_flipped_to_readonly,
            stats.removed
        );
    }
}
