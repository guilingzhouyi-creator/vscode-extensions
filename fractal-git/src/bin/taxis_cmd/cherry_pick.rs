//! Module: taxis_cmd::cherry_pick — Native 'cherry-pick' & Delta Transplant Engine
//! File Path: src/bin/taxis_cmd/cherry_pick.rs
//! Architecture Role: Implements commit delta transplant shared by `cherry-pick` and `revert`:
//!   extracts parent-to-target (or inverse target-to-parent) tree diff, reconciles with current
//!   HEAD via 3-way merge-ort, crafts an atomic child commit, and materializes worktree and index.
//! Dependencies & Triggers: Dispatched by `taxis cherry-pick` / `taxis cp` and delegated to by
//!   `taxis revert`.
//! Responsibilities: Validate worktree cleanliness, 3-way reconcile commit delta onto HEAD,
//!   materialize new commit, update references, and append to OperationGraph.
//! Exit Semantics & Design Rationale:
//!   - Fails fast if worktree is dirty.
//!   - Retains original commit author and message on `cherry-pick`, or synthesizes standard
//!     revert message on `revert`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-ALG-001`: Algorithmic three-way tree equivalence guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::BTreeMap;

use fg_algorithms::merge::{ThreeWayMerge, ThreeWayMergeResult};
use fg_core::models::{FileMode, GitSignature, Oid};
use fg_index::InMemoryIndexTree;
use fg_object::GitCommit;
use fg_storage::commit_materializer::{persist_commit_object, persist_index_tree};
use fg_storage::LooseOdb;
use fractal_git::constants::cli::CliTag;

use super::checkout::{
    assert_worktree_cleanliness, materialize_files, remove_stale_files, save_staging_index,
    update_references,
};
use super::checkout_refs::compat_cell_ref_for_branch;
use super::cherry_pick_state::{
    format_conflict_target_label, handle_transplant_abort, persist_conflicted_transplant_state,
    try_text_auto_merge_conflict,
};
use super::commit_walk::{parse_commit_record, CommitRecord};
use super::common::{extract_token_arg, fail_io, print_json, reject, CliContext};
use super::container_transaction::{
    apply_checkout_in_txn, record_op_in_txn, run_container_txn, sync_linked_checkout_state,
    CheckoutPatch,
};
use super::operation::{record_head_operation, HeadOperationSpec};
use super::repo_view::RepoView;
use super::repo_view_locate::is_linked_worktree;
use super::tree_view::{flatten_commit_tree, TreeEntry};
use super::workflow_state::has_native_container;

fn assert_cherry_pick_branch_allowed(
    view: &RepoView,
    effective_branch: Option<&str>,
    op: &str,
    args: &[String],
) {
    let floor = fg_gate::BranchGovernanceFloor::resolve(view.git_dir());
    if let Err(err) = fg_gate::BranchGuard::assert_vault_healthy(&floor) {
        reject(CliTag::AUTHORITY_BREACH, err.to_string());
    }
    let Some(branch_name) = effective_branch else {
        return;
    };
    let full_ref = if branch_name.starts_with("refs/") {
        branch_name.to_string()
    } else {
        format!("refs/heads/{branch_name}")
    };
    let human_authorized =
        fg_gate::authority::verify_human_authority(view.git_dir(), extract_token_arg(args)).is_ok();
    if let Err(err) =
        fg_gate::BranchGuard::check_ref_mutation(&floor, &full_ref, false, human_authorized)
    {
        reject(CliTag::AUTHORITY_BREACH, err.to_string());
    }
    if floor.tier == fg_core::models::BranchEnforcementTier::Strict && !human_authorized {
        let parsed = match fg_topology::FractalRef::from_git_ref_checked(&full_ref, &floor.spec) {
            Ok(parsed) => parsed,
            Err(err) => reject(CliTag::AUTHORITY_BREACH, err.to_string()),
        };
        let actor = fg_gate::ActorIdentity::agent(fg_gate::AgentPushContext {
            agent_uid: format!("taxis-{op}"),
            cell_id: fg_core::constants::policy::DEFAULT_CELL_ID.into(),
            role: "worker".into(),
            is_force_push: false,
        });
        if let Err(err) = fg_gate::PreReceiveGuard::assert_actor_authorized(
            &parsed,
            &actor,
            &fractal_git::TaxisPolicy::rust_strict(),
        ) {
            reject(CliTag::AUTHORITY_BREACH, err.to_string());
        }
    }
}

