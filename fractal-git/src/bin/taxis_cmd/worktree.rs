//! Module: taxis_cmd::worktree — Scoped Worktree Subcommand Dispatcher
//! File Path: src/bin/taxis_cmd/worktree.rs
//! Architecture Role: Dispatches scoped worktree allocation, concurrency quota enforcement,
//!   and physical subtree projection for autonomous agent isolation.
//! Dependencies & Triggers: Invoked when `taxis worktree` is dispatched.
//! Responsibilities: Worktree listing, quota accounting, scoped materialization, Path Jail
//!   enforcement, and projection accounting measured from the filesystem.
//! Exit Semantics & Design Rationale: Exits 0 only after the projected directory exists on
//!   disk with the declared scopes; every rejection exits non-zero.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-TOP-001`: DAG topology traversal guard

use std::path::{Path, PathBuf};
use std::time::Instant;

use fg_native::{RepoDocument, WorktreeMode, WorktreeRecord, WorktreeTier};
use fractal_git::constants::cli::CliTag;
use fractal_git::{FractalRef, QuotaGovernor, ScopeProjection};

use super::common::{fail_io, print_json, reject, CliContext};

/// Dispatches native worktree subcommands (list, add, remove, prune, lock, unlock).
pub fn handle_worktree(ctx: &CliContext) {
    if ctx.args.is_empty() || ctx.args[0] == "list" {
        handle_worktree_list(ctx);
        return;
    }

    if ctx.args[0] == "add" {
        handle_worktree_add(ctx);
        return;
    }

    if ctx.args[0] == "remove" || ctx.args[0] == "rm" {
        super::worktree_lifecycle::handle_worktree_remove(ctx);
        return;
    }

    if ctx.args[0] == "lock" {
        super::worktree_lifecycle::handle_worktree_lock(ctx);
        return;
    }

    if ctx.args[0] == "unlock" {
        super::worktree_lifecycle::handle_worktree_unlock(ctx);
        return;
    }

    if ctx.args[0] == "reslice" {
        super::repo_mode::assert_strict_mode_or_reject(&ctx.git_dir, "worktree reslice");
        super::worktree_projection::handle_worktree_reslice(ctx);
        return;
    }

    if ctx.args[0] == "prune" {
        let pruned_ctx = CliContext {
            git_dir: ctx.git_dir.clone(),
            args: ctx.args[1..].to_vec(),
            json_mode: ctx.json_mode,
        };
        super::reclaim::handle_reclaim(&pruned_ctx);
        return;
    }

    reject(
        CliTag::ERROR,
        format!(
            "worktree subcommand '{}' is not implemented; supported subcommands: \
             'list', 'add', 'reslice', 'remove', 'lock', 'unlock', 'prune'",
            ctx.args[0]
        ),
    )
}

/// Lists active worktree slots, quota constraints, and trunk projection modes.
fn handle_worktree_list(ctx: &CliContext) {
    let quota = QuotaGovernor::default();
    let registered = list_registered_worktrees(&ctx.git_dir);
    let available_slots = quota
        .max_concurrent_worktrees()
        .saturating_sub(registered.len());

    if ctx.args.iter().any(|arg| arg == "--porcelain") {
        let work_root = ctx
            .git_dir
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .replace('\\', "/");
        let head_state = fg_topology::DiskRefStore::new(&ctx.git_dir)
            .head()
            .unwrap_or(fg_topology::HeadState::Absent);
        println!("worktree {work_root}");
        match head_state {
            fg_topology::HeadState::Symbolic { name, .. } => println!("branch {name}"),
            fg_topology::HeadState::Detached(oid) => {
                println!("HEAD {}", oid.to_hex());
                println!("detached");
            }
            fg_topology::HeadState::Absent => {}
        }
        for record in &registered {
            let p = record.path.replace('\\', "/");
            println!("\nworktree {p}");
            if record.locked {
                match record.lock_reason.as_deref() {
                    Some(reason) if !reason.is_empty() => println!("locked {reason}"),
                    _ => println!("locked"),
                }
            }
        }
        return;
    }

    if ctx.json_mode {
        let active_projections: Vec<serde_json::Value> = registered
            .iter()
            .map(|record| {
                serde_json::json!({
                    "path": record.path,
                    "mode": format!("{:?}", record.mode),
                    "scopes": record.scopes,
                    "is_full_universe": record.is_full,
                    "tier": format!("{:?}", record.tier),
                    "locked": record.locked,
                    "lock_reason": record.lock_reason,
                })
            })
            .collect();
        let worktree_payload = serde_json::json!({
            "engine": "taxis",
            "operation": "worktree_list",
            "max_concurrency": quota.max_concurrent_worktrees(),
            "available_slots": available_slots,
            "system_trunk": {
                "ref": "refs/heads/main",
                "projection": "full",
                "mode": "PhysicalHost"
            },
            "active_projections": active_projections
        });
        print_json(&worktree_payload);
        return;
    }

    if super::repo_mode::resolve_repo_mode(&ctx.git_dir)
        .is_some_and(fg_core::models::RepoMode::is_normal)
    {
        println!("=== Git-Equivalent Worktrees ===");
        println!(
            "  Primary Worktree  : {} [full]",
            ctx.git_dir.parent().unwrap_or(Path::new(".")).display()
        );
        println!("  Linked Worktrees  : {}", registered.len());
        for record in &registered {
            print_worktree_record_line(record);
        }
        return;
    }

    println!("=== Taxis Scoped Worktree Matrix ===");
    println!("  System Trunk (L0) : refs/heads/main [Projection: Full Universe (100%)]");
    println!("  Integration Trunk : refs/fractal/trunk [Dual-Trunk Mode Active]");
    println!(
        "  Active Allocations: {} (Available Slots: {})",
        registered.len(),
        available_slots
    );
    for record in &registered {
        print_worktree_record_line(record);
    }
    println!("  Worktree Strategy : Scoped Subtree Projection (Default: Non-Full)");
}

