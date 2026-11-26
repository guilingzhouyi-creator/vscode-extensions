//! Module: taxis_cmd::checkout — Worktree Materialization & Branch Switching
//! File Path: src/bin/taxis_cmd/checkout.rs
//! Architecture Role: Full worktree checkout engine: parses target revisions and branch flags,
//!   validates worktree cleanliness, materializes tree payloads to disk, updates the staging
//!   index (`INDX` / `index.txi`), and synchronizes HEAD and branch references cleanly.
//! Dependencies & Triggers: Dispatched by `taxis checkout`.
//! Responsibilities: Worktree materialization, uncommitted change guard, staging index sync,
//!   and atomic reference updating.
//! Exit Semantics & Design Rationale:
//!   - Carries uncommitted changes across a switch when the path is identical in both trees and
//!     refuses only when the switch would overwrite them, matching Git; `--force` / `-f` overrides.
//!   - Atomically updates worktree files, staging index, and HEAD references.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-TOP-001`: DAG topology traversal guard

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::models::{safe_join, FileMode, IndexStage, Oid};
use fg_index::entry::{stat_from_metadata, EntryStat};
use fg_index::{DirtyCollision, DirtyCollisionKind, DirtyWorktreeGuard, IndexEntry};
use fg_storage::{MaterializeTargetKind, MaterializedBlobPool};
use fg_topology::DiskRefStore;
use fractal_git::constants::cli::CliTag;

pub(crate) use super::checkout_refs::update_references;
use super::checkout_refs::{
    print_checkout_verdict, sync_container_index_and_refs, write_references_with_hooks,
};
use super::common::{fail_io, fail_usage, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::status::collect_status;
use super::switch::{
    assert_switch_branch_target, execute_orphan_branch, resolve_previous_head_target,
    take_flag_value, validate_branch_fork,
};
use super::tree_view::{flatten_commit_tree, flatten_tree_for_diff, TreeEntry};

/// Parsed options for `taxis checkout` and `taxis switch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CheckoutOptions {
    pub(crate) target: String,
    pub(crate) new_branch: Option<String>,
    pub(crate) force_create: bool,
    pub(crate) detach: bool,
    pub(crate) orphan: Option<String>,
    pub(crate) force: bool,
    pub(crate) quiet: bool,
    pub(crate) is_switch: bool,
    pub(crate) was_reset: bool,
    pub(crate) cascade_slug: Option<String>,
    pub(crate) facade_type: Option<String>,
    pub(crate) bypass_branch_guard: bool,
    pub(crate) bypass_reason: Option<String>,
    pub(crate) auth_token: Option<String>,
}

/// Dispatches the `checkout` command: resolves targets, materializes worktrees, and updates HEAD.
pub fn handle_checkout(ctx: &CliContext) {
    if ctx.args.is_empty() {
        reject(
            CliTag::ERROR,
            "Expected branch, commit, or fractal ref to checkout.",
        );
    }

    // Check if path restoration mode: e.g. `checkout -- <paths>` or `checkout <tree-ish> -- <paths>`
    if let Some(dash_idx) = ctx.args.iter().position(|a| a == "--") {
        let paths: Vec<&str> = ctx.args[dash_idx + 1..]
            .iter()
            .map(|s| s.as_str())
            .collect();
        if !paths.is_empty() {
            let view = RepoView::open_or_exit(ctx);
            let tree_spec = if dash_idx > 0 && !ctx.args[dash_idx - 1].starts_with('-') {
                Some(ctx.args[dash_idx - 1].as_str())
            } else {
                None
            };
            handle_path_restore(&view, tree_spec, &paths);
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "engine": "taxis",
                    "ok": true,
                    "operation": "checkout-paths",
                    "tree": tree_spec,
                    "paths": paths,
                }));
            }
            return;
        }
    }

    let opts = parse_checkout_options(&ctx.args);
    execute_checkout_or_switch(ctx, opts);
}

