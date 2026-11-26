//! Module: taxis_cmd::merge — Native 'merge' Command Dispatcher
//! File Path: src/bin/taxis_cmd/merge.rs
//! Architecture Role: Full native three-way branch merge operator: DAG lowest-common-ancestor
//!   (LCA) resolution, fast-forward detection, merge-ort 3-way tree reconciliation,
//!   2-parent merge commit creation, conflict marker rendering, and multi-stage staging index.
//! Dependencies & Triggers: Dispatched by `taxis merge`.
//! Responsibilities: Resolve LCA merge base, fast-forward or 3-way reconcile trees, synthesize
//!   clean merge commits or record conflict slots in staging index, and persist to OperationGraph.
//! Exit Semantics & Design Rationale:
//!   - Fast-forwards avoid unnecessary merge commits by default, matching Git convention.
//!   - Criss-cross and multi-parent branch points use DagWalker's CCD v2 LCA algorithm.
//!   - Unresolved conflicts write standard conflict markers and stages 1/2/3 without silent loss.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-ALG-001`: Algorithmic three-way tree equivalence guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use super::common::fail_fatal;
use std::collections::{BTreeMap, BTreeSet};

use fg_algorithms::merge::{
    evaluate_lww_eligibility, select_lww_winner, BlockThreeWayMerge, ConflictEntry, LwwDecision,
    LwwRuleSet, TextThreeWayMerge, ThreeWayMerge, ThreeWayMergeResult,
};
use fg_core::constants::git::OBJ_BLOB;
use fg_core::models::{
    ConflictPresentationMode, EnforcementTier, FileArtifactKind, FileMode, FileTaxonomyPolicy,
    GitSignature, ObjectKind, Oid,
};
use fg_core::traits::OdbStore;
use fg_gate::audit_engine::rule_registry::is_test_or_fixture_path;
use fg_gate::audit_engine::{scan_content_secrets, scan_destructive_taint};
use fg_gate::{BranchGovernanceFloor, BranchGuard, ConflictGuard, PolicyFloor};
use fg_index::InMemoryIndexTree;
use fg_object::GitCommit;
use fg_storage::commit_materializer::{persist_commit_object, persist_index_tree};
use fg_storage::LooseOdb;
use fg_topology::DiskBlackboardStore;
use fractal_git::constants::cli::CliTag;

use super::checkout::{
    assert_worktree_cleanliness_for, load_index_entries, materialize_files,
    materialize_files_preserving, preflight_worktree_paths, remove_stale_files, save_staging_index,
    update_references,
};
use super::checkout_refs::compat_cell_ref_for_branch;
use super::common::{fail_io, find_arg_value, print_json, reject, CliContext};
use super::container_transaction::{
    apply_checkout_in_txn, record_op_in_txn, run_container_txn, sync_linked_checkout_state,
    CheckoutPatch,
};
use super::merge_finish::{
    finish_conflicted_merge, record_merge_operation, ConflictedMergeContext,
};
use super::merge_lineage::{
    maybe_reclaim_merged_source, record_merge_lineage, MergeLineageContext,
};
use super::repo_view::RepoView;
use super::repo_view_locate::is_linked_worktree;
use super::tree_view::{flatten_commit_tree, flatten_tree_for_diff, TreeEntry};
use super::workflow_state::{
    clear_merge_and_transplant_wkfl, clear_merge_state, has_merge_in_progress,
    has_native_container, mutate_wkfl_section, persist_index_and_wkfl,
};

/// Options for `taxis merge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MergeOptions {
    pub(super) target: String,
    no_ff: bool,
    ff_only: bool,
    abort: bool,
    reclaim: bool,
    message: Option<String>,
    conflict_mode: Option<ConflictPresentationMode>,
}