fn print_worktree_record_line(record: &WorktreeRecord) {
    if !record.locked {
        println!(
            "    - {} [mode: {:?}, scopes: {:?}]",
            record.path, record.mode, record.scopes
        );
        return;
    }
    match record.lock_reason.as_deref() {
        Some(reason) if !reason.is_empty() => println!(
            "    - {} [mode: {:?}, scopes: {:?}] [locked: {}]",
            record.path, record.mode, record.scopes, reason
        ),
        _ => println!(
            "    - {} [mode: {:?}, scopes: {:?}] [locked]",
            record.path, record.mode, record.scopes
        ),
    }
}

/// Reads the worktree registry from the repository container's `WKTR` section.
///
/// A missing or unreadable container yields an empty registry rather than a failure: `worktree list`
/// is a read-only inspection command and must remain usable on a repository that was never
/// initialized, where the honest answer is "no worktrees".
fn list_registered_worktrees(git_dir: &Path) -> Vec<WorktreeRecord> {
    let container_path = repository_container_path(git_dir);
    let Ok(wktr) = RepoDocument::load_wktr_section(&container_path) else {
        return Vec::new();
    };
    wktr.records().to_vec()
}

/// Resolves the repository container path.
///
/// Delegates to the single definition in `fg_native`; a locally rebuilt path is how this module
/// drifted onto `<git_dir>/fractal/repo.txc` while initialization wrote `<git_dir>/repo.txc`.
fn repository_container_path(git_dir: &Path) -> PathBuf {
    let common_dir = super::repo_view::resolve_common_dir(git_dir);
    fg_native::container_path(&common_dir)
}

struct RegisterWorktreeRequest<'a> {
    common_dir: &'a Path,
    destination: &'a Path,
    record: WorktreeRecord,
    seed_refs: &'a [&'a str],
    base_commit_oid: Option<fg_core::models::Oid>,
    quota: &'a QuotaGovernor,
    overrides: &'a fg_core::models::FractalLimitOverrides,
    preflight: &'a super::worktree_projection::ProjectionPreflightPlan,
    mode: WorktreeMode,
    is_full: bool,
}

fn build_atomic_quota_request<'a>(
    req: &'a RegisterWorktreeRequest<'a>,
    existing_usage: (u64, u64),
) -> fg_gate::ProjectionQuotaRequest<'a> {
    let q_mode = match req.mode {
        WorktreeMode::Virtual => fg_gate::ProjectionMaterializationMode::Virtual,
        WorktreeMode::Sparse => fg_gate::ProjectionMaterializationMode::Sparse,
        WorktreeMode::Cow => fg_gate::ProjectionMaterializationMode::Cow,
        WorktreeMode::Full => fg_gate::ProjectionMaterializationMode::Full,
    };
    fg_gate::ProjectionQuotaRequest {
        tier: req.preflight.tier,
        mode: if req.is_full {
            fg_gate::ProjectionMaterializationMode::Full
        } else {
            q_mode
        },
        writable_file_count: req.preflight.writable_file_count as usize,
        effective_weighted_writable_files: req.preflight.effective_weighted_writable_files,
        sparse_root_shared_files: req.preflight.sparse_root_shared_files,
        cow_shared_files: req.preflight.cow_shared_files,
        new_materialized_files: req.preflight.materialized_file_count as usize,
        new_materialized_bytes: req.preflight.materialized_bytes,
        existing_total_materialized_files: existing_usage.0,
        existing_total_materialized_bytes: existing_usage.1,
        overrides: req.overrides,
    }
}