/// Direction and reporting parameters for a single-commit delta transplant (`cherry-pick` or `revert`).
pub(crate) struct DeltaTransplantSpec {
    pub operation: &'static str,
    pub json_commit_key: &'static str,
    pub invert_delta: bool,
}

/// Flattened base/ours/theirs tree maps for a 3-way commit delta transplant.
pub(crate) struct TransplantTrees {
    pub(crate) base_files: BTreeMap<String, TreeEntry>,
    pub(crate) ours_files: BTreeMap<String, TreeEntry>,
    pub(crate) theirs_files: BTreeMap<String, TreeEntry>,
}

/// Dispatches the `cherry-pick` command.
pub fn handle_cherry_pick(ctx: &CliContext) {
    execute_commit_delta_transplant(
        ctx,
        &DeltaTransplantSpec {
            operation: "cherry-pick",
            json_commit_key: "picked_commit",
            invert_delta: false,
        },
    );
}

/// Executes a commit delta transplant (`cherry-pick` when `invert_delta == false`, `revert` when `true`).
pub(crate) fn execute_commit_delta_transplant(ctx: &CliContext, spec: &DeltaTransplantSpec) {
    let op = spec.operation;
    if ctx.args.iter().any(|a| a == "--abort") {
        handle_transplant_abort(ctx, spec);
        return;
    }
    if ctx.args.is_empty() {
        reject(CliTag::ERROR, format!("{op} expects a commit revision"));
    }

    let target_rev = &ctx.args[0];
    let view = RepoView::open_or_exit(ctx);
    assert_worktree_cleanliness(&view, false);

    let (target_oid, target_record, parent_oid) = resolve_transplant_target(&view, target_rev, op);
    let ours_commit = match view.effective_head_commit() {
        Ok(Some((_, oid))) => oid,
        _ => reject(CliTag::ERROR, format!("HEAD has no commit; cannot {op}")),
    };
    let effective_branch = view
        .head_branch()
        .ok()
        .flatten()
        .map(|(branch_name, _)| branch_name);
    assert_cherry_pick_branch_allowed(&view, effective_branch.as_deref(), op, &ctx.args);

    let (base_commit, theirs_commit) = if spec.invert_delta {
        (target_oid, parent_oid)
    } else {
        (parent_oid, target_oid)
    };

    let trees = TransplantTrees {
        base_files: flatten_commit_tree(&view, &base_commit).unwrap_or_default(),
        ours_files: flatten_commit_tree(&view, &ours_commit).unwrap_or_default(),
        theirs_files: flatten_commit_tree(&view, &theirs_commit).unwrap_or_default(),
    };
    let touched_paths: Vec<&str> = trees
        .theirs_files
        .iter()
        .filter_map(|(path, entry)| {
            let same_as_base = trees
                .base_files
                .get(path)
                .is_some_and(|base| base.oid == entry.oid && base.mode == entry.mode);
            (!same_as_base).then_some(path.as_str())
        })
        .chain(
            trees
                .base_files
                .keys()
                .filter(|path| !trees.theirs_files.contains_key(*path))
                .map(String::as_str),
        )
        .collect();
    super::blackboard::assert_blackboard_paths_permitted(view.git_dir(), &touched_paths);
    let hook_paths: Vec<String> = touched_paths.iter().copied().map(str::to_owned).collect();
    super::pipeline_hooks::dispatch_lifecycle_phase(
        view.git_dir(),
        view.work_root(),
        fg_core::models::HookPhase::PreRebase,
        effective_branch.as_deref().unwrap_or("HEAD"),
        &hook_paths,
        false,
    );

    let merged_tree =
        reconcile_transplant_trees(&view, &trees, ours_commit, &target_record, spec, ctx);
    let (new_files, merged_root_tree) =
        stage_and_persist_transplant_tree(&view, &merged_tree, &trees);

    let (new_commit_oid, summary_line) = create_transplant_commit(
        &view,
        (merged_root_tree, ours_commit),
        (&target_record, spec),
    );

    remove_stale_files(view.work_root(), &trees.ours_files, &new_files);
    let index_entries = materialize_files(&view, &new_files);
    if has_native_container(view.git_dir()) {
        let is_linked = is_linked_worktree(view.git_dir());
        let compat_cell = effective_branch
            .as_deref()
            .and_then(|b| compat_cell_ref_for_branch(view.git_dir(), b));
        let checkout_patch = CheckoutPatch {
            compat_cell_ref: compat_cell.as_deref(),
            target_commit: new_commit_oid,
            branch_name: effective_branch.as_deref(),
            index_entries: Some(&index_entries),
            linked_worktree: is_linked,
        };
        let desc = format!("{op}: {target_rev}");
        if let Err(err) = run_container_txn(view.git_dir(), |txn| {
            let outcome = apply_checkout_in_txn(txn, &checkout_patch).and_then(|()| {
                record_op_in_txn(txn, new_commit_oid, "operator", op, desc).map(|_| ())
            });
            Ok(match outcome {
                Ok(()) => fg_native::MutationOutcome::Commit(Ok(())),
                Err(detail) => fg_native::MutationOutcome::Unchanged(Err(detail)),
            })
        }) {
            fail_io(format!("finalize {op}"), err);
        }
        if let Err(err) = sync_linked_checkout_state(view.git_dir(), &checkout_patch) {
            fail_io(format!("sync linked {op} state"), err);
        }
    } else {
        save_staging_index(view.git_dir(), &index_entries);
        update_references(
            view.git_dir(),
            view.work_root(),
            new_commit_oid,
            effective_branch.as_deref(),
        );

        record_head_operation(HeadOperationSpec {
            git_dir: view.git_dir(),
            head_oid: new_commit_oid,
            branch_or_ref: effective_branch.as_deref(),
            actor: "operator",
            command: op,
            description: format!("{op}: {target_rev}"),
        });
    }

    if ctx.json_mode {
        let mut payload = serde_json::Map::new();
        payload.insert("engine".to_string(), serde_json::json!("taxis"));
        payload.insert("operation".to_string(), serde_json::json!(op));
        payload.insert("status".to_string(), serde_json::json!("clean"));
        payload.insert(
            spec.json_commit_key.to_string(),
            serde_json::json!(target_oid.to_hex()),
        );
        payload.insert(
            "new_commit".to_string(),
            serde_json::json!(new_commit_oid.to_hex()),
        );
        print_json(&serde_json::Value::Object(payload));
    } else {
        println!("[{}] {}", &new_commit_oid.to_hex()[..8], summary_line);
    }
}