/// Executes parsed `checkout` or `switch` options against the opened repository.
pub(crate) fn execute_checkout_or_switch(ctx: &CliContext, mut opts: CheckoutOptions) {
    let view = RepoView::open_or_exit(ctx);

    if opts.target == "-" || opts.target == "@{-1}" {
        resolve_previous_head_target(&view, &mut opts);
    }

    if let Some(slug) = opts.cascade_slug.clone() {
        super::repo_mode::assert_strict_mode_or_reject(view.git_dir(), "checkout --cascade");
        let floor = fg_gate::BranchGovernanceFloor::resolve(view.git_dir());
        let base_override = (opts.target != "HEAD").then_some(opts.target.as_str());
        let (_parent, child_short) = match super::fractal_context::derive_cascade_short_branch(
            view.git_dir(),
            base_override,
            &slug,
            opts.facade_type.as_deref(),
            &floor,
        ) {
            Ok(derived) => derived,
            Err(err) => reject(CliTag::VERIFY_FAIL, err),
        };
        opts.new_branch = Some(child_short);
    }

    if let Some(orphan_branch) = opts.orphan.clone() {
        let orphan_paths: Vec<String> = if opts.is_switch {
            view.head_commit()
                .ok()
                .flatten()
                .or_else(|| view.resolve("HEAD").ok())
                .and_then(|oid| flatten_commit_tree(&view, &oid).ok())
                .map(|files| files.into_keys().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        super::pipeline_hooks::dispatch_lifecycle_phase(
            view.git_dir(),
            view.work_root(),
            fg_core::models::HookPhase::PreCheckout,
            &orphan_branch,
            &orphan_paths,
            false,
        );
        execute_orphan_branch(&view, &opts, &orphan_branch);
        return;
    }

    if opts.is_switch && opts.new_branch.is_none() && !opts.detach {
        assert_switch_branch_target(&view, &opts.target);
    }

    let (target_commit, tree_oid) = match view.resolve_tree(&opts.target) {
        Ok(resolved) => resolved,
        Err(resolve_err) => {
            if let Some(ref new_b) = opts.new_branch {
                if opts.target == "HEAD" && view.effective_head_commit().ok().flatten().is_none() {
                    validate_branch_fork(&view, new_b, Some(&opts.target), &opts);
                    super::pipeline_hooks::dispatch_lifecycle_phase(
                        view.git_dir(),
                        view.work_root(),
                        fg_core::models::HookPhase::PreCheckout,
                        new_b,
                        &[],
                        false,
                    );
                    let sym_target = format!("refs/heads/{new_b}");
                    if let Err(err) =
                        DiskRefStore::new(view.git_dir()).update_head_symbolic(&sym_target)
                    {
                        fail_io("update HEAD reference", err);
                    }
                    if ctx.json_mode {
                        print_json(&serde_json::json!({
                            "engine": "taxis",
                            "ok": true,
                            "operation": if opts.is_switch { "switch" } else { "checkout" },
                            "branch": new_b,
                            "initial_empty": true,
                        }));
                        return;
                    }
                    if !opts.quiet {
                        eprintln!("Switched to a new branch '{new_b}'");
                    }
                    return;
                }
            }
            reject(CliTag::ERROR, resolve_err)
        }
    };

    let effective_branch = resolve_effective_branch(&view, &mut opts);

    let head_oid_opt = view
        .head_commit()
        .ok()
        .flatten()
        .or_else(|| view.resolve("HEAD").ok());

    let current_files = head_oid_opt
        .as_ref()
        .and_then(|head_oid| flatten_commit_tree(&view, head_oid).ok())
        .unwrap_or_default();

    let previous_head = head_oid_opt
        .as_ref()
        .map(|head_oid| head_oid.to_hex())
        .unwrap_or_else(|| "0".repeat(40));

    let mut new_files = BTreeMap::new();
    if let Err(diff_err) = flatten_tree_for_diff(&view, &tree_oid, "", &mut new_files) {
        reject(CliTag::ERROR, diff_err);
    }

    let carried = check_switch_conflicts(&view, &current_files, &new_files, opts.force);
    // Resolve the target tree before deleting anything: one hostile path must abort the switch
    // while the worktree still describes the old tree, not after the stale files are already
    // gone. remove_stale_files only guards the paths it deletes, so the target side is checked
    // here first.
    if let Err(detail) =
        preflight_worktree_paths(view.work_root(), new_files.keys().map(String::as_str))
    {
        reject(CliTag::ERROR, detail);
    }
    let mutated_paths: Vec<&str> = current_files
        .keys()
        .filter(|path| !new_files.contains_key(*path))
        .chain(new_files.keys().filter(|path| !carried.contains(*path)))
        .map(String::as_str)
        .collect();
    super::blackboard::assert_blackboard_paths_permitted(view.git_dir(), &mutated_paths);
    let hook_paths: Vec<String> = mutated_paths.iter().copied().map(str::to_owned).collect();
    let hook_ref = effective_branch.as_deref().unwrap_or(opts.target.as_str());
    super::pipeline_hooks::dispatch_lifecycle_phase(
        view.git_dir(),
        view.work_root(),
        fg_core::models::HookPhase::PreCheckout,
        hook_ref,
        &hook_paths,
        false,
    );
    remove_stale_files(view.work_root(), &current_files, &new_files);
    let existing_index = load_index_entries(view.git_dir());
    let index_entries = materialize_files_preserving(&view, &new_files, &carried, &existing_index);
    if super::workflow_state::has_native_container(view.git_dir()) {
        sync_container_index_and_refs(
            view.git_dir(),
            &index_entries,
            target_commit,
            effective_branch.as_deref(),
        );
    } else {
        write_references_with_hooks(
            view.git_dir(),
            view.work_root(),
            target_commit,
            effective_branch.as_deref(),
        );
        sync_container_index_and_refs(
            view.git_dir(),
            &index_entries,
            target_commit,
            effective_branch.as_deref(),
        );
    }

    let _ = previous_head;
    let target_subject = view
        .object(&target_commit)
        .ok()
        .and_then(|object| commit_subject(&object.payload));
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": if opts.is_switch { "switch" } else { "checkout" },
            "branch": effective_branch,
            "commit_oid": target_commit.to_hex(),
            "subject": target_subject,
        }));
        return;
    }
    if !opts.quiet {
        print_checkout_verdict(
            &opts,
            target_commit,
            effective_branch.as_deref(),
            target_subject.as_deref(),
        );
    }
}