/// Appends a newly materialized worktree to `WKTR` under container lock after re-verifying quotas.
///
/// If a concurrent writer consumes the remaining slot or file/disk quota before commit, this
/// rolls back `req.destination` and linked metadata before rejecting cleanly.
fn register_worktree(req: &RegisterWorktreeRequest<'_>) {
    let container_path = repository_container_path(req.common_dir);
    let mut quota_rejection: Option<String> = None;
    if let Err(err) = RepoDocument::mutate_sections_atomic(&container_path, |txn| {
        let mut active_count = 0usize;
        let mut existing_files = 0u64;
        let mut existing_bytes = 0u64;
        for existing in txn.wktr()?.records() {
            if existing.path != req.record.path {
                active_count += 1;
                existing_files =
                    existing_files.saturating_add(u64::from(existing.materialized_file_count));
                existing_bytes = existing_bytes.saturating_add(existing.materialized_bytes);
            }
        }
        if let Err(quota_err) = req.quota.assert_spawn_capacity(active_count) {
            quota_rejection = Some(quota_err.to_string());
            return Err(fg_native::NativeError::Io(std::io::Error::other(
                "quota_rejected",
            )));
        }
        let quota_req = build_atomic_quota_request(req, (existing_files, existing_bytes));
        if let Err(quota_err) = req.quota.assert_projection_admitted(&quota_req) {
            quota_rejection = Some(quota_err.to_string());
            return Err(fg_native::NativeError::Io(std::io::Error::other(
                "quota_rejected",
            )));
        }

        txn.wktr_mut()?.upsert(req.record.clone())?;
        if let Some(oid) = req.base_commit_oid {
            for &ref_name in req.seed_refs {
                if txn.refs()?.get(ref_name).is_none() {
                    txn.refs_mut()?.upsert(fg_native::RefRecord {
                        name: ref_name.to_owned(),
                        oid,
                        peeled: None,
                    })?;
                }
            }
        }
        Ok(fg_native::MutationOutcome::Commit(()))
    }) {
        let _ = super::worktree_lifecycle::remove_tree_clearing_readonly(req.destination);
        super::worktree_projection::cleanup_linked_worktree_metadata(
            req.common_dir,
            &req.record.path,
        );
        if let Some(reason) = quota_rejection {
            reject(CliTag::ERROR, reason);
        }
        match err {
            fg_native::NativeError::Io(_) => fail_io(
                format!("update repository container '{}'", container_path.display()),
                err,
            ),
            other => reject(CliTag::ERROR, other),
        }
    }
}

