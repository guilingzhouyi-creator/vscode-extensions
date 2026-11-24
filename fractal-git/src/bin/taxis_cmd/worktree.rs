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

/// Upper bound on projected entries walked while measuring a worktree.
const PROJECTION_SCAN_LIMIT: usize = 20_000;

/// Minimum file count before spawning worker threads for parallel worktree materialization.
const PARALLEL_MATERIALIZE_THRESHOLD: usize = 128;

/// Maximum worker threads spawned for parallel worktree materialization.
const MAX_MATERIALIZE_WORKERS: usize = 4;

/// Per-worker ODB cache budget (4 MiB) for lock-free parallel pack decompression.
const WORKER_ODB_CACHE_BYTES: usize = 4 * 1024 * 1024;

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

    println!("=== Taxis Scoped Worktree Matrix ===");
    println!("  System Trunk (L0) : refs/heads/main [Projection: Full Universe (100%)]");
    println!("  Integration Trunk : refs/fractal/trunk [Dual-Trunk Mode Active]");
    println!(
        "  Active Allocations: {} (Available Slots: {})",
        registered.len(),
        available_slots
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
    fg_native::container_path(git_dir)
}

/// Appends a newly materialized worktree to the container's `WKTR` section.
///
/// A repository whose container is absent is reported as a failure rather than silently skipped:
/// the caller has just created a directory on disk, and losing its registration would leak the
/// directory with no record of it.
fn register_worktree(git_dir: &Path, record: WorktreeRecord) {
    let container_path = repository_container_path(git_dir);
    if let Err(err) = RepoDocument::update_wktr_atomic(&container_path, |wktr| wktr.upsert(record))
    {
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

    let started_at = Instant::now();
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let normalized_target = target_path.replace('\\', "/");
    let destination = resolve_safe_worktree_path(&work_root, &normalized_target)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err));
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
    record.mode = mode;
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
    for scope in projection.scopes.iter().take(PROJECTION_SCAN_LIMIT) {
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

fn should_materialize_path(
    projection: &ScopeProjection,
    mode: WorktreeMode,
    rel_path: &str,
) -> (bool, bool) {
    let in_scope = projection.contains_path(rel_path);
    let include = if mode == WorktreeMode::Sparse && !in_scope {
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

fn materialize_worker_count(item_count: usize) -> usize {
    if item_count < PARALLEL_MATERIALIZE_THRESHOLD {
        return 1;
    }
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_MATERIALIZE_WORKERS)
}

fn write_odb_plan_item(
    odb: &fg_storage::OdbRouter,
    oid: &fg_core::models::Oid,
    dst: &Path,
    in_scope: bool,
) -> bool {
    let Ok(obj) = odb.read_required(oid) else {
        return false;
    };
    if obj.kind != fg_core::models::ObjectKind::Blob {
        return false;
    }
    if std::fs::write(dst, &obj.payload).is_err() {
        return false;
    }
    if !in_scope {
        let _ = fg_storage::reflink::set_readonly(dst, true);
    }
    true
}

fn materialize_from_odb(
    git_dir: &Path,
    destination: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    target: &str,
    created_parents: &mut std::collections::HashSet<PathBuf>,
) -> Option<usize> {
    let dummy_ctx = CliContext {
        git_dir: git_dir.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = super::repo_view::RepoView::open(&dummy_ctx).ok()?;
    let (_, tree_oid) = view.resolve_tree(target).ok()?;
    let visit_dir = |dir: &str| {
        mode != WorktreeMode::Sparse || projection.is_full || projection.intersects_path(dir)
    };
    let mut tree_files = Vec::new();
    super::tree_view::flatten_tree_pruned_by(&view, &tree_oid, "", &visit_dir, &mut tree_files)
        .ok()?;
    if tree_files.is_empty() {
        return None;
    }

    let mut plans: Vec<(fg_core::models::Oid, PathBuf, bool)> =
        Vec::with_capacity(tree_files.len().min(PROJECTION_SCAN_LIMIT));
    for (rel_path, entry) in tree_files.iter().take(PROJECTION_SCAN_LIMIT) {
        let (include, in_scope) = should_materialize_path(projection, mode, rel_path);
        if !include {
            continue;
        }
        let dst_file = resolve_safe_worktree_path(destination, rel_path)
            .unwrap_or_else(|err| reject(CliTag::ERROR, err));
        let _ = ensure_parent_dir(&dst_file, created_parents);
        plans.push((entry.oid, dst_file, in_scope));
    }

    let workers = materialize_worker_count(plans.len());
    if workers <= 1 {
        let mut materialized_count = 0usize;
        for (oid, dst_file, in_scope) in &plans {
            if let Ok(payload) = view.blob_payload(oid) {
                if std::fs::write(dst_file, payload).is_ok() {
                    materialized_count += 1;
                    if !*in_scope {
                        let _ = fg_storage::reflink::set_readonly(dst_file, true);
                    }
                }
            }
        }
        return Some(materialized_count);
    }

    let objects_dir = view.git_dir().join("objects");
    let chunk_size = plans.len().div_ceil(workers);
    let total = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for chunk in plans.chunks(chunk_size) {
            let objects_ref = &objects_dir;
            let total_ref = &total;
            scope.spawn(move || {
                let Ok(odb) =
                    fg_storage::OdbRouter::with_cache_budget(objects_ref, WORKER_ODB_CACHE_BYTES)
                else {
                    return;
                };
                let mut local_count = 0usize;
                for (oid, dst_file, in_scope) in chunk {
                    if write_odb_plan_item(&odb, oid, dst_file, *in_scope) {
                        local_count += 1;
                    }
                }
                total_ref.fetch_add(local_count, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    Some(total.load(std::sync::atomic::Ordering::Relaxed))
}

fn clone_workspace_plan_item(src: &Path, dst: &Path, in_scope: bool) -> bool {
    let Ok(kind) = fg_storage::reflink::clone_file_cow_in_prepared_dir(src, dst) else {
        return false;
    };
    if !in_scope {
        if kind != fg_storage::ReflinkKind::GhostHardlink {
            let _ = fg_storage::reflink::set_readonly(dst, true);
        }
        return true;
    }
    if kind == fg_storage::ReflinkKind::GhostHardlink {
        let _ = std::fs::remove_file(dst);
        if std::fs::copy(src, dst).is_err() {
            return false;
        }
        let _ = fg_storage::reflink::set_readonly(dst, false);
    }
    true
}

fn collect_workspace_plans(
    git_dir: &Path,
    work_root: &Path,
    destination: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    created_parents: &mut std::collections::HashSet<PathBuf>,
) -> Vec<(PathBuf, PathBuf, bool)> {
    let mut selected: Vec<(String, bool)> = Vec::new();
    let container_path = fg_native::container_path(git_dir);
    if let Ok(indx) = RepoDocument::load_indx_section(&container_path) {
        let mut last_path: Option<&str> = None;
        for entry in indx.entries() {
            if last_path == Some(entry.path.as_str()) {
                continue;
            }
            last_path = Some(entry.path.as_str());
            let (include, in_scope) = should_materialize_path(projection, mode, &entry.path);
            if include {
                selected.push((entry.path.clone(), in_scope));
            }
        }
    }

    let mut plans = Vec::with_capacity(selected.len().min(PROJECTION_SCAN_LIMIT));
    for (rel_path, in_scope) in selected.into_iter().take(PROJECTION_SCAN_LIMIT) {
        let src_file = resolve_safe_worktree_path(work_root, &rel_path)
            .unwrap_or_else(|err| reject(CliTag::ERROR, err));
        let dst_file = resolve_safe_worktree_path(destination, &rel_path)
            .unwrap_or_else(|err| reject(CliTag::ERROR, err));
        if ensure_parent_dir(&dst_file, created_parents).is_ok() {
            plans.push((src_file, dst_file, in_scope));
        }
    }
    plans
}

/// Materializes actual files into the allocated worktree using CoW block reflink, Ghost Linking,
/// or scope-pruned Git ODB tree projection.
fn materialize_worktree_files(
    git_dir: &Path,
    destination: &Path,
    projection: &ScopeProjection,
    mode: WorktreeMode,
    target_commit_or_ref: Option<&str>,
    from_workspace: bool,
) -> usize {
    if mode == WorktreeMode::Virtual {
        return 0;
    }

    let mut created_parents: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    if !from_workspace {
        if let Some(target) = target_commit_or_ref {
            if let Some(count) = materialize_from_odb(
                git_dir,
                destination,
                projection,
                mode,
                target,
                &mut created_parents,
            ) {
                return count;
            }
        }
    }

    let work_root = super::repo_view::resolve_work_root(git_dir);
    if !work_root.exists() {
        return 0;
    }

    let plans = collect_workspace_plans(
        git_dir,
        &work_root,
        destination,
        projection,
        mode,
        &mut created_parents,
    );
    let workers = materialize_worker_count(plans.len());
    if workers <= 1 {
        return plans
            .iter()
            .filter(|(src, dst, in_scope)| clone_workspace_plan_item(src, dst, *in_scope))
            .count();
    }

    let chunk_size = plans.len().div_ceil(workers);
    let total = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for chunk in plans.chunks(chunk_size) {
            let total_ref = &total;
            scope.spawn(move || {
                let local_count = chunk
                    .iter()
                    .filter(|(src, dst, in_scope)| clone_workspace_plan_item(src, dst, *in_scope))
                    .count();
                total_ref.fetch_add(local_count, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    total.load(std::sync::atomic::Ordering::Relaxed)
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
        mode: WorktreeMode::Virtual,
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
            other if !other.starts_with('-') && options.target_commit.is_none() => {
                options.target_commit = Some(other.to_string());
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }

    options
}