/// Dispatches the `merge` command.
pub fn handle_merge(ctx: &CliContext) {
    let opts = parse_merge_options(&ctx.args);
    let view = RepoView::open_or_exit(ctx);

    if opts.abort {
        handle_merge_abort(&view);
        return;
    }

    if opts.target.is_empty() {
        reject(
            CliTag::ERROR,
            "merge expects a branch or commit to merge in",
        );
    }

    assert_worktree_cleanliness_for(&view, false, "merge");

    let theirs_commit = match view.resolve(&opts.target) {
        Ok(oid) => oid,
        Err(resolve_err) => reject(
            CliTag::ERROR,
            format!(
                "could not resolve revision '{}': {resolve_err}",
                opts.target
            ),
        ),
    };

    let ours_commit = match view.effective_head_commit() {
        Ok(Some((_, oid))) => oid,
        _ => reject(CliTag::ERROR, "HEAD has no commit; cannot merge"),
    };

    let effective_branch = view
        .head_branch()
        .ok()
        .flatten()
        .map(|(branch_name, _)| branch_name);

    let floor = BranchGovernanceFloor::resolve(view.git_dir());
    let dest_label = effective_branch.as_deref().unwrap_or("HEAD");
    let token_arg = find_arg_value(&ctx.args, &["--token"]);
    let human_authorized =
        fg_gate::authority::verify_human_authority(view.git_dir(), token_arg).is_ok();
    match BranchGuard::check_merge_or_rebase(&floor, &opts.target, dest_label, false) {
        Ok(warnings) => {
            for warning in warnings {
                eprintln!("[ADVISORY] {warning}");
            }
        }
        Err(breach) => reject(
            CliTag::VERIFY_FAIL,
            format!("Merge rejected by BranchGuard (FGT-TOP-001): {breach}"),
        ),
    }
    let dest_sym = view.head_symbolic_ref().ok().flatten();
    let dest_ref_name = dest_sym.as_deref().unwrap_or(dest_label);
    if let Err(breach) =
        BranchGuard::check_ref_mutation(&floor, dest_ref_name, false, human_authorized)
    {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("Merge rejected by BranchGuard (FGT-TOP-001): {breach}"),
        );
    }

    if ours_commit == theirs_commit {
        if opts.reclaim {
            maybe_reclaim_merged_source(
                &view,
                &MergeLineageContext {
                    source_raw: &opts.target,
                    dest_branch: effective_branch.as_deref(),
                    merged_commit: theirs_commit,
                },
            );
        }
        if ctx.json_mode {
            print_json(&serde_json::json!({
                "engine": "taxis",
                "operation": "merge",
                "status": "already_up_to_date"
            }));
        } else {
            println!("Already up to date.");
        }
        return;
    }

    // Ancestry is answered from a materialised corrected-date index rather than by feeding raw
    // committer timestamps into the cutoff search: identical timestamps (two commits in the same
    // second) and backwards clocks both make a raw timestamp veto a true ancestor.
    let ccd_index = match super::commit_walk::build_ccd_index(&view, &[ours_commit, theirs_commit])
    {
        Ok(index) => index,
        Err(err) => fail_fatal(format!("build corrected-date index: {err}")),
    };
    let bases = ccd_index.merge_bases(&ours_commit, &theirs_commit);
    // The base set decides everything downstream: empty means unrelated histories, containing
    // `theirs` means nothing to do, containing `ours` means a fast-forward is possible. Recording it
    // once explains the branch taken without logging from inside each branch.
    fg_core::diag_debug!(
        "merge",
        "merge bases={} target={} no_ff={} ff_only={}",
        bases.len(),
        opts.target,
        opts.no_ff,
        opts.ff_only
    );
    if bases.is_empty() {
        reject(
            CliTag::ERROR,
            format!(
                "fatal: refusing to merge unrelated histories between ours and '{}'",
                opts.target
            ),
        );
    }

    // Check if theirs is already an ancestor of ours
    if bases.contains(&theirs_commit) {
        if ctx.json_mode {
            print_json(&serde_json::json!({
                "engine": "taxis",
                "operation": "merge",
                "status": "already_up_to_date"
            }));
        } else {
            println!("Already up to date.");
        }
        return;
    }

    // Check Fast-Forward (ours is an ancestor of theirs)
    if bases.contains(&ours_commit) && !opts.no_ff {
        fg_core::diag_info!(
            "merge",
            "fast-forward {} -> {}",
            ours_commit.to_hex(),
            theirs_commit.to_hex()
        );
        execute_fast_forward(
            &view,
            &opts,
            (ours_commit, theirs_commit, false),
            effective_branch.as_deref(),
            ctx,
        );
        return;
    }

    if opts.ff_only {
        reject(
            CliTag::ERROR,
            "fatal: Not possible to fast-forward, aborting (--ff-only specified).",
        );
    }

    // Perform True 3-Way Merge
    execute_three_way_merge(
        &view,
        &opts,
        bases[0],
        ours_commit,
        theirs_commit,
        effective_branch.as_deref(),
        ctx,
    );
}

/// Parses CLI flags into structured merge options.
fn parse_merge_options(args: &[String]) -> MergeOptions {
    let mut target = String::new();
    let mut no_ff = false;
    let mut ff_only = false;
    let mut abort = false;
    let mut reclaim = false;
    let mut message = None;
    let mut conflict_mode = None;

    let mut cursor = 0;
    while cursor < args.len() {
        let arg = &args[cursor];
        match arg.as_str() {
            "--no-ff" => no_ff = true,
            "--ff-only" => ff_only = true,
            "--abort" => abort = true,
            "--reclaim" => reclaim = true,
            "--conflict-mode" | "--conflict.mode" | "--conflict-style" | "--conflictstyle"
                if cursor + 1 < args.len() =>
            {
                let text = &args[cursor + 1];
                let mode = match text.as_str() {
                    "merge" => Some(ConflictPresentationMode::GitCompat),
                    "diff3" | "zdiff3" => Some(ConflictPresentationMode::Diff3),
                    _ => ConflictPresentationMode::parse_str(text),
                };
                if let Some(parsed) = mode {
                    conflict_mode = Some(parsed);
                }
                cursor += 1;
            }
            "-m" if cursor + 1 < args.len() => {
                message = Some(args[cursor + 1].clone());
                cursor += 1;
            }
            other if !other.starts_with('-') && target.is_empty() => {
                set_merge_target(&mut target, other);
            }
            _ => {}
        }
        cursor += 1;
    }

    MergeOptions {
        target,
        no_ff,
        ff_only,
        abort,
        reclaim,
        message,
        conflict_mode,
    }
}

fn set_merge_target(target: &mut String, other: &str) {
    target.clear();
    target.push_str(other);
}