/// Allocates an isolated worktree with specified projection scope and storage mode.
fn handle_worktree_add(ctx: &CliContext) {
    if ctx.args.len() < 2 {
        reject(
            CliTag::ERROR,
            concat!(
                "Usage: taxis worktree add <path> [--scope <prefix...>] ",
                "[--full] [--mode <virtual|cow|sparse>]"
            ),
        );
    }
    let target_path = &ctx.args[1];
    let mut options = parse_worktree_add_options(&ctx.args[2..]);
    let (scopes, is_full, mode) = (options.scopes.clone(), options.is_full, options.mode);

    let mut projection = if is_full {
        ScopeProjection::full()
    } else if scopes.is_empty() {
        ScopeProjection::scoped(vec![target_path.clone()])
    } else {
        ScopeProjection::scoped(scopes.clone())
    }
    .with_excludes(options.excludes.clone());

    let repo_view = super::repo_view::RepoView::open(ctx).ok();
    let vault_state = fg_topology::PolicyVaultStore::load_state(&ctx.git_dir);
    let (taxonomy, limit_overrides) =
        super::worktree_projection::extract_taxonomy_and_limits(&vault_state)
            .unwrap_or_else(|err| reject(CliTag::AUTHORITY_BREACH, err));
    let floor = fg_gate::BranchGovernanceFloor::from_vault_state(&ctx.git_dir, vault_state);
    let global_quota = limit_overrides.resolve_global_quota();
    let quota = QuotaGovernor::new(
        global_quota.max_concurrent_worktrees as usize,
        global_quota.max_workspace_disk_bytes,
    );
    let common_dir = repo_view
        .as_ref()
        .map(|view| view.common_dir().to_path_buf())
        .unwrap_or_else(|| super::repo_view::resolve_common_dir(&ctx.git_dir));
    let work_root = repo_view
        .as_ref()
        .map(|view| view.work_root().to_path_buf())
        .unwrap_or_else(|| super::repo_view::resolve_work_root(&common_dir));
    let fallback_wktr = if repo_view
        .as_ref()
        .and_then(|view| view.wktr_section().ok().flatten())
        .is_none()
    {
        super::worktree_projection::load_common_wktr(&common_dir)
    } else {
        None
    };
    let existing_wktr = repo_view
        .as_ref()
        .and_then(|view| view.wktr_section().ok().flatten())
        .or(fallback_wktr.as_ref());
    let existing_count = existing_wktr.map_or(0, |wktr| wktr.records().len());
    if let Err(quota_err) = quota.assert_spawn_capacity(existing_count) {
        reject(CliTag::ERROR, quota_err);
    }
    let guard_ctx = super::worktree_branch_guard::WorktreeGuardContext {
        cli: ctx,
        floor: &floor,
        repo_view: repo_view.as_ref(),
    };
    super::worktree_branch_guard::apply_branch_and_scope_guards(
        &guard_ctx,
        &mut options,
        &projection,
    );

    let fractal_ref_opt = options.fractal_ref();
    if let Err(sub_err) = super::worktree_projection::enforce_registered_parent_and_inherit_excludes(
        (&common_dir, existing_wktr),
        fractal_ref_opt.as_ref(),
        &mut projection,
    ) {
        reject(CliTag::VERIFY_FAIL, sub_err);
    }

    let is_normal_mode = super::repo_mode::resolve_repo_mode(&ctx.git_dir)
        .is_some_and(fg_core::models::RepoMode::is_normal);
    if is_normal_mode {
        if options.cell_id.is_some()
            || options.card_id.is_some()
            || options.subagent_id.is_some()
            || options.cascade_slug.is_some()
            || options.facade_type.is_some()
            || !options.parent_scopes.is_empty()
            || !options.seed_mounts.is_empty()
            || ctx.args.iter().any(|arg| arg == "--bypass-branch-guard")
        {
            super::repo_mode::assert_strict_mode_or_reject(
                &ctx.git_dir,
                "worktree strict governance flags",
            );
        }
    } else {
        let scope_refs: Vec<&str> = projection.scopes.iter().map(String::as_str).collect();
        super::blackboard::assert_blackboard_scope_permitted(
            &ctx.git_dir,
            if projection.is_full {
                None
            } else {
                Some(&scope_refs)
            },
            options.subagent_id.as_deref(),
            options.cell_id.as_deref(),
        );
    }

    let started_at = Instant::now();
    let normalized_target = target_path.replace('\\', "/");
    let projection_tier = super::worktree_projection::resolve_projection_tier(
        fractal_ref_opt.as_ref(),
        projection.is_full,
    );
    let preflight_req = super::worktree_projection::ProjectionPreflightRequest {
        common_dir: &common_dir,
        work_root: &work_root,
        repo_view: repo_view.as_ref(),
        projection: &projection,
        mode,
        tier: projection_tier,
        target_commit_or_ref: options.target_commit.as_deref(),
        from_workspace: options.from_workspace,
        taxonomy: &taxonomy,
        overrides: &limit_overrides,
        wktr: existing_wktr,
        quota: &quota,
    };
    let preflight = super::worktree_projection::compute_projection_preflight(&preflight_req)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err));

    if !ctx.json_mode {
        if let Some(ref warn_msg) = preflight.quota_verdict.warning_message {
            eprintln!("[taxis warning] {warn_msg}");
        }
    }

    let destination = resolve_safe_worktree_path(&work_root, &normalized_target)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err));

    let warm_ctx = super::worktree_projection::MaterializeContext {
        common_dir: &common_dir,
        work_root: &work_root,
        destination: &destination,
        mode,
        odb: repo_view
            .as_ref()
            .map(super::repo_view::RepoView::odb_router),
    };
    let warm_stats =
        if !options.no_warm_slot && mode != WorktreeMode::Virtual && !destination.exists() {
            preflight.resolved_base_commit.and_then(|tree_or_commit| {
                super::worktree_projection::try_materialize_via_warm_slot(
                    &warm_ctx,
                    &preflight.plan,
                    tree_or_commit,
                    &projection,
                )
            })
        } else {
            None
        };

    if warm_stats.is_none() {
        if let Err(create_err) = std::fs::create_dir_all(&destination) {
            fail_io(
                format!("create worktree directory '{}'", destination.display()),
                create_err,
            );
        }
    }

    let materialized = if let Some(stats) = warm_stats {
        materialize_projection(&destination, &projection)
            + stats.noop_files
            + stats.diff_written
            + stats.scope_flipped_to_writable
            + stats.scope_flipped_to_readonly
    } else {
        materialize_projection(&destination, &projection)
            + super::worktree_projection::execute_preflight_plan(&warm_ctx, &preflight.plan)
    };
    let fractal_git_ref = fractal_ref_opt.as_ref().map(FractalRef::to_git_ref);
    let head_branch_ref = fractal_ref_opt
        .as_ref()
        .and_then(FractalRef::to_short_branch_name)
        .map(|short| format!("refs/heads/{short}"))
        .or_else(|| {
            options.explicit_branch.as_deref().map(|raw| {
                if raw.starts_with("refs/") {
                    raw.to_owned()
                } else {
                    let short = super::fractal_context::strip_branch_prefixes(raw);
                    format!("refs/heads/{short}")
                }
            })
        });
    let linked_head_ref = head_branch_ref.as_deref().or(fractal_git_ref.as_deref());
    let base_commit_oid = preflight.resolved_base_commit.or_else(|| {
        resolve_base_commit_oid(
            repo_view.as_ref(),
            &common_dir,
            options.target_commit.as_deref(),
        )
    });
    if let Err(link_err) = super::worktree_projection::provision_linked_worktree(
        &super::worktree_projection::LinkedProvisionSpec {
            common_dir: &common_dir,
            repo_view: repo_view.as_ref(),
            destination: &destination,
            normalized_target: &normalized_target,
            projection: &projection,
            mode,
            branch_ref: linked_head_ref,
            base_commit: base_commit_oid,
            plan: &preflight.plan,
        },
    ) {
        let _ = super::worktree_lifecycle::remove_tree_clearing_readonly(&destination);
        reject(CliTag::ERROR, link_err);
    }
    let mounted_seeds = mount_worktree_seeds(
        &common_dir,
        &destination,
        &options.seed_mounts,
        &preflight.plan,
    );
    let creation_latency_us = started_at.elapsed().as_micros() as u64;
    let mut record = if projection.is_full {
        WorktreeRecord::full(normalized_target.clone())
    } else {
        WorktreeRecord::sparse(normalized_target.clone(), projection.scopes.clone())
    };
    record.mode = mode;
    record.tier = WorktreeTier::Hot;
    let mut seed_refs: Vec<&str> = Vec::new();
    if let Some(ref head_ref) = head_branch_ref {
        seed_refs.push(head_ref.as_str());
    }
    if let Some(ref frac_ref) = fractal_git_ref {
        if !seed_refs.contains(&frac_ref.as_str()) {
            seed_refs.push(frac_ref.as_str());
        }
    }
    record.fractal_ref = fractal_git_ref.clone();
    record.projection_tier = Some(preflight.tier);
    record.exclude_patterns = projection.exclude_patterns.clone();
    record.writable_file_count = preflight.writable_file_count;
    record.materialized_file_count = preflight.materialized_file_count;
    record.materialized_bytes = preflight.materialized_bytes;
    register_worktree(&RegisterWorktreeRequest {
        common_dir: &common_dir,
        destination: &destination,
        record,
        seed_refs: &seed_refs,
        base_commit_oid,
        quota: &quota,
        overrides: &limit_overrides,
        preflight: &preflight,
        mode,
        is_full: projection.is_full,
    });

    if ctx.json_mode {
        let mut worktree_payload = serde_json::json!({
            "engine": "taxis",
            "status": "worktree_allocated",
            "path": target_path,
            "absolute_path": destination.display().to_string(),
            "projection_tier": preflight.tier.as_str(),
            "is_full_universe": projection.is_full,
            "scopes": projection.scopes,
            "exclude_patterns": projection.exclude_patterns,
            "writable_file_count": preflight.writable_file_count,
            "effective_weighted_writable_files": preflight.effective_weighted_writable_files,
            "materialized_file_count": preflight.materialized_file_count,
            "materialized_bytes": preflight.materialized_bytes,
            "soft_warning": preflight.quota_verdict.warning_message,
            "mode": format!("{:?}", mode),
            "materialized_entries": materialized,
            "warm_slot_hit": warm_stats.is_some(),
            "mounted_seeds": mounted_seeds,
            "creation_latency_us": creation_latency_us
        });
        if let Some(stats) = warm_stats {
            worktree_payload["reslice_stats"] = serde_json::json!({
                "noop_files": stats.noop_files,
                "scope_flipped_to_writable": stats.scope_flipped_to_writable,
                "scope_flipped_to_readonly": stats.scope_flipped_to_readonly,
                "diff_written": stats.diff_written,
                "removed": stats.removed,
                "cas_hits": stats.cas_hits,
            });
        }
        print_json(&worktree_payload);
    } else {
        println!(
            "{} Allocated Scoped Worktree '{}'",
            CliTag::WORKTREE_OK,
            target_path
        );
        println!("  Projection Tier : {}", preflight.tier.as_str());
        println!("  Projection Mode : {:?}", mode);
        println!(
            "  Full Universe   : {}",
            if projection.is_full {
                "YES (--full)"
            } else {
                "NO (Scoped Subtree)"
            }
        );
        println!("  Scoped Envelopes: {:?}", projection.scopes);
        if !projection.exclude_patterns.is_empty() {
            println!("  Exclusions      : {:?}", projection.exclude_patterns);
        }
        println!(
            "  Preflight Quota : {} writable (weighted {:.1}) / {} materialized ({} B)",
            preflight.writable_file_count,
            preflight.effective_weighted_writable_files,
            preflight.materialized_file_count,
            preflight.materialized_bytes
        );
        println!("  Materialized    : {} entries", materialized);
        println!("  Creation Latency: {} µs", creation_latency_us);
    }
}