/// Extracts the subject line Git names in its detached-HEAD report.
///
/// The header block ends at the first blank line; the subject is the first non-empty line of what
/// follows. A commit message in a non-UTF-8 encoding is decoded lossily because this string is only
/// ever shown to a human, never compared as data.
fn commit_subject(payload: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(payload);
    let body = text
        .split_once("\n\n")
        .map_or(text.as_ref(), |(_, body)| body);
    let subject = body.lines().next().unwrap_or("").trim();
    if subject.is_empty() {
        None
    } else {
        Some(subject.to_string())
    }
}

/// Parses command-line arguments into structured checkout options.
pub(super) fn parse_checkout_options(args: &[String]) -> CheckoutOptions {
    let mut new_branch: Option<&str> = None;
    let mut orphan: Option<&str> = None;
    let mut cascade_slug: Option<&str> = None;
    let mut facade_type: Option<&str> = None;
    let mut bypass_branch_guard = false;
    let mut bypass_reason: Option<&str> = None;
    let mut auth_token: Option<&str> = None;
    let mut force_create = false;
    let mut detach = false;
    let mut force = false;
    let mut quiet = false;
    let mut target: Option<&str> = None;
    let mut cursor = 0;

    while cursor < args.len() {
        let arg = args[cursor].as_str();
        match arg {
            "-f" | "--force" => {
                force = true;
                cursor += 1;
            }
            "-q" | "--quiet" => {
                quiet = true;
                cursor += 1;
            }
            "-d" | "--detach" => {
                detach = true;
                cursor += 1;
            }
            "--bypass-branch-guard" => {
                bypass_branch_guard = true;
                cursor += 1;
            }
            "--track" | "--no-track" | "-l" | "--guess" | "--no-guess" => {
                cursor += 1;
            }
            "--cascade" => {
                cascade_slug = Some(take_flag_value(args, &mut cursor, arg));
            }
            "--facade" => {
                facade_type = Some(take_flag_value(args, &mut cursor, arg));
            }
            "--bypass-reason" | "--reason" => {
                bypass_reason = Some(take_flag_value(args, &mut cursor, arg));
            }
            "--token" => {
                auth_token = Some(take_flag_value(args, &mut cursor, arg));
            }
            _ if arg.starts_with("--token=") => {
                auth_token = Some(&arg["--token=".len()..]);
                cursor += 1;
            }
            "-b" => {
                new_branch = Some(take_flag_value(args, &mut cursor, arg));
            }
            "-B" => {
                new_branch = Some(take_flag_value(args, &mut cursor, arg));
                force_create = true;
            }
            "--orphan" => {
                orphan = Some(take_flag_value(args, &mut cursor, arg));
            }
            "--" => {
                cursor += 1;
            }
            _ if arg.starts_with("--cascade=") => {
                cascade_slug = Some(&arg["--cascade=".len()..]);
                cursor += 1;
            }
            _ if arg.starts_with("--facade=") => {
                facade_type = Some(&arg["--facade=".len()..]);
                cursor += 1;
            }
            _ if arg.starts_with('-') && arg != "-" => {
                fail_usage(format!("unknown option `{arg}` for `checkout`"));
            }
            _ => {
                if target.is_none() {
                    target = Some(arg);
                }
                cursor += 1;
            }
        }
    }

    CheckoutOptions {
        target: target.unwrap_or("HEAD").to_string(),
        new_branch: new_branch.map(str::to_string),
        force_create,
        detach,
        orphan: orphan.map(str::to_string),
        force,
        quiet,
        is_switch: false,
        was_reset: false,
        cascade_slug: cascade_slug.map(str::to_owned),
        facade_type: facade_type.map(str::to_owned),
        bypass_branch_guard,
        bypass_reason: bypass_reason.map(str::to_owned),
        auth_token: auth_token.map(str::to_owned),
    }
}