/// Aborts a merge in progress, restoring worktree and index to HEAD.
fn handle_merge_abort(view: &RepoView) {
    if !has_merge_in_progress(view.git_dir()) {
        reject(
            CliTag::ERROR,
            "fatal: There is no merge to abort (MERGE_HEAD missing).",
        );
    }

    let current_files = match view.effective_head_commit() {
        Ok(Some((_, head_commit))) => match flatten_commit_tree(view, &head_commit) {
            Ok(files) => files,
            Err(err) => reject(
                CliTag::ERROR,
                format!(
                    "cannot read HEAD tree {} during merge --abort: {err}",
                    head_commit.to_hex()
                ),
            ),
        },
        Ok(None) => BTreeMap::new(),
        Err(err) => reject(
            CliTag::ERROR,
            format!("cannot resolve HEAD during merge --abort: {err}"),
        ),
    };

    let index_entries =
        (!current_files.is_empty()).then(|| materialize_files(view, &current_files));
    if has_native_container(view.git_dir()) {
        if let Err(err) = persist_index_and_wkfl(view.git_dir(), index_entries.as_deref(), |wkfl| {
            wkfl.clear_merge();
            true
        }) {
            fail_io("abort merge container transaction", err);
        }
    } else {
        clear_merge_state(view.git_dir(), true);
        if let Some(ref entries) = index_entries {
            save_staging_index(view.git_dir(), entries);
        }
    }

    println!("Merge aborted.");
}

/// Asserts in one batch that none of the modified/added/deleted merge files collide with active
/// blackboard leases, and returns `(carried, changed_paths)`.
fn compute_carried_and_check_blackboard(
    git_dir: &std::path::Path,
    current_files: &BTreeMap<String, TreeEntry>,
    new_files: &BTreeMap<String, TreeEntry>,
) -> BTreeSet<String> {
    let mut carried = BTreeSet::new();
    let mut changed_paths: Vec<&str> = Vec::new();
    for (path, next_entry) in new_files {
        match current_files.get(path) {
            Some(prev) if prev.oid == next_entry.oid && prev.mode == next_entry.mode => {
                carried.insert(path.clone());
            }
            _ => changed_paths.push(path.as_str()),
        }
    }
    for old_path in current_files.keys() {
        if !new_files.contains_key(old_path) {
            changed_paths.push(old_path.as_str());
        }
    }

    if changed_paths.is_empty() {
        return carried;
    }

    let store = DiskBlackboardStore::new(git_dir);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let agent = std::env::var("TAXIS_AGENT_ID").ok();
    let cell = std::env::var("TAXIS_CELL_ID").ok();
    match store.check_paths(&changed_paths, agent.as_deref(), cell.as_deref(), now_ms) {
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
        Ok(None) => carried,
        Err(bb_err) => reject(
            CliTag::VERIFY_FAIL,
            format!("Blackboard lease store error: {bb_err}"),
        ),
    }
}