fn resolve_base_commit_oid(
    repo_view: Option<&super::repo_view::RepoView>,
    common_dir: &Path,
    target_commit: Option<&str>,
) -> Option<fg_core::models::Oid> {
    let fallback_view;
    let view = match repo_view {
        Some(existing) => existing,
        None => {
            let view_ctx = CliContext {
                git_dir: common_dir.to_path_buf(),
                args: Vec::new(),
                json_mode: false,
            };
            fallback_view = super::repo_view::RepoView::open(&view_ctx).ok()?;
            &fallback_view
        }
    };
    if let Some(spec) = target_commit {
        if let Ok(oid) = view.resolve(spec) {
            return Some(oid);
        }
    }
    view.effective_head_commit()
        .ok()
        .flatten()
        .map(|(_, oid)| oid)
        .or_else(|| view.resolve("HEAD").ok())
}

/// Creates the scoped envelope directories beneath the worktree root.
///
/// A scoped projection with a trailing separator denotes a directory envelope; a bare path
/// denotes an unmaterialized file envelope. Creating the envelope makes the allocation observable on disk
/// instead of merely asserted in the output.
fn is_internal_metadata_path(rel_path: &str) -> bool {
    rel_path.split(['/', '\\']).next().is_some_and(|head| {
        let trimmed = head.trim_end_matches('.');
        trimmed.eq_ignore_ascii_case(".git") || trimmed.eq_ignore_ascii_case(".taxis")
    })
}