/// Refuses a switch that would overwrite local work, returning the paths left untouched.
///
/// Git carries uncommitted changes across a branch switch whenever a path is identical in both
/// trees and refuses only when the switch would replace the edit. Rejecting on any dirty path
/// forced `--force` for edits that do not intersect the switch at all, and losing them is exactly
/// what the guard exists to prevent.
pub(crate) fn check_switch_conflicts(
    view: &RepoView,
    current_files: &BTreeMap<String, TreeEntry>,
    new_files: &BTreeMap<String, TreeEntry>,
    force: bool,
) -> BTreeSet<String> {
    if force {
        // `--force` discards all local worktree and staged index modifications, so no entry
        // may be carried over across the target tree materialization.
        return BTreeSet::new();
    }
    let changed: BTreeSet<String> = current_files
        .iter()
        .filter_map(|(path, head)| match new_files.get(path) {
            Some(target) if same_tree_entry(head, target) => None,
            _ => Some(path.clone()),
        })
        .chain(
            new_files
                .keys()
                .filter(|path| !current_files.contains_key(*path))
                .cloned(),
        )
        .collect();
    let status = collect_status(view).unwrap_or_default();
    let mut collisions = Vec::new();
    for entry in &status {
        if entry.is_untracked() && new_files.contains_key(&entry.path) {
            collisions.push(DirtyCollision::new(
                entry.path.as_str(),
                DirtyCollisionKind::UntrackedOverwritten,
            ));
        } else if !entry.is_untracked() && changed.contains(&entry.path) {
            collisions.push(DirtyCollision::new(
                entry.path.as_str(),
                DirtyCollisionKind::UnstagedModified,
            ));
        }
    }
    if !collisions.is_empty() {
        let msg = DirtyWorktreeGuard::format_rejection(&collisions, "checkout");
        reject(CliTag::ERROR, msg);
    }
    new_files
        .keys()
        .filter(|path| {
            current_files
                .get(*path)
                .is_some_and(|head| same_tree_entry(head, &new_files[*path]))
        })
        .cloned()
        .collect()
}