/// Executes a fast-forward merge by directly pointing HEAD at the target commit.
fn execute_fast_forward(
    view: &RepoView,
    opts: &MergeOptions,
    ff_target: (Oid, Oid, bool),
    branch_name: Option<&str>,
    ctx: &CliContext,
) {
    let (ours_commit, theirs_commit, pre_merge_dispatched) = ff_target;
    let (_, theirs_tree) = match view.resolve_tree(&theirs_commit.to_hex()) {
        Ok(resolved) => resolved,
        Err(err) => reject(CliTag::ERROR, err),
    };

    let current_files = match view.effective_head_commit() {
        Ok(Some((_, oid))) => match flatten_commit_tree(view, &oid) {
            Ok(files) => files,
            Err(err) => reject(
                CliTag::ERROR,
                format!("cannot read current HEAD tree {}: {err}", oid.to_hex()),
            ),
        },
        Ok(None) => BTreeMap::new(),
        Err(err) => reject(CliTag::ERROR, format!("cannot resolve HEAD commit: {err}")),
    };

    let mut new_files = BTreeMap::new();
    if let Err(diff_err) = flatten_tree_for_diff(view, &theirs_tree, "", &mut new_files) {
        reject(CliTag::ERROR, diff_err);
    }

    let ff_changed_paths = collect_tree_changed_paths(&current_files, &new_files);
    let hook_ref = branch_name.unwrap_or("HEAD");
    if !pre_merge_dispatched {
        super::pipeline_hooks::dispatch_lifecycle_phase(
            view.git_dir(),
            view.work_root(),
            fg_core::models::HookPhase::PreMerge,
            hook_ref,
            &ff_changed_paths,
            false,
        );
    }

    let is_normal_mode = super::repo_mode::resolve_repo_mode(view.git_dir())
        .is_some_and(fg_core::models::RepoMode::is_normal);
    let ff_floor = PolicyFloor::resolve(view.git_dir());
    if !is_normal_mode {
        if let Err(health_err) = ff_floor.assert_healthy() {
            reject(CliTag::VERIFY_FAIL, health_err.to_string());
        }
        if fg_gate::policy_floor::preset_for_tier(ff_floor.tier).enforcement_tier()
            == EnforcementTier::Strict
        {
            let merged_oids: BTreeMap<String, Oid> = new_files
                .iter()
                .map(|(path, entry)| (path.clone(), entry.oid))
                .collect();
            if let Err(reason) = verify_clean_merge_blobs(view, &current_files, &merged_oids) {
                reject(CliTag::VERIFY_FAIL, reason);
            }
        }
    }

    let carried = compute_carried_and_check_blackboard(view.git_dir(), &current_files, &new_files);
    if let Err(detail) =
        preflight_worktree_paths(view.work_root(), new_files.keys().map(String::as_str))
    {
        reject(CliTag::ERROR, detail);
    }
    remove_stale_files(view.work_root(), &current_files, &new_files);
    let existing_index = load_index_entries(view.git_dir());
    let index_entries = materialize_files_preserving(view, &new_files, &carried, &existing_index);
    if has_native_container(view.git_dir()) {
        let is_linked = is_linked_worktree(view.git_dir());
        let compat_cell = branch_name.and_then(|b| compat_cell_ref_for_branch(view.git_dir(), b));
        let checkout_patch = CheckoutPatch {
            compat_cell_ref: compat_cell.as_deref(),
            target_commit: theirs_commit,
            branch_name,
            index_entries: Some(&index_entries),
            linked_worktree: is_linked,
        };
        let desc = format!("merge: {}", opts.target);
        if let Err(err) = run_container_txn(view.git_dir(), |txn| {
            let outcome = apply_checkout_in_txn(txn, &checkout_patch).and_then(|()| {
                record_op_in_txn(txn, theirs_commit, "operator", "merge", desc).map(|_| ())
            });
            Ok(match outcome {
                Ok(()) => fg_native::MutationOutcome::Commit(Ok(())),
                Err(detail) => fg_native::MutationOutcome::Unchanged(Err(detail)),
            })
        }) {
            fail_io("finalize fast-forward merge", err);
        }
        if let Err(err) = sync_linked_checkout_state(view.git_dir(), &checkout_patch) {
            fail_io("sync linked fast-forward merge state", err);
        }
        record_merge_lineage(
            view,
            &MergeLineageContext {
                source_raw: &opts.target,
                dest_branch: branch_name,
                merged_commit: theirs_commit,
            },
        );
    } else {
        save_staging_index(view.git_dir(), &index_entries);
        update_references(view.git_dir(), view.work_root(), theirs_commit, branch_name);
        record_merge_operation(view, theirs_commit, &opts.target, branch_name);
    }
    if opts.reclaim {
        maybe_reclaim_merged_source(
            view,
            &MergeLineageContext {
                source_raw: &opts.target,
                dest_branch: branch_name,
                merged_commit: theirs_commit,
            },
        );
    }
    super::pipeline_hooks::dispatch_lifecycle_phase(
        view.git_dir(),
        view.work_root(),
        fg_core::models::HookPhase::PostMerge,
        hook_ref,
        &ff_changed_paths,
        false,
    );

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "merge",
            "strategy": "fast-forward",
            "from": ours_commit.to_hex(),
            "to": theirs_commit.to_hex(),
            "target": opts.target,
        }));
    } else {
        println!(
            "Updating {}..{}\nFast-forward",
            &ours_commit.to_hex()[..8],
            &theirs_commit.to_hex()[..8]
        );
    }
}