/// Resolves target commit, its parsed commit record, and its first parent.
fn resolve_transplant_target(
    view: &RepoView,
    target_rev: &str,
    op: &str,
) -> (Oid, CommitRecord, Oid) {
    let target_oid = view.resolve(target_rev).unwrap_or_else(|err| {
        reject(
            CliTag::ERROR,
            format!("cannot resolve revision '{target_rev}': {err}"),
        )
    });
    let target_obj = view
        .object(&target_oid)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err));
    let target_record = parse_commit_record(target_oid, &target_obj.payload)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err));
    let parent_oid = target_record.parents.first().copied().unwrap_or_else(|| {
        reject(
            CliTag::ERROR,
            format!("cannot {op} a root commit without parent"),
        )
    });
    (target_oid, target_record, parent_oid)
}

/// Runs 3-way merge reconciliation, writing conflict markers and state files if conflicts remain.
fn reconcile_transplant_trees(
    view: &RepoView,
    trees: &TransplantTrees,
    ours_commit: Oid,
    target_record: &CommitRecord,
    spec: &DeltaTransplantSpec,
    ctx: &CliContext,
) -> BTreeMap<String, Oid> {
    let base_map: BTreeMap<String, Oid> = trees
        .base_files
        .iter()
        .map(|(p, e)| (p.clone(), e.oid))
        .collect();
    let ours_map: BTreeMap<String, Oid> = trees
        .ours_files
        .iter()
        .map(|(p, e)| (p.clone(), e.oid))
        .collect();
    let theirs_map: BTreeMap<String, Oid> = trees
        .theirs_files
        .iter()
        .map(|(p, e)| (p.clone(), e.oid))
        .collect();

    match ThreeWayMerge::merge(&base_map, &ours_map, &theirs_map) {
        ThreeWayMergeResult::Clean { merged_tree } => merged_tree,
        ThreeWayMergeResult::FastForward => theirs_map,
        ThreeWayMergeResult::Conflicted {
            mut merged_tree,
            conflicts,
        } => {
            let odb = LooseOdb::new(view.git_dir());
            let target_label = format_conflict_target_label(target_record);
            let mut remaining = Vec::new();
            for conflict in &conflicts {
                if let Some(resolved_oid) =
                    try_text_auto_merge_conflict(view, &odb, conflict, &target_label)
                {
                    merged_tree.insert(conflict.path.clone(), resolved_oid);
                } else {
                    remaining.push(conflict.clone());
                }
            }
            if remaining.is_empty() {
                return merged_tree;
            }
            persist_conflicted_transplant_state(
                view,
                trees,
                ours_commit,
                target_record,
                spec,
                (&merged_tree, &remaining, &target_label),
                ctx,
            );
        }
    }
}

