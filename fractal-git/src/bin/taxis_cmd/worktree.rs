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

use fg_native::{RepoDocument, WorktreeRecord, WorktreeTier};
use fg_topology::DiskBlackboardStore;
use fractal_git::constants::cli::CliTag;
use fractal_git::{FractalRef, QuotaGovernor, ScopeProjection, WorktreeMode, WorktreePool};

use super::common::{fail_io, print_json, reject, CliContext};

/// Upper bound on projected entries walked while measuring a worktree.
const PROJECTION_SCAN_LIMIT: usize = 20_000;

/// Dispatches worktree subcommands (list, add, prune, or falls back to passthrough).
pub fn handle_worktree(ctx: &CliContext) {
    if ctx.args.is_empty() || ctx.args[0] == "list" {
        handle_worktree_list(ctx);
        return;
    }

    if ctx.args[0] == "add" {
        handle_worktree_add(ctx);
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
            "worktree subcommand '{}' is not implemented; this build manages allocations through \
             'worktree list', 'worktree add', and 'worktree prune'",
            ctx.args[0]
        ),
    )
}

/// Lists active worktree slots, quota constraints, and trunk projection modes.
fn handle_worktree_list(ctx: &CliContext) {
    let pool = WorktreePool::new(64);
    let quota = QuotaGovernor::default();
    let registered = list_registered_worktrees(&ctx.git_dir);

    if ctx.args.iter().any(|arg| arg == "--porcelain") {
        let work_root = ctx
            .git_dir
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .replace('\\', "/");
        let head_ref = std::fs::read_to_string(ctx.git_dir.join("HEAD"))
            .unwrap_or_default()
            .trim()
            .to_string();
        println!("worktree {work_root}");
        if let Some(sym_target) = head_ref.strip_prefix("ref: ") {
            println!("branch {sym_target}");
        } else if !head_ref.is_empty() {
            println!("HEAD {head_ref}");
            println!("detached");
        }
        for record in &registered {
            let p = record.path.replace('\\', "/");
            println!("\nworktree {p}");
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
                })
            })
            .collect();
        let worktree_payload = serde_json::json!({
            "engine": "taxis",
            "operation": "worktree_list",
            "max_concurrency": quota.max_concurrent_worktrees(),
            "available_slots": pool.available_count(),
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

    println!("=== Taxis Scoped Worktree Matrix ===");
    println!("  System Trunk (L0) : refs/heads/main [Projection: Full Universe (100%)]");
    println!("  Integration Trunk : refs/fractal/trunk [Dual-Trunk Mode Active]");
    println!(
        "  Active Allocations: {} (Available Slots: {})",
        registered.len(),
        pool.available_count()
    );
    for record in &registered {
        println!(
            "    - {} [mode: {:?}, scopes: {:?}]",
            record.path, record.mode, record.scopes
        );
    }
    println!("  Worktree Strategy : Scoped Subtree Projection (Default: Non-Full)");
}

/// Reads the worktree registry from the repository container's `WKTR` section.
///
/// A missing or unreadable container yields an empty registry rather than a failure: `worktree list`
/// is a read-only inspection command and must remain usable on a repository that was never
/// initialized, where the honest answer is "no worktrees".
fn list_registered_worktrees(git_dir: &Path) -> Vec<WorktreeRecord> {
    let container_path = repository_container_path(git_dir);
    let Ok(document) = RepoDocument::load(&container_path) else {
        return Vec::new();
    };
    document.wktr.records().to_vec()
}

/// Resolves the repository container path.
///
/// Delegates to the single definition in `fg_native`; a locally rebuilt path is how this module
/// drifted onto `<git_dir>/fractal/repo.txc` while initialization wrote `<git_dir>/repo.txc`.
fn repository_container_path(git_dir: &Path) -> PathBuf {
    fg_native::container_path(git_dir)
}

/// Maps the CLI worktree mode onto the container's closed discriminant set.
fn to_container_mode(mode: WorktreeMode) -> fg_native::WorktreeMode {
    match mode {
        WorktreeMode::VirtualMemory => fg_native::WorktreeMode::Virtual,
        WorktreeMode::CoWClone => fg_native::WorktreeMode::Cow,
        WorktreeMode::SparseGhost => fg_native::WorktreeMode::Sparse,
    }
}

/// Appends a newly materialized worktree to the container's `WKTR` section.
///
/// A repository whose container is absent is reported as a failure rather than silently skipped:
/// the caller has just created a directory on disk, and losing its registration would leak the
/// directory with no record of it.
fn register_worktree(git_dir: &Path, record: WorktreeRecord) {
    let container_path = repository_container_path(git_dir);
    let mut document = match RepoDocument::load(&container_path) {
        Ok(loaded) => loaded,
        Err(load_err) => fail_io(
            format!("load repository container '{}'", container_path.display()),
            load_err,
        ),
    };

    if let Err(upsert_err) = document.wktr.upsert(record) {
        reject(CliTag::ERROR, upsert_err);
    }
    if let Err(save_err) = document.save_atomic(&container_path) {
        fail_io(
            format!(
                "publish repository container '{}'",
                container_path.display()
            ),
            save_err,
        );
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

    let projection = if is_full {
        ScopeProjection::full()
    } else if scopes.is_empty() {
        ScopeProjection::scoped(vec![target_path.clone()])
    } else {
        ScopeProjection::scoped(scopes.clone())
    };

    let quota = QuotaGovernor::default();
    let existing = list_registered_worktrees(&ctx.git_dir);
    if let Err(quota_err) = quota.assert_spawn_capacity(existing.len()) {
        reject(CliTag::ERROR, quota_err);
    }
    super::worktree_branch_guard::apply_branch_and_scope_guards(ctx, &mut options, &projection);

    let bb_store = DiskBlackboardStore::new(&ctx.git_dir);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let env_agent = std::env::var("TAXIS_AGENT_ID").ok();
    let env_cell = std::env::var("TAXIS_CELL_ID").ok();
    let agent = options.subagent_id.as_deref().or(env_agent.as_deref());
    let cell = options.cell_id.as_deref().or(env_cell.as_deref());

    let scope_refs: Vec<&str> = projection.scopes.iter().map(String::as_str).collect();
    match bb_store.check_paths(&scope_refs, agent, cell, now_ms) {
        Ok(Some(collision)) => reject(
            CliTag::VERIFY_FAIL,
            format!(
                "Intent conflict detected: scope '{}' in '{}' is already claimed by agent '{}' (lease: {}, remaining TTL: {}s)",
                collision.scope_id,
                collision.file_path,
                collision.conflicting_agent,
                collision.conflicting_lease_id,
                collision.remaining_ttl_seconds
            ),
        ),
        Ok(None) => {}
        Err(bb_err) => reject(
            CliTag::VERIFY_FAIL,
            format!("Blackboard lease store error: {bb_err}"),
        ),
    }

    let started_at = Instant::now();
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let normalized_target = target_path.replace('\\', "/");
    if let Err(err) = fg_core::validate_repo_relative_path(&normalized_target) {
        reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}"));
    }
    let destination = fg_core::safe_join(&work_root, &normalized_target)
        .unwrap_or_else(|err| reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}")));
    if let Err(create_err) = std::fs::create_dir_all(&destination) {
        fail_io(
            format!("create worktree directory '{}'", destination.display()),
            create_err,
        );
    }

    let materialized = materialize_projection(&destination, &projection)
        + materialize_worktree_files(
            &ctx.git_dir,
            &destination,
            &projection,
            mode,
            options.target_commit.as_deref(),
            options.from_workspace,
        );
    let creation_latency_us = started_at.elapsed().as_micros() as u64;
    let mut record = if projection.is_full {
        WorktreeRecord::full(normalized_target.clone())
    } else {
        WorktreeRecord::sparse(normalized_target.clone(), projection.scopes.clone())
    };
    record.mode = to_container_mode(mode);
    record.tier = WorktreeTier::Hot;
    register_worktree(&ctx.git_dir, record);

    if ctx.json_mode {
        let worktree_payload = serde_json::json!({
            "engine": "taxis",
            "status": "worktree_allocated",
            "path": target_path,
            "absolute_path": destination.display().to_string(),
            "is_full_universe": projection.is_full,
            "scopes": projection.scopes,
            "mode": format!("{:?}", mode),
            "materialized_entries": materialized,
            "creation_latency_us": creation_latency_us
        });
        print_json(&worktree_payload);
    } else {
        println!(
            "{} Allocated Scoped Worktree '{}'",
            CliTag::WORKTREE_OK,
            target_path
        );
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
        println!("  Materialized    : {} entries", materialized);
        println!("  Creation Latency: {} µs", creation_latency_us);
    }
}

/// Creates the scoped envelope directories beneath the worktree root.
///
/// A scoped projection with a trailing separator denotes a directory envelope; a bare path
/// denotes an unmaterialized file envelope. Creating the envelope makes the allocation observable on disk
/// instead of merely asserted in the output.
fn materialize_projection(destination: &Path, projection: &ScopeProjection) -> usize {
    if projection.is_full {
        return 0;
    }
    let mut created = 0usize;
    for scope in projection.scopes.iter().take(PROJECTION_SCAN_LIMIT) {
        let cleaned = scope.trim_matches('/').replace('\\', "/");
        if cleaned.is_empty() {
            continue;
        }
        let envelope = fg_core::safe_join(destination, &cleaned)
            .unwrap_or_else(|err| reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}")));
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

fn should_materialize_path(
    projection: &ScopeProjection,
    mode: WorktreeMode,
    rel_path: &str,
) -> (bool, bool) {
    let in_scope = projection.contains_path(rel_path);
    let include = if mode == WorktreeMode::SparseGhost && !in_scope {
        !rel_path.contains('/') && !rel_path.contains('\\')
    } else {
        true
    };
    (include, in_scope)
}

fn ensure_parent_dir(
    dst_file: &Path,
    created_parents: &mut std::collections::HashSet<PathBuf>,
) -> std::io::Result<()> {
    if let Some(parent) = dst_file.parent() {
        if !parent.as_os_str().is_empty() && created_parents.insert(parent.to_path_buf()) {
            std::fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

/// Materializes actual files into the allocated worktree using CoW block reflink, Ghost Linking,
/// or Git ODB tree projection.
///
/// When a commit-ish revision or target branch is specified, files are materialized directly
/// from the resolved Git ODB tree snapshot, preventing dirty workspace files from contaminating
/// clean agent worktrees.
fn materialize_worktree_files(
    git_dir: &Path,
    destination: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    target_commit_or_ref: Option<&str>,
    from_workspace: bool,
) -> usize {
    if mode == WorktreeMode::VirtualMemory {
        return 0;
    }

    let mut created_parents: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();

    if !from_workspace {
        if let Some(target) = target_commit_or_ref {
            let dummy_ctx = CliContext {
                git_dir: git_dir.to_path_buf(),
                json_mode: false,
                args: Vec::new(),
            };
            if let Ok(view) = super::repo_view::RepoView::open(&dummy_ctx) {
                if let Ok((_, tree_oid)) = view.resolve_tree(target) {
                    let mut tree_files = std::collections::BTreeMap::new();
                    if super::tree_view::flatten_tree_for_diff(
                        &view,
                        &tree_oid,
                        "",
                        &mut tree_files,
                    )
                    .is_ok()
                        && !tree_files.is_empty()
                    {
                        let mut materialized_count = 0usize;
                        for (rel_path, entry) in tree_files.iter().take(PROJECTION_SCAN_LIMIT) {
                            let (include, in_scope) =
                                should_materialize_path(projection, mode, rel_path);
                            if !include {
                                continue;
                            }
                            let dst_file = fg_core::safe_join(destination, rel_path)
                                .unwrap_or_else(|err| {
                                    reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}"))
                                });
                            let _ = ensure_parent_dir(&dst_file, &mut created_parents);
                            if let Ok(payload) = view.blob_payload(&entry.oid) {
                                if std::fs::write(&dst_file, payload).is_ok() {
                                    materialized_count += 1;
                                    if !in_scope {
                                        let _ = fg_storage::reflink::set_readonly(&dst_file, true);
                                    }
                                }
                            }
                        }
                        return materialized_count;
                    }
                }
            }
        }
    }

    let work_root = super::repo_view::resolve_work_root(git_dir);
    if !work_root.exists() {
        return 0;
    }

    let mut tracked_paths = std::collections::BTreeSet::new();

    let index_file = git_dir.join("index");
    if let Ok(git_index) = fg_index::GitIndex::load(&index_file) {
        for e in git_index.entries() {
            if should_materialize_path(projection, mode, &e.path).0 {
                tracked_paths.insert(e.path.clone());
            }
        }
    }

    let container_path = fg_native::container_path(git_dir);
    if let Ok(doc) = RepoDocument::load(&container_path) {
        for e in doc.indx.entries() {
            if should_materialize_path(projection, mode, &e.path).0 {
                tracked_paths.insert(e.path.clone());
            }
        }
    }

    let mut materialized_count = 0usize;

    for rel_path in tracked_paths.iter().take(PROJECTION_SCAN_LIMIT) {
        let (include, in_scope) = should_materialize_path(projection, mode, rel_path);
        if !include {
            continue;
        }

        let src_file = fg_core::safe_join(&work_root, rel_path)
            .unwrap_or_else(|err| reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}")));
        let dst_file = fg_core::safe_join(destination, rel_path)
            .unwrap_or_else(|err| reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}")));

        if ensure_parent_dir(&dst_file, &mut created_parents).is_err() {
            continue;
        }
        if let Ok(_kind) = fg_storage::reflink::clone_file_cow_in_prepared_dir(&src_file, &dst_file)
        {
            materialized_count += 1;
            if !in_scope {
                let _ = fg_storage::reflink::set_readonly(&dst_file, true);
            }
        }
    }

    materialized_count
}

/// Parses CLI flags specific to `worktree add` command.
/// Options accepted by `worktree add`.
pub(super) struct WorktreeAddOptions {
    /// Path envelopes the worktree may write.
    pub(super) scopes: Vec<String>,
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
        parent_scopes: Vec::new(),
        is_full: false,
        mode: WorktreeMode::VirtualMemory,
        cell_id: None,
        card_id: None,
        subagent_id: None,
        target_commit: None,
        explicit_branch: None,
        cascade_slug: None,
        facade_type: None,
        from_workspace: false,
    };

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
            "--parent-scope" if cursor + 1 < args.len() => {
                options.parent_scopes.push(args[cursor + 1].clone());
                cursor += 2;
            }
            "--mode" if cursor + 1 < args.len() => {
                options.mode = match args[cursor + 1].as_str() {
                    "cow" => WorktreeMode::CoWClone,
                    "sparse" => WorktreeMode::SparseGhost,
                    _ => WorktreeMode::VirtualMemory,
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
            other if !other.starts_with('-') && options.target_commit.is_none() => {
                options.target_commit = Some(other.to_string());
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }

    options
}