/// Executes a standard 3-way merge using merge-ort reconciliation.
fn execute_three_way_merge(
    view: &RepoView,
    opts: &MergeOptions,
    base_commit: Oid,
    ours_commit: Oid,
    theirs_commit: Oid,
    branch_name: Option<&str>,
    ctx: &CliContext,
) {
    let (_, base_tree_oid) = match view.resolve_tree(&base_commit.to_hex()) {
        Ok(resolved) => resolved,
        Err(err) => reject(CliTag::ERROR, err),
    };
    let (_, ours_tree_oid) = match view.resolve_tree(&ours_commit.to_hex()) {
        Ok(resolved) => resolved,
        Err(err) => reject(CliTag::ERROR, err),
    };
    let (_, theirs_tree_oid) = match view.resolve_tree(&theirs_commit.to_hex()) {
        Ok(resolved) => resolved,
        Err(err) => reject(CliTag::ERROR, err),
    };

    let mut base_files = BTreeMap::new();
    let mut ours_files = BTreeMap::new();
    let mut theirs_files = BTreeMap::new();

    // A tree that cannot be read aborts the merge. Continuing with an empty map would compute a
    // three-way merge against no base at all, which turns a corrupt object into silent data loss.
    if let Err(read_err) = flatten_tree_for_diff(view, &base_tree_oid, "", &mut base_files) {
        reject(
            CliTag::ERROR,
            format!(
                "cannot read merge base tree {}: {read_err}",
                base_tree_oid.to_hex()
            ),
        );
    }
    if let Err(read_err) = flatten_tree_for_diff(view, &ours_tree_oid, "", &mut ours_files) {
        reject(
            CliTag::ERROR,
            format!(
                "cannot read our tree {}: {read_err}",
                ours_tree_oid.to_hex()
            ),
        );
    }
    if let Err(read_err) = flatten_tree_for_diff(view, &theirs_tree_oid, "", &mut theirs_files) {
        reject(
            CliTag::ERROR,
            format!(
                "cannot read their tree {}: {read_err}",
                theirs_tree_oid.to_hex()
            ),
        );
    }

    let base_map: BTreeMap<String, Oid> =
        base_files.iter().map(|(p, e)| (p.clone(), e.oid)).collect();
    let ours_map: BTreeMap<String, Oid> =
        ours_files.iter().map(|(p, e)| (p.clone(), e.oid)).collect();
    let theirs_map: BTreeMap<String, Oid> = theirs_files
        .iter()
        .map(|(p, e)| (p.clone(), e.oid))
        .collect();

    let pre_merge_paths: Vec<String> = theirs_map
        .iter()
        .filter(|(path, oid)| ours_map.get(*path) != Some(*oid))
        .map(|(path, _)| path.clone())
        .chain(
            ours_map
                .keys()
                .filter(|path| !theirs_map.contains_key(*path))
                .cloned(),
        )
        .collect();
    super::pipeline_hooks::dispatch_lifecycle_phase(
        view.git_dir(),
        view.work_root(),
        fg_core::models::HookPhase::PreMerge,
        branch_name.unwrap_or("HEAD"),
        &pre_merge_paths,
        false,
    );

    let merge_res = ThreeWayMerge::merge_with_renames(&base_map, &ours_map, &theirs_map, |oid| {
        view.blob_payload(oid).ok()
    });
    match merge_res {
        ThreeWayMergeResult::FastForward => {
            execute_fast_forward(
                view,
                opts,
                (ours_commit, theirs_commit, true),
                branch_name,
                ctx,
            );
        }
        ThreeWayMergeResult::Clean { merged_tree } => {
            let m_ctx = CleanMergeContext {
                view,
                opts,
                ours_files: &ours_files,
                theirs_files: &theirs_files,
                ours_commit,
                theirs_commit,
                branch_name,
                ctx,
            };
            finish_clean_merge(&m_ctx, &merged_tree);
        }
        ThreeWayMergeResult::Conflicted {
            mut merged_tree,
            conflicts,
        } => {
            let remaining_conflicts = resolve_auto_mergable_conflicts(
                view,
                &opts.target,
                (&ours_commit, &theirs_commit),
                (&mut merged_tree, conflicts),
            );
            if remaining_conflicts.is_empty() {
                let m_ctx = CleanMergeContext {
                    view,
                    opts,
                    ours_files: &ours_files,
                    theirs_files: &theirs_files,
                    ours_commit,
                    theirs_commit,
                    branch_name,
                    ctx,
                };
                finish_clean_merge(&m_ctx, &merged_tree);
            } else {
                let conflict_paths: Vec<String> = remaining_conflicts
                    .iter()
                    .map(|entry| entry.path.clone())
                    .collect();
                super::pipeline_hooks::dispatch_lifecycle_phase(
                    view.git_dir(),
                    view.work_root(),
                    fg_core::models::HookPhase::OnConflict,
                    branch_name.unwrap_or("HEAD"),
                    &conflict_paths,
                    false,
                );
                let conflict_mode = opts.conflict_mode.unwrap_or_else(|| {
                    super::config::load_repo_config(view.git_dir()).conflict_mode()
                });
                let c_ctx = ConflictedMergeContext {
                    view,
                    opts,
                    base_files: &base_files,
                    ours_files: &ours_files,
                    theirs_files: &theirs_files,
                    theirs_commit,
                    conflict_mode,
                    ctx,
                };
                finish_conflicted_merge(&c_ctx, &merged_tree, &remaining_conflicts);
            }
        }
    }
}

/// Attempts text 3-way merge, semantic block fallback, and policy-gated `.taxis-lww` resolution.
fn resolve_auto_mergable_conflicts(
    view: &RepoView,
    target_label: &str,
    commits: (&Oid, &Oid),
    tree_and_conflicts: (&mut BTreeMap<String, Oid>, Vec<ConflictEntry>),
) -> Vec<ConflictEntry> {
    let (ours_commit, theirs_commit) = commits;
    let (merged_tree, conflicts) = tree_and_conflicts;
    let mut remaining_conflicts = Vec::new();
    let odb = LooseOdb::new(view.git_dir());
    let lww_ctx = load_lww_merge_context(view, ours_commit, theirs_commit);

    for conflict in conflicts {
        if let Some(new_oid) = try_auto_merge_conflict_blob(view, &odb, (&conflict, target_label)) {
            merged_tree.insert(conflict.path.clone(), new_oid);
        } else if let Some(lww_oid) = try_lww_conflict_resolution(&lww_ctx, &conflict) {
            merged_tree.insert(conflict.path.clone(), lww_oid);
        } else {
            remaining_conflicts.push(conflict);
        }
    }
    remaining_conflicts
}

struct LwwMergeContext {
    rules: LwwRuleSet,
    policy_enabled: bool,
    taxonomy: FileTaxonomyPolicy,
    ours_epoch: i64,
    theirs_epoch: i64,
}

fn load_lww_merge_context(
    view: &RepoView,
    ours_commit: &Oid,
    theirs_commit: &Oid,
) -> LwwMergeContext {
    let common_dir = super::repo_view_locate::resolve_common_dir(view.git_dir());
    let policy_enabled = super::config::load_repo_config(view.git_dir()).allow_lww();
    let lww_path = view.work_root().join(".taxis-lww");
    let rules = std::fs::read_to_string(&lww_path)
        .map(|text| LwwRuleSet::parse(&text))
        .unwrap_or_default();
    let (taxonomy, _) = super::worktree_projection::load_policy_taxonomy_and_limits(&common_dir);
    let ours_epoch = read_commit_epoch(view, ours_commit);
    let theirs_epoch = read_commit_epoch(view, theirs_commit);
    LwwMergeContext {
        rules,
        policy_enabled,
        taxonomy,
        ours_epoch,
        theirs_epoch,
    }
}