/// Reports whether two tree entries record the same payload and file kind.
fn same_tree_entry(left: &TreeEntry, right: &TreeEntry) -> bool {
    left.oid == right.oid && left.mode == right.mode
}

/// Loads the normal-stage index entries keyed by path, tolerating a missing or unreadable index.
pub(crate) fn load_index_entries(git_dir: &Path) -> BTreeMap<String, IndexEntry> {
    super::native_index::StagingIndex::load(git_dir)
        .ok()
        .flatten()
        .map(|index| {
            index
                .entries()
                .iter()
                .filter(|entry| entry.stage == IndexStage::Normal)
                .map(|entry| (entry.path.clone(), entry.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Asserts that no unstaged or staged changes exist before operation proceeds unless force is set.
pub(crate) fn assert_worktree_cleanliness_for(view: &RepoView, force: bool, op: &str) {
    if force {
        return;
    }
    if let Ok(status) = collect_status(view) {
        let mut collisions = Vec::new();
        for s in &status {
            if s.is_staged() {
                collisions.push(DirtyCollision::new(
                    s.path.as_str(),
                    DirtyCollisionKind::StagedModified,
                ));
            } else if s.is_unstaged() {
                collisions.push(DirtyCollision::new(
                    s.path.as_str(),
                    DirtyCollisionKind::UnstagedModified,
                ));
            }
        }
        if !collisions.is_empty() {
            let msg = DirtyWorktreeGuard::format_rejection(&collisions, op);
            reject(CliTag::ERROR, msg);
        }
    }
}

pub(crate) fn assert_worktree_cleanliness(view: &RepoView, force: bool) {
    assert_worktree_cleanliness_for(view, force, "checkout");
}

/// Determines the effective branch name (if switching to a branch).
fn resolve_effective_branch(view: &RepoView, opts: &mut CheckoutOptions) -> Option<String> {
    if opts.detach {
        return None;
    }

    if let Some(ref new_b) = opts.new_branch {
        validate_branch_fork(view, new_b, Some(&opts.target), opts);
        let exists = view
            .branches()
            .is_ok_and(|b| b.iter().any(|(name, _)| name == new_b));
        if exists {
            if !opts.force_create {
                reject(
                    CliTag::ERROR,
                    format!("fatal: a branch named '{new_b}' already exists"),
                );
            }
            opts.was_reset = true;
        }
        return Some(new_b.clone());
    }

    if view
        .branches()
        .is_ok_and(|b| b.iter().any(|(name, _)| name == &opts.target))
    {
        return Some(opts.target.clone());
    }

    None
}

/// Resolves a repository-relative tree path under the worktree root through the shared path jail.
///
/// A tree imported from an untrusted source can name `..`, an absolute path, a drive letter, or a
/// Windows device node. Joining such a spelling would place the write or deletion outside the
/// worktree, so every materialization and reclamation path goes through [`safe_join`] first. The
/// caller receives a `[PATH_ESCAPE]` rejection instead of a skipped entry: skipping would leave the
/// index and the worktree describing two different trees without telling anyone.
pub(crate) fn plan_worktree_path(work_root: &Path, rel: &str) -> Result<PathBuf, String> {
    safe_join(work_root, rel).map_err(|err| format!("[PATH_ESCAPE] {err}"))
}

/// Checks every path a command is about to act on before it mutates the worktree or index.
///
/// A reset rewrites the whole worktree, so one invalid path discovered late would leave the
/// repository half-switched. Callers run this first and turn the reported escape into a rejection
/// while nothing has been touched yet.
pub(crate) fn preflight_worktree_paths<'a>(
    work_root: &Path,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    for path in paths {
        plan_worktree_path(work_root, path)?;
    }
    Ok(())
}

/// Removes worktree files and empty parent directories that are absent in the target tree.
pub(crate) fn remove_stale_files(
    work_root: &Path,
    current_files: &BTreeMap<String, TreeEntry>,
    new_files: &BTreeMap<String, TreeEntry>,
) {
    // Resolve every stale entry before deleting the first one: a rejection half-way through the
    // loop would leave a partially cleaned worktree and an error the caller cannot undo.
    let stale_paths: Vec<PathBuf> = current_files
        .keys()
        .filter(|old_path| !new_files.contains_key(*old_path))
        .map(|old_path| match plan_worktree_path(work_root, old_path) {
            Ok(full_path) => full_path,
            Err(detail) => reject(CliTag::ERROR, detail),
        })
        .collect();

    for full_path in stale_paths {
        if full_path.is_file() || full_path.is_symlink() {
            let _ = fs::remove_file(&full_path);
        }
        // Reuse the jailed path for the empty-parent walk: joining `old_path` again here would
        // reintroduce exactly the unchecked spelling the planner rejected.
        let mut cursor = full_path.parent();
        while let Some(parent) = cursor {
            if parent == work_root || !parent.starts_with(work_root) {
                break;
            }
            if fs::remove_dir(parent).is_err() {
                break;
            }
            cursor = parent.parent();
        }
    }
}

/// Materializes files into the worktree directory and computes fresh index entries.
pub(crate) fn materialize_files(
    view: &RepoView,
    new_files: &BTreeMap<String, TreeEntry>,
) -> Vec<IndexEntry> {
    materialize_files_preserving(view, new_files, &BTreeSet::new(), &BTreeMap::new())
}

/// Materializes files while leaving carried paths and their recorded index entries untouched.
pub(crate) fn materialize_files_preserving(
    view: &RepoView,
    new_files: &BTreeMap<String, TreeEntry>,
    carried: &BTreeSet<String>,
    existing_index: &BTreeMap<String, IndexEntry>,
) -> Vec<IndexEntry> {
    // Resolve every entry before writing the first byte: with an invalid path anywhere in the
    // tree, rejecting up front leaves the worktree exactly as it was instead of half-materialized.
    let planned_paths: Vec<(&String, &TreeEntry, PathBuf)> = new_files
        .iter()
        .map(
            |(path, tree_entry)| match plan_worktree_path(view.work_root(), path) {
                Ok(full_path) => (path, tree_entry, full_path),
                Err(detail) => reject(CliTag::ERROR, detail),
            },
        )
        .collect();

    let mut index_entries = Vec::with_capacity(new_files.len());
    let pool = super::worktree_projection::open_materialized_pool_for_repo(view.git_dir());
    let same_vol = pool.is_same_volume_as(view.work_root());
    let mut populated = Vec::new();

    for (path, tree_entry, full_path) in planned_paths {
        if carried.contains(path) && full_path.exists() && !full_path.is_symlink() {
            // The path is identical in both trees, so the switch has no reason to touch it. Reuse
            // the recorded entry when there is one, because a staged edit lives in the index and
            // rewriting the file would discard the worktree side of it.
            match existing_index.get(path) {
                Some(existing) => index_entries.push(existing.clone()),
                None => index_entries.push(describe_worktree_file(&full_path, path, tree_entry)),
            }
            continue;
        }
        if let Some(parent) = full_path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                remove_blocking_parent_files(view.work_root(), parent);
                if let Err(retry_err) = fs::create_dir_all(parent) {
                    fail_checkout_create_dir(parent, retry_err);
                }
                let _ = err;
            }
        }
        if full_path.is_symlink() {
            let _ = fs::remove_file(&full_path);
        } else if full_path.is_dir() {
            let _ = fs::remove_dir_all(&full_path);
        }

        materialize_single_checkout_file(
            view,
            (&pool, same_vol),
            &tree_entry.oid,
            &full_path,
            &mut populated,
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if tree_entry.mode == FileMode::ExecutableFile {
                let _ = fs::set_permissions(&full_path, fs::Permissions::from_mode(0o755));
            }
        }

        let stat = worktree_stat(&full_path, 0);

        index_entries.push(IndexEntry {
            path: path.clone(),
            mode: tree_entry.mode,
            oid: tree_entry.oid,
            stage: IndexStage::Normal,
            size: stat.size,
            mtime_seconds: stat.mtime_seconds,
            mtime_nanos: stat.mtime_nanos,
            ctime_seconds: stat.ctime_seconds,
            ctime_nanos: stat.ctime_nanos,
            dev: stat.dev,
            ino: stat.ino,
            assume_valid: false,
            skip_worktree: false,
            intent_to_add: false,
        });
    }

    let _ = pool.commit_ring_batch(&populated);
    let _ = FileMode::RegularFile;
    index_entries
}

fn materialize_single_checkout_file(
    view: &RepoView,
    pool_ctx: (&MaterializedBlobPool, bool),
    oid: &Oid,
    full_path: &Path,
    populated: &mut Vec<(Oid, u64)>,
) {
    let (pool, same_vol) = pool_ctx;
    if pool
        .materialize_if_present_on_volume(
            oid,
            full_path,
            MaterializeTargetKind::WritableInScope,
            same_vol,
        )
        .is_some()
    {
        return;
    }
    let payload = match view.blob_payload(oid) {
        Ok(bytes) => bytes,
        Err(err) => reject_checkout_blob(oid, &err),
    };
    match pool.populate_and_materialize(
        oid,
        &payload,
        full_path,
        MaterializeTargetKind::WritableInScope,
    ) {
        Ok((_, true)) => populated.push((*oid, payload.len() as u64)),
        Ok((_, false)) => {}
        Err(err) => fail_checkout_write(full_path, err),
    }
}

/// Removes blocking non-directory entries along ancestor paths strictly inside `work_root`.
fn remove_blocking_parent_files(work_root: &Path, parent: &Path) {
    let mut cursor = Some(parent);
    while let Some(dir) = cursor {
        if dir == work_root || !dir.starts_with(work_root) {
            break;
        }
        if dir.is_file() || dir.is_symlink() {
            let _ = fs::remove_file(dir);
        }
        cursor = dir.parent();
    }
}

/// Records the stat cache of a carried file whose index entry was never written.
fn describe_worktree_file(full_path: &Path, path: &str, tree_entry: &TreeEntry) -> IndexEntry {
    let stat = worktree_stat(full_path, 0);
    IndexEntry {
        path: path.to_string(),
        mode: tree_entry.mode,
        oid: tree_entry.oid,
        stage: IndexStage::Normal,
        size: stat.size,
        mtime_seconds: stat.mtime_seconds,
        mtime_nanos: stat.mtime_nanos,
        ctime_seconds: stat.ctime_seconds,
        ctime_nanos: stat.ctime_nanos,
        dev: stat.dev,
        ino: stat.ino,
        assume_valid: false,
        skip_worktree: false,
        intent_to_add: false,
    }
}

/// Reads the full 64-bit stat cache snapshot for a worktree file, falling back to `fallback_size`.
pub(crate) fn worktree_stat(full_path: &Path, fallback_size: u64) -> EntryStat {
    let Ok(meta) = fs::symlink_metadata(full_path) else {
        return EntryStat {
            size: fallback_size,
            ..EntryStat::default()
        };
    };
    stat_from_metadata(&meta)
}

/// Converts `IndexEntry` slice into a native `IndxSection` in memory without re-reading disk.
pub(crate) fn build_native_index_section(entries: &[IndexEntry]) -> fg_native::IndxSection {
    super::native_index::StagingIndex::to_native_section(entries).unwrap_or_default()
}

/// Atomically persists staged entries into the native container `INDX` section (or linked `index.txi`).
pub(crate) fn save_staging_index(git_dir: &Path, entries: &[IndexEntry]) {
    if let Err(err) = super::native_index::StagingIndex::save_atomic(git_dir, entries) {
        fail_io(
            format!("write staging index in '{}'", git_dir.display()),
            err,
        );
    }
}

/// Restores paths in the working tree from the specified tree or the index.
fn handle_path_restore(view: &RepoView, tree_spec: Option<&str>, paths: &[&str]) {
    let source_files: BTreeMap<String, TreeEntry> = if let Some(spec) = tree_spec {
        let (_, tree_oid) = match view.resolve_tree(spec) {
            Ok(resolved) => resolved,
            Err(err) => reject(CliTag::ERROR, err),
        };
        let mut files = BTreeMap::new();
        if let Err(err) = flatten_tree_for_diff(view, &tree_oid, "", &mut files) {
            reject(CliTag::ERROR, err);
        }
        files
    } else {
        BTreeMap::new()
    };

    let index = load_index_entries(view.git_dir());
    super::blackboard::assert_blackboard_paths_permitted(view.git_dir(), paths);
    let hook_paths: Vec<String> = paths.iter().copied().map(str::to_owned).collect();
    let hook_ref = tree_spec.unwrap_or("INDEX");
    super::pipeline_hooks::dispatch_lifecycle_phase(
        view.git_dir(),
        view.work_root(),
        fg_core::models::HookPhase::PreCheckout,
        hook_ref,
        &hook_paths,
        false,
    );

    for path in paths {
        let oid = if tree_spec.is_some() {
            match source_files.get(*path) {
                Some(entry) => entry.oid,
                None => reject_missing_checkout_pathspec(path),
            }
        } else {
            match index.get(*path) {
                Some(entry) => entry.oid,
                None => reject_missing_checkout_pathspec(path),
            }
        };

        let bytes = match view.blob_payload(&oid) {
            Ok(b) => b,
            Err(err) => reject(CliTag::ERROR, format!("read blob: {err}")),
        };

        let full_path = match plan_worktree_path(view.work_root(), path) {
            Ok(fp) => fp,
            Err(err) => reject(CliTag::ERROR, err),
        };

        if let Some(parent) = full_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        if let Err(write_err) = std::fs::write(&full_path, &bytes) {
            reject(CliTag::ERROR, format!("write file '{path}': {write_err}"));
        }
    }
}

#[cold]
fn fail_checkout_create_dir(parent: &Path, err: std::io::Error) -> ! {
    fail_io(format!("create directory '{}'", parent.display()), err);
}

#[cold]
fn reject_checkout_blob(oid: &Oid, err: &dyn std::fmt::Display) -> ! {
    reject(CliTag::ERROR, format!("read blob {}: {err}", oid.to_hex()));
}

#[cold]
fn fail_checkout_write(full_path: &Path, err: std::io::Error) -> ! {
    fail_io(format!("write file '{}'", full_path.display()), err);
}

#[cold]
fn reject_missing_checkout_pathspec(path: &str) -> ! {
    reject(
        CliTag::ERROR,
        format!("error: pathspec '{path}' did not match any file(s) known to git"),
    );
}