/// Stages merged tree entries into an `InMemoryIndexTree` and persists all tree objects.
fn stage_and_persist_transplant_tree(
    view: &RepoView,
    merged_tree: &BTreeMap<String, Oid>,
    trees: &TransplantTrees,
) -> (BTreeMap<String, TreeEntry>, Oid) {
    let mut in_mem_index = InMemoryIndexTree::new();
    let mut new_files = BTreeMap::new();

    for (path, oid) in merged_tree {
        let mode = trees
            .theirs_files
            .get(path)
            .or_else(|| trees.ours_files.get(path))
            .map(|e| e.mode)
            .unwrap_or(FileMode::RegularFile);
        if let Err(stage_err) = in_mem_index.stage_oid(path, mode, *oid) {
            reject_stage_merged_err(path, &stage_err);
        }
        new_files.insert(path.clone(), TreeEntry { mode, oid: *oid });
    }

    let odb = LooseOdb::new(view.git_dir());
    let merged_root_tree = persist_index_tree(&in_mem_index, &odb)
        .unwrap_or_else(|err| fail_io("persist merged tree", err));
    (new_files, merged_root_tree)
}

#[cold]
fn reject_stage_merged_err(path: &str, stage_err: &dyn std::fmt::Display) -> ! {
    reject(
        CliTag::ERROR,
        format!("stage merged file '{path}': {stage_err}"),
    );
}

/// Crafts and persists the new commit object for a transplant operation, running git hooks.
fn create_transplant_commit(
    view: &RepoView,
    tree_and_parent: (Oid, Oid),
    target_and_spec: (&CommitRecord, &DeltaTransplantSpec),
) -> (Oid, String) {
    let (merged_root_tree, ours_commit) = tree_and_parent;
    let (target_record, spec) = target_and_spec;
    let committer_sec = chrono::Utc::now().timestamp();
    let committer = GitSignature::new("Taxis Operator", "operator@taxis.internal", committer_sec);
    let first_line = target_record
        .message
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();

    let (author, raw_message) = if spec.invert_delta {
        let revert_msg = format!(
            "Revert \"{}\"\n\nThis reverts commit {}.\n",
            first_line,
            target_record.oid.to_hex()
        );
        (committer.clone(), revert_msg)
    } else {
        let orig_author = GitSignature::new(
            target_record.author_name.clone(),
            target_record.author_mailbox.clone(),
            target_record.author_time,
        );
        (orig_author, target_record.message.clone())
    };

    let commit_message = raw_message;

    // Cherry-pick copies a message that already satisfied a gate, so it faces the light contract;
    // revert synthesizes a notice, which faces the marker check only. Re-validating inherited text
    // against the current strict contract would reject legitimate history whenever a rule changes.
    let rewrite_origin = if spec.invert_delta {
        fg_gate::commit_guard::rewrite::MessageOrigin::Synthesized
    } else {
        fg_gate::commit_guard::rewrite::MessageOrigin::Inherited
    };
    let is_normal_mode = super::repo_mode::resolve_repo_mode(view.git_dir())
        .is_some_and(fg_core::models::RepoMode::is_normal);
    if !is_normal_mode {
        let rewrite_floor = fg_gate::PolicyFloor::resolve(view.git_dir());
        let rewrite_policy = fg_gate::policy_floor::preset_for_tier(rewrite_floor.tier);
        if let Err(guard_error) = fg_gate::commit_guard::rewrite::verify_rewrite_message(
            &rewrite_policy,
            &rewrite_floor,
            &commit_message,
            rewrite_origin,
            None,
        ) {
            reject(
                CliTag::COMMIT_GOVERNANCE_FAIL,
                format!("{} message rejected: {guard_error}", spec.operation),
            );
        }
    }
    // Origin decides how much of the contract applies, so it is the single most useful field when
    // asking why a rewrite was accepted: inherited text is exempt from the authoring vocabulary,
    // synthesized text is not.
    fg_core::diag_debug!(
        "cherry-pick",
        "operation={} origin={:?}",
        spec.operation,
        rewrite_origin
    );

    let new_commit = GitCommit::new(
        merged_root_tree,
        vec![ours_commit],
        author,
        committer,
        commit_message,
        None,
    );
    let odb = LooseOdb::new(view.git_dir());
    let new_commit_oid = persist_commit_object(&new_commit, &odb)
        .unwrap_or_else(|err| fail_io("persist transplant commit", err));
    (new_commit_oid, first_line)
}