fn read_commit_epoch(view: &RepoView, commit_oid: &Oid) -> i64 {
    view.object(commit_oid)
        .ok()
        .filter(|obj| obj.kind == ObjectKind::Commit)
        .and_then(|obj| {
            fg_object::borrowed::GitCommitRef::parse(&obj.payload)
                .ok()
                .and_then(|commit| {
                    commit
                        .committer()
                        .rsplit_once('>')
                        .and_then(|(_, ts_text)| ts_text.split_whitespace().next())
                        .and_then(|seconds| seconds.parse::<i64>().ok())
                })
        })
        .unwrap_or(0)
}

fn try_lww_conflict_resolution(ctx: &LwwMergeContext, conflict: &ConflictEntry) -> Option<Oid> {
    let (ours_oid, theirs_oid) = (conflict.ours_oid?, conflict.theirs_oid?);
    let kind = ctx.taxonomy.classify_path(&conflict.path, false).kind;
    match evaluate_lww_eligibility(&conflict.path, kind, &ctx.rules, ctx.policy_enabled) {
        LwwDecision::Admitted => {
            let (winner_oid, winner_side) =
                select_lww_winner(ours_oid, theirs_oid, ctx.ours_epoch, ctx.theirs_epoch);
            fg_core::diag_info!(
                "merge",
                "resolved '{}' via .taxis-lww winner={} (ours_epoch={}, theirs_epoch={})",
                conflict.path,
                winner_side,
                ctx.ours_epoch,
                ctx.theirs_epoch
            );
            Some(winner_oid)
        }
        LwwDecision::ForbiddenSourceCode => {
            fg_core::diag_warn!(
                "merge",
                ".taxis-lww refused SourceCode file '{}'; keeping explicit conflict",
                conflict.path
            );
            None
        }
        LwwDecision::DisabledByPolicy => {
            fg_core::diag_warn!(
                "merge",
                ".taxis-lww matched '{}' but merge.allowlww=true is not enabled",
                conflict.path
            );
            None
        }
        LwwDecision::NotMatched => None,
    }
}

/// Attempts text or block-level 3-way merge for a single conflicting file.
fn try_auto_merge_conflict_blob(
    view: &RepoView,
    odb: &LooseOdb,
    conflict_and_label: (&ConflictEntry, &str),
) -> Option<Oid> {
    let (conflict, target_label) = conflict_and_label;
    let (ours_oid, theirs_oid) = (conflict.ours_oid?, conflict.theirs_oid?);
    let base_payload = conflict
        .base_oid
        .and_then(|oid| view.blob_payload(&oid).ok())
        .unwrap_or_default();
    let ours_payload = view.blob_payload(&ours_oid).unwrap_or_default();
    let theirs_payload = view.blob_payload(&theirs_oid).unwrap_or_default();

    let merge_res = TextThreeWayMerge::merge(
        &base_payload,
        &ours_payload,
        &theirs_payload,
        "HEAD",
        target_label,
    );
    if merge_res.is_clean {
        return odb.write_object(OBJ_BLOB, &merge_res.content).ok();
    }

    let block_res = BlockThreeWayMerge::merge(
        &base_payload,
        &ours_payload,
        &theirs_payload,
        "HEAD",
        target_label,
    );
    if block_res.is_clean {
        return odb.write_object(OBJ_BLOB, &block_res.content).ok();
    }
    None
}

/// Context parameter object for completing a clean merge.
struct CleanMergeContext<'a> {
    view: &'a RepoView,
    opts: &'a MergeOptions,
    ours_files: &'a BTreeMap<String, TreeEntry>,
    theirs_files: &'a BTreeMap<String, TreeEntry>,
    ours_commit: Oid,
    theirs_commit: Oid,
    branch_name: Option<&'a str>,
    ctx: &'a CliContext,
}

