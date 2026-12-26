//! Module: taxis_cmd::checkpoint_promote — Ring 0 Governed Ephemeral Checkpoint Promotion
//! File Path: src/bin/taxis_cmd/checkpoint_promote.rs
//! Architecture Role: Validates branch governance and invokes Ring 0 commit/slice/audit gates
//!   BEFORE promoting an isolated MCTS checkpoint onto a governed branch.

use fg_core::models::{ObjectKind, Oid, TaxisPolicy};
use fg_core::traits::RefStore;
use fg_gate::{BranchGovernanceFloor, BranchGuard, CommitMessageGuard, PolicyFloor};
use fg_object::borrowed::GitCommitRef;
use fractal_git::constants::cli::CliTag;
use fractal_git::{DiskRefStore, FractalRef};

use super::checkpoint_gates::{
    collect_candidate_symbols, collect_changed_artifacts, enforce_diff_bounds,
    enforce_snapshot_audit,
};
use super::checkpoint_rewind::apply_tree_to_worktree;
use super::checkpoint_tree::persist_raw_tree_and_commit;
use super::common::{fail_io, fail_usage, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::tree_view::flatten_commit_tree;

pub(super) struct PromoteRequest<'a> {
    pub(super) ctx: &'a CliContext,
    pub(super) view: &'a RepoView,
    pub(super) ckpt_ref_name: &'a str,
    pub(super) ckpt_commit_oid: Oid,
    pub(super) message: &'a str,
    pub(super) target_ref_override: Option<&'a str>,
    pub(super) policy_override: Option<&'a str>,
    pub(super) token_arg: Option<&'a str>,
}

pub(super) fn run_promote(req: &PromoteRequest<'_>) {
    let ref_store = DiskRefStore::new(req.view.git_dir());
    let (target_ref_name, is_active_head) =
        resolve_promote_target(&ref_store, req.target_ref_override);
    if FractalRef::parse(&target_ref_name).is_some_and(|fref| fref.is_ephemeral_checkpoint()) {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!("cannot promote checkpoint onto another ephemeral ref '{target_ref_name}'"),
        );
    }

    let branch_floor = BranchGovernanceFloor::resolve(req.view.git_dir());
    let human_authorized =
        fg_gate::authority::verify_human_authority(req.view.git_dir(), req.token_arg).is_ok();
    if req.target_ref_override.is_some()
        || branch_floor.tier == fg_core::models::BranchEnforcementTier::Strict
    {
        if let Err(err) = BranchGuard::check_ref_mutation(
            &branch_floor,
            &target_ref_name,
            false,
            human_authorized,
        ) {
            reject(CliTag::AUTHORITY_BREACH, format!("{err}"));
        }
    }

    let target_oid = ref_store
        .get_ref(&target_ref_name)
        .unwrap_or_else(|err| fail_io("read target ref for promote", err))
        .unwrap_or_else(|| fail_usage(format!("target ref '{target_ref_name}' does not exist")));
    let target_tree = flatten_commit_tree(req.view, &target_oid)
        .unwrap_or_else(|err| fail_io("flatten target ref tree", err));
    let ckpt_tree = flatten_commit_tree(req.view, &req.ckpt_commit_oid)
        .unwrap_or_else(|err| fail_io("flatten checkpoint tree", err));

    let changed = collect_changed_artifacts(req.view, &target_tree, &ckpt_tree);
    if changed.touched.is_empty() {
        reject(
            CliTag::ERROR,
            "checkpoint contains no changes relative to target ref",
        );
    }

    let policy = resolve_promote_policy(req.view.git_dir(), req.policy_override);
    let symbols = collect_candidate_symbols(&changed.blobs);
    let witness = CommitMessageGuard::parse_and_verify_with_symbols(
        req.message,
        &policy,
        Some(&changed.touched),
        &symbols,
    )
    .unwrap_or_else(|err| {
        reject(
            CliTag::COMMIT_GOVERNANCE_FAIL,
            format!("checkpoint promote message rejected:\n{err}"),
        )
    });

    enforce_diff_bounds(
        req.view,
        &witness.commit_type,
        &changed.slices,
        &changed.metas,
    );
    enforce_snapshot_audit(&changed.blobs);
    super::pipeline_hooks::dispatch_lifecycle_phase(
        req.view.git_dir(),
        req.view.work_root(),
        fg_core::models::HookPhase::PreCheckpointPromote,
        &target_ref_name,
        &changed.touched,
        false,
    );

    let ckpt_tree_oid = read_commit_tree(req.view, &req.ckpt_commit_oid);
    let (promoted_commit_oid, _) = persist_raw_tree_and_commit(
        req.view.git_dir(),
        &[],
        vec![target_oid],
        req.message.to_owned(),
        Some(ckpt_tree_oid),
    );
    if let Err(err) =
        ref_store.update_ref(&target_ref_name, &promoted_commit_oid, Some(&target_oid))
    {
        fail_io("advance target ref on checkpoint promote", err);
    }
    if is_active_head {
        let _ =
            apply_tree_to_worktree(req.ctx, req.view, req.view.work_root(), promoted_commit_oid);
    }

    if req.ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "checkpoint_promote",
            "checkpoint_ref": req.ckpt_ref_name,
            "target_ref": target_ref_name,
            "promoted_commit_oid": promoted_commit_oid.to_hex(),
            "files_changed": changed.touched.len(),
        }));
    } else {
        println!(
            "{} Promoted '{}' -> '{}' ({})",
            CliTag::COMMIT_OK,
            req.ckpt_ref_name,
            target_ref_name,
            promoted_commit_oid.to_hex()
        );
    }
}

fn resolve_promote_target(ref_store: &DiskRefStore, override_opt: Option<&str>) -> (String, bool) {
    let head = ref_store
        .head()
        .unwrap_or_else(|err| fail_io("read HEAD for checkpoint promote", err));
    if let Some(explicit) = override_opt {
        let active =
            matches!(&head, fg_topology::HeadState::Symbolic { name, .. } if name == explicit);
        return (explicit.to_owned(), active);
    }
    match head {
        fg_topology::HeadState::Symbolic { name, .. } => (name, true),
        fg_topology::HeadState::Detached(_) => {
            fail_usage("checkpoint promote from detached HEAD requires '--target-ref <ref>'")
        }
        fg_topology::HeadState::Absent => fail_usage("repository has no commits yet"),
    }
}

fn resolve_promote_policy(git_dir: &std::path::Path, override_opt: Option<&str>) -> TaxisPolicy {
    if let Some(name) = override_opt {
        return super::commit_identity::resolve_commit_policy(name);
    }
    let floor = PolicyFloor::resolve(git_dir);
    fg_gate::policy_floor::preset_for_tier(floor.tier)
}

fn read_commit_tree(view: &RepoView, commit_oid: &Oid) -> Oid {
    let loaded = view
        .object(commit_oid)
        .unwrap_or_else(|err| fail_io("read checkpoint commit object", err));
    if loaded.kind != ObjectKind::Commit {
        fail_io("checkpoint ref target", "expected commit object");
    }
    *GitCommitRef::parse(&loaded.payload)
        .unwrap_or_else(|err| fail_io("parse checkpoint commit", err))
        .tree_oid()
}