fn verify_contained_without_symlinks(
    root: &Path,
    joined: &Path,
    rel_path: &str,
) -> Result<(), String> {
    let canon_root = std::fs::canonicalize(root)
        .map_err(|err| format!("[PATH_ESCAPE] canonicalize worktree root: {err}"))?;
    let rel = joined
        .strip_prefix(root)
        .map_err(|_| format!("[PATH_ESCAPE] '{rel_path}' escapes root"))?;
    let mut cursor = root.to_path_buf();
    for component in rel.components() {
        cursor.push(component);
        match std::fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || std::fs::read_link(&cursor).is_ok() {
                    return Err(format!(
                        "[PATH_ESCAPE] path '{rel_path}' crosses or targets a symlink"
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(format!("[PATH_ESCAPE] stat '{rel_path}': {err}")),
        }
    }
    let mut ancestor = joined.parent();
    while let Some(dir) = ancestor {
        if dir.exists() {
            let canon_anc = std::fs::canonicalize(dir)
                .map_err(|err| format!("[PATH_ESCAPE] canonicalize '{rel_path}': {err}"))?;
            if !canon_anc.starts_with(&canon_root) {
                return Err(format!("[PATH_ESCAPE] '{rel_path}' resolves outside root"));
            }
            break;
        }
        ancestor = dir.parent();
    }
    Ok(())
}

fn resolve_safe_worktree_path(root: &Path, rel_path: &str) -> Result<PathBuf, String> {
    if is_internal_metadata_path(rel_path) {
        return Err(format!(
            "[PATH_ESCAPE] worktree path '{rel_path}' cannot target repository metadata"
        ));
    }
    let joined =
        fg_core::safe_join(root, rel_path).map_err(|err| format!("[PATH_ESCAPE] {err}"))?;
    verify_contained_without_symlinks(root, &joined, rel_path)?;
    Ok(joined)
}

fn materialize_projection(destination: &Path, projection: &ScopeProjection) -> usize {
    if projection.is_full {
        return 0;
    }
    let mut created = 0usize;
    for scope in &projection.scopes {
        let cleaned = scope.trim_matches('/').replace('\\', "/");
        if cleaned.is_empty() {
            continue;
        }
        let envelope = resolve_safe_worktree_path(destination, &cleaned)
            .unwrap_or_else(|err| reject(CliTag::ERROR, err));
        let result = if scope.ends_with('/') {
            std::fs::create_dir_all(&envelope)
        } else {
            match envelope.parent() {
                Some(parent) => std::fs::create_dir_all(parent),
                None => Ok(()),
            }
        };
        match result {
            Ok(()) => created += 1,
            Err(create_err) => fail_io(format!("materialize scope '{}'", scope), create_err),
        }
    }
    created
}

/// Parses CLI flags specific to `worktree add` command.
/// Options accepted by `worktree add`.
pub(super) struct WorktreeAddOptions {
    /// Path envelopes the worktree may write.
    pub(super) scopes: Vec<String>,
    /// Excluded subpath or `*.ext` patterns subtracted from scopes.
    pub(super) excludes: Vec<String>,
    /// Optional parent scope envelopes against which child scopes are subsumption-checked.
    pub(super) parent_scopes: Vec<String>,
    /// Whether the worktree materializes the full universe.
    pub(super) is_full: bool,
    /// Storage mode the projection uses.
    pub(super) mode: WorktreeMode,
    /// Integration cell the worktree belongs to, when one was named.
    pub(super) cell_id: Option<String>,
    /// Parent Agent worktree a subagent hangs under, when one was named.
    pub(super) card_id: Option<String>,
    /// Subagent identifier, which makes the reference an ephemeral leaf.
    pub(super) subagent_id: Option<String>,
    /// Target branch or commit OID to project from Git ODB.
    pub(super) target_commit: Option<String>,
    /// Explicit branch flag (`--branch` / `-b`) validated against branch governance.
    pub(super) explicit_branch: Option<String>,
    /// Cascade child slug (`--cascade <slug>`) derived from active parent branch.
    pub(super) cascade_slug: Option<String>,
    /// Optional facade type (`--facade <type>`) when cascading from a Cell Main branch.
    pub(super) facade_type: Option<String>,
    /// Whether to explicitly clone from dirty worktree instead of commit tree.
    pub(super) from_workspace: bool,
    /// Opt out of claiming a recycled warm slot when allocating a new projection.
    pub(super) no_warm_slot: bool,
    /// Orthogonal env seeds (`<seed-id[:rel_dir]>`) mounted after materialization.
    pub(super) seed_mounts: Vec<String>,
}

impl WorktreeAddOptions {
    /// Builds the fractal reference this worktree occupies, or `None` when no topology was named.
    ///
    /// Creating a worktree without a reference stays supported: `worktree add` also serves plain
    /// scoped checkouts, and demanding a cell would break those callers. The reference is only
    /// formed when the caller supplies enough of the path to name one.
    pub(super) fn fractal_ref(&self) -> Option<FractalRef> {
        let cell = self.cell_id.as_ref()?;
        match (&self.card_id, &self.subagent_id) {
            (Some(card), Some(sub)) => Some(FractalRef::SubAgentWorktree {
                cell_id: cell.clone(),
                card_id: card.clone(),
                subagent_id: sub.clone(),
            }),
            (Some(card), None) => Some(FractalRef::CardWorktree {
                cell_id: cell.clone(),
                card_id: card.clone(),
            }),
            (None, _) => Some(FractalRef::CellMain {
                cell_id: cell.clone(),
            }),
        }
    }
}

fn parse_worktree_add_options(args: &[String]) -> WorktreeAddOptions {
    let mut options = WorktreeAddOptions {
        scopes: Vec::new(),
        excludes: Vec::new(),
        parent_scopes: Vec::new(),
        is_full: false,
        mode: WorktreeMode::Virtual,
        cell_id: None,
        card_id: None,
        subagent_id: None,
        target_commit: None,
        explicit_branch: None,
        cascade_slug: None,
        facade_type: None,
        from_workspace: false,
        no_warm_slot: false,
        seed_mounts: Vec::new(),
    };

    let mut target_commit_slice: Option<&str> = None;
    let mut cursor = 0;
    while cursor < args.len() {
        match args[cursor].as_str() {
            "--full" => {
                options.is_full = true;
                cursor += 1;
            }
            "--scope" if cursor + 1 < args.len() => {
                options.scopes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--exclude" | "-x" if cursor + 1 < args.len() => {
                options.excludes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--parent-scope" if cursor + 1 < args.len() => {
                options.parent_scopes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--mode" if cursor + 1 < args.len() => {
                options.mode = match args[cursor + 1].as_str() {
                    "cow" => WorktreeMode::Cow,
                    "sparse" => WorktreeMode::Sparse,
                    _ => WorktreeMode::Virtual,
                };
                cursor += 2;
            }
            "--cell" if cursor + 1 < args.len() => {
                options.cell_id = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--card" if cursor + 1 < args.len() => {
                options.card_id = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--sub" if cursor + 1 < args.len() => {
                options.subagent_id = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--cascade" if cursor + 1 < args.len() => {
                options.cascade_slug = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--facade" if cursor + 1 < args.len() => {
                options.facade_type = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--branch" | "-b" if cursor + 1 < args.len() => {
                options.explicit_branch = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--commit" | "-c" | "--ref" if cursor + 1 < args.len() => {
                options.target_commit = Some(args[cursor + 1].clone());
                cursor += 2;
            }
            "--bypass-branch-guard" => cursor += 1,
            "--bypass-reason" | "--reason" if cursor + 1 < args.len() => cursor += 2,
            "--workspace" | "--dirty" => {
                options.from_workspace = true;
                cursor += 1;
            }
            "--no-warm-slot" => {
                options.no_warm_slot = true;
                cursor += 1;
            }
            "--seed-mount" if cursor + 1 < args.len() => {
                options.seed_mounts.push(args[cursor + 1].clone());
                cursor += 2;
            }
            other
                if !other.starts_with('-')
                    && options.target_commit.is_none()
                    && target_commit_slice.is_none() =>
            {
                target_commit_slice = Some(other);
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }
    if options.target_commit.is_none() {
        options.target_commit = target_commit_slice.map(str::to_owned);
    }

    options
}

fn mount_worktree_seeds(
    common_dir: &Path,
    destination: &Path,
    specs: &[String],
    plan: &super::worktree_projection::MaterializationPlan,
) -> Vec<String> {
    if specs.is_empty() {
        return Vec::new();
    }
    let tracked: Vec<String> = match plan {
        super::worktree_projection::MaterializationPlan::Odb(entries) => {
            entries.iter().map(|entry| entry.rel_path.clone()).collect()
        }
        super::worktree_projection::MaterializationPlan::Workspace(entries) => {
            entries.iter().map(|entry| entry.rel_path.clone()).collect()
        }
        super::worktree_projection::MaterializationPlan::Virtual => Vec::new(),
    };
    let store = fg_storage::EnvSeedStore::open_for_repo(common_dir);
    let mut mounted = Vec::with_capacity(specs.len());
    for raw_spec in specs {
        let (seed_id, mount_override) = match raw_spec.split_once(':') {
            Some((id, rel)) => (id, Some(rel)),
            None => (raw_spec.as_str(), None),
        };
        match store.mount_seed(seed_id, destination, mount_override, false, &tracked) {
            Ok(outcome) => {
                push_mounted_seed_label(&mut mounted, &outcome.seed_id, &outcome.mount_rel_path)
            }
            Err(err) => reject_seed_mount_err(destination, raw_spec, err),
        }
    }
    mounted
}

fn push_mounted_seed_label(mounted: &mut Vec<String>, seed_id: &str, mount_rel_path: &str) {
    let mut label = String::with_capacity(seed_id.len() + mount_rel_path.len() + 1);
    label.push_str(seed_id);
    label.push(':');
    label.push_str(mount_rel_path);
    mounted.push(label);
}

#[cold]
fn reject_seed_mount_err(destination: &Path, raw_spec: &str, err: std::io::Error) -> ! {
    let _ = super::worktree_lifecycle::remove_tree_clearing_readonly(destination);
    reject(CliTag::ERROR, format!("mount env seed '{raw_spec}': {err}"));
}