/// Completes a clean merge: synthesizes trees and creates 2-parent merge commit.
fn finish_clean_merge(m_ctx: &CleanMergeContext<'_>, merged_tree: &BTreeMap<String, Oid>) {
    let mut in_mem_index = InMemoryIndexTree::new();
    let mut new_files = BTreeMap::new();

    for (path, oid) in merged_tree {
        let mode = m_ctx
            .theirs_files
            .get(path)
            .or_else(|| m_ctx.ours_files.get(path))
            .map(|e| e.mode)
            .unwrap_or(FileMode::RegularFile);

        if let Err(stage_err) = in_mem_index.stage_oid(path, mode, *oid) {
            reject_merge_stage_err(path, &stage_err);
        }
        new_files.insert(path.clone(), TreeEntry { mode, oid: *oid });
    }

    let odb = LooseOdb::new(m_ctx.view.git_dir());
    let merged_root_tree = persist_index_tree(&in_mem_index, &odb)
        .unwrap_or_else(|err| fail_io("persist merged tree", err));

    let default_msg = format!("Merge branch '{}'", m_ctx.opts.target);
    let user_authored = m_ctx.opts.message.is_some();
    let commit_msg = m_ctx.opts.message.as_deref().unwrap_or(&default_msg);
    // A merge produces two parents by construction, so the structural exemption always applies to
    // the generated subject. A user-supplied message is authored text and faces the full contract.
    let origin = if user_authored {
        fg_gate::commit_guard::rewrite::MessageOrigin::Authored
    } else {
        fg_gate::commit_guard::rewrite::MessageOrigin::Synthesized
    };
    let is_normal_mode = super::repo_mode::resolve_repo_mode(m_ctx.view.git_dir())
        .is_some_and(fg_core::models::RepoMode::is_normal);
    if !is_normal_mode {
        let merge_floor = fg_gate::PolicyFloor::resolve(m_ctx.view.git_dir());
        if let Err(health_err) = merge_floor.assert_healthy() {
            reject(CliTag::VERIFY_FAIL, health_err.to_string());
        }
        let merge_policy = fg_gate::policy_floor::preset_for_tier(merge_floor.tier);
        if merge_policy.enforcement_tier() == EnforcementTier::Strict {
            if let Err(reason) = verify_clean_merge_blobs(m_ctx.view, m_ctx.ours_files, merged_tree)
            {
                reject(CliTag::VERIFY_FAIL, reason);
            }
        }
        if let Err(guard_error) = fg_gate::commit_guard::rewrite::verify_rewrite_message(
            &merge_policy,
            &merge_floor,
            commit_msg,
            origin,
            None,
        ) {
            fg_core::diag_debug!("governance", "merge message rejected: {:?}", guard_error);
            let is_diag = fg_core::diagnostics::is_diagnostic_mode();
            let display_msg = guard_error.user_display(is_diag);
            if is_diag {
                reject(
                    CliTag::COMMIT_GOVERNANCE_FAIL,
                    format!("Merge message rejected:\n{display_msg}"),
                );
            } else {
                reject(
                    CliTag::ERROR,
                    format!("merge message rejected:\n{display_msg}"),
                );
            }
        }
    }
    let timestamp_sec = chrono::Utc::now().timestamp();
    let author = GitSignature::new("Taxis Operator", "operator@taxis.internal", timestamp_sec);

    let commit = GitCommit::new(
        merged_root_tree,
        vec![m_ctx.ours_commit, m_ctx.theirs_commit],
        author.clone(),
        author,
        commit_msg,
        None,
    );

    let commit_oid = persist_commit_object(&commit, &odb)
        .unwrap_or_else(|err| fail_io("persist merge commit", err));

    let carried =
        compute_carried_and_check_blackboard(m_ctx.view.git_dir(), m_ctx.ours_files, &new_files);
    if let Err(detail) =
        preflight_worktree_paths(m_ctx.view.work_root(), new_files.keys().map(String::as_str))
    {
        reject(CliTag::ERROR, detail);
    }
    remove_stale_files(m_ctx.view.work_root(), m_ctx.ours_files, &new_files);
    let existing_index = load_index_entries(m_ctx.view.git_dir());
    let index_entries =
        materialize_files_preserving(m_ctx.view, &new_files, &carried, &existing_index);
    if has_native_container(m_ctx.view.git_dir()) {
        let is_linked = is_linked_worktree(m_ctx.view.git_dir());
        let compat_cell = m_ctx
            .branch_name
            .and_then(|b| compat_cell_ref_for_branch(m_ctx.view.git_dir(), b));
        let checkout_patch = CheckoutPatch {
            compat_cell_ref: compat_cell.as_deref(),
            target_commit: commit_oid,
            branch_name: m_ctx.branch_name,
            index_entries: Some(&index_entries),
            linked_worktree: is_linked,
        };
        let desc = format!("merge: {}", m_ctx.opts.target);
        if let Err(err) = run_container_txn(m_ctx.view.git_dir(), |txn| {
            let outcome = apply_checkout_in_txn(txn, &checkout_patch).and_then(|()| {
                if !is_linked {
                    clear_merge_and_transplant_wkfl(
                        txn.wkfl_mut().map_err(|e| format!("write WKFL: {e}"))?,
                    );
                }
                record_op_in_txn(txn, commit_oid, "operator", "merge", desc).map(|_| ())
            });
            Ok(match outcome {
                Ok(()) => fg_native::MutationOutcome::Commit(Ok(())),
                Err(detail) => fg_native::MutationOutcome::Unchanged(Err(detail)),
            })
        }) {
            fail_io("finalize clean merge", err);
        }
        if is_linked {
            if let Err(err) = sync_linked_checkout_state(m_ctx.view.git_dir(), &checkout_patch) {
                fail_io("sync linked clean merge state", err);
            }
            if let Err(err) =
                mutate_wkfl_section(m_ctx.view.git_dir(), clear_merge_and_transplant_wkfl)
            {
                fail_io("clear linked workflow state after clean merge", err);
            }
        }
        record_merge_lineage(
            m_ctx.view,
            &MergeLineageContext {
                source_raw: &m_ctx.opts.target,
                dest_branch: m_ctx.branch_name,
                merged_commit: commit_oid,
            },
        );
    } else {
        save_staging_index(m_ctx.view.git_dir(), &index_entries);
        update_references(
            m_ctx.view.git_dir(),
            m_ctx.view.work_root(),
            commit_oid,
            m_ctx.branch_name,
        );

        record_merge_operation(
            m_ctx.view,
            commit_oid,
            &m_ctx.opts.target,
            m_ctx.branch_name,
        );
    }
    if m_ctx.opts.reclaim {
        maybe_reclaim_merged_source(
            m_ctx.view,
            &MergeLineageContext {
                source_raw: &m_ctx.opts.target,
                dest_branch: m_ctx.branch_name,
                merged_commit: commit_oid,
            },
        );
    }
    let post_merge_paths = collect_tree_changed_paths(m_ctx.ours_files, &new_files);
    super::pipeline_hooks::dispatch_lifecycle_phase(
        m_ctx.view.git_dir(),
        m_ctx.view.work_root(),
        fg_core::models::HookPhase::PostMerge,
        m_ctx.branch_name.unwrap_or("HEAD"),
        &post_merge_paths,
        false,
    );

    if m_ctx.ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "merge",
            "status": "clean",
            "merge_commit": commit_oid.to_hex(),
            "target": m_ctx.opts.target,
        }));
    } else {
        println!(
            "Merge made by the 'ort' strategy.\n [{}] {}",
            &commit_oid.to_hex()[..8],
            commit_msg
        );
    }
}

/// Audits changed or added blobs in `merged` for conflict markers, secret leaks, and shell taint
/// without re-scanning untouched files carried unchanged from `ours`.
fn verify_clean_merge_blobs(
    view: &RepoView,
    ours: &BTreeMap<String, TreeEntry>,
    merged: &BTreeMap<String, Oid>,
) -> Result<(), String> {
    for (path, oid) in merged {
        if ours.get(path).is_some_and(|entry| entry.oid == *oid) {
            continue;
        }
        if let Some(reason) = check_single_merge_blob(view, path, oid) {
            return Err(reason);
        }
    }
    Ok(())
}

/// Inspects one changed merge blob payload outside loop bodies to satisfy FGT-PRF-001.
fn check_single_merge_blob(view: &RepoView, path: &str, oid: &Oid) -> Option<String> {
    const MAX_MERGE_AUDIT_BLOB_BYTES: u64 = 2 * 1024 * 1024;
    let is_text_or_code = FileTaxonomyPolicy::default()
        .classify_path(path, false)
        .kind
        != FileArtifactKind::InvalidOther
        || path.ends_with(".env")
        || path.ends_with(".json")
        || path.ends_with(".toml")
        || path.ends_with(".yaml")
        || path.ends_with(".yml");
    match view.object_size(oid) {
        Ok(Some(len)) if len > MAX_MERGE_AUDIT_BLOB_BYTES => {
            if is_text_or_code {
                return Some(format!(
                    "merge security audit rejected oversized text blob '{path}' ({len} bytes > {MAX_MERGE_AUDIT_BLOB_BYTES})"
                ));
            }
            return None;
        }
        Err(err) => {
            return Some(format!(
                "merge security audit failed sizing '{path}' ({}): {err}",
                oid.to_hex()
            ));
        }
        _ => {}
    }
    let (kind, payload_arc) = match view.object_shared(oid) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            return Some(format!(
                "merge security audit missing blob '{path}' ({})",
                oid.to_hex()
            ));
        }
        Err(err) => {
            return Some(format!(
                "merge security audit failed reading '{path}' ({}): {err}",
                oid.to_hex()
            ));
        }
    };
    let payload = payload_arc.as_ref();
    if kind != ObjectKind::Blob || payload.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    if let Err(err) = ConflictGuard::assert_clean_content(path, payload) {
        return Some(format!("merge conflict/hygiene failure on '{path}': {err}"));
    }
    if !is_test_or_fixture_path(path) {
        let Ok(text) = std::str::from_utf8(payload) else {
            if is_text_or_code {
                return Some(format!(
                    "merge security audit rejected invalid UTF-8 in text file '{path}'"
                ));
            }
            return None;
        };
        if let Some((line, reason)) = scan_content_secrets(text).into_iter().next() {
            return Some(format!("[HC-SECRET] {path}:{line} {reason}"));
        }
        if let Some((line, rule_id, msg)) = scan_destructive_taint(path, text).into_iter().next() {
            return Some(format!("[{rule_id}] {path}:{line} {msg}"));
        }
    }
    None
}

/// Computes repository-relative paths added, modified, or deleted between two flattened trees.
fn collect_tree_changed_paths(
    ours: &BTreeMap<String, TreeEntry>,
    next: &BTreeMap<String, TreeEntry>,
) -> Vec<String> {
    next.iter()
        .filter(|(path, entry)| {
            ours.get(*path)
                .is_none_or(|prev| prev.oid != entry.oid || prev.mode != entry.mode)
        })
        .map(|(path, _)| path.clone())
        .chain(
            ours.keys()
                .filter(|path| !next.contains_key(*path))
                .cloned(),
        )
        .collect()
}

#[cold]
fn reject_merge_stage_err(path: &str, stage_err: &dyn std::fmt::Display) -> ! {
    reject(CliTag::ERROR, format!("cannot stage '{path}': {stage_err}"))
}
