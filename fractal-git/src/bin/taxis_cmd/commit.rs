//! Module: taxis_cmd::commit — Atomic Commit Subcommand Dispatcher
//! File Path: src/bin/taxis_cmd/commit.rs
//! Architecture Role: Dispatches transactional commits verifying actor identity,
//!   human control boundaries, commit message invariants, and operation history.
//! Dependencies & Triggers: Invoked when `taxis commit` or `taxis ci` is dispatched.
//! Responsibilities: Actor authorization, message verification, and delegation to the
//!   storage-layer materializer that writes blobs, trees, the commit, and the ref.
//! Exit Semantics & Design Rationale: Exits 0 only after every object and the target ref have
//!   been durably written; any authorization, governance, or I/O failure exits non-zero.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::path::Path;

use fg_core::models::{current_unix_seconds, BranchEnforcementTier, IndexStage};
use fg_gate::authority::verify_human_authority;
use fg_storage::commit_materializer::write_commit_objects_with_parents;
use fractal_git::constants::cli::CliTag;
use fractal_git::RefStore;
use fractal_git::{
    ActorIdentity, CommitMaterializationRequest, DiskRefStore, FractalRef, GitSignature, LooseOdb,
    PolicyFloor, PreReceiveGuard, TaxisPolicy,
};

use super::commit_amend::{
    load_amend_state, materialize_amend_commit, AmendMaterializeSpec, AmendState,
};
use super::commit_flags::{
    append_signoff_trailer, has_taxis_governance_flags, parse_commit_cli_flags,
    resolve_commit_message_with_flags, strip_message_file_flags,
};
use super::commit_identity::{
    engineering_default_target, human_email, persist_commit_bypass_audit_ref, record_bypass_audit,
    resolve_bypass_grant, resolve_commit_policy, unvalidated_witness, verify_commit_governance,
};
pub(crate) use super::commit_identity::{is_protected_trunk, resolve_actor_identity};
#[cfg(feature = "archive")]
pub(crate) use super::commit_ops::verify_project_lease_authorization;
use super::commit_ops::*;
use super::common::{fail_io, find_all_arg_values, find_arg_value, reject, CliContext};
use super::container_transaction::{apply_commit_in_txn, run_container_txn, CommitContainerPatch};
use super::workflow_state::has_native_container;

/// Dispatches atomic commit creation with governance and identity checks.
pub fn handle_commit(ctx: &CliContext) {
    let flags = parse_commit_cli_flags(&ctx.args);
    if flags.stage_all {
        super::stage::stage_tracked_for_commit(ctx);
    }

    if super::repo_mode::resolve_repo_mode(&ctx.git_dir)
        .is_some_and(fg_core::models::RepoMode::is_normal)
    {
        super::commit_normal::handle_normal_mode_commit(ctx, &flags);
        return;
    }

    let branch_floor = fg_gate::BranchGovernanceFloor::resolve(&ctx.git_dir);
    if let Err(vault_err) = fg_gate::BranchGuard::assert_vault_healthy(&branch_floor) {
        reject(CliTag::COMMIT_GOVERNANCE_FAIL, format!("{vault_err}"));
    }

    let human_author = find_arg_value(&ctx.args, &["--human"]).map(String::from);
    let coords = resolve_commit_coordinates(ctx, &branch_floor, human_author.as_deref());
    let cell_id = coords.cell_id.as_str();
    let card_id_owned = find_arg_value(&ctx.args, &["--card"])
        .map(str::to_owned)
        .or_else(|| coords.card_id.clone())
        .unwrap_or_else(|| fg_core::constants::policy::DEFAULT_CARD_ID.to_owned());
    let card_id = card_id_owned.as_str();
    let agent_id = coords.agent_id.as_str();

    let repo_view = super::repo_view::RepoView::open(ctx).ok();
    let staged_snapshot = collect_staged_snapshot(ctx, repo_view.as_ref());
    let staged_files = staged_snapshot.files;
    let cached_index = staged_snapshot.staged_index;
    let active_head = staged_snapshot
        .active_head
        .or_else(|| resolve_active_head_ref(&ctx.git_dir, repo_view.as_ref()));
    let common_dir = super::repo_view_locate::resolve_common_dir(&ctx.git_dir);
    let is_linked = super::repo_view_locate::is_linked_worktree(&ctx.git_dir);
    let has_container = fg_native::container_path(&common_dir).is_file();

    let (git_native_default, target_ref, mut policy) = resolve_commit_target_and_policy(
        ctx,
        cell_id,
        &branch_floor,
        active_head.as_deref(),
        has_container,
    );
    let actor = authorize_commit_actor(
        ctx,
        (git_native_default, cell_id, agent_id),
        (&target_ref, &mut policy, &branch_floor),
        repo_view.as_ref(),
    );
    let amend_state = if flags.amend {
        Some(load_amend_state(ctx, &target_ref, repo_view.as_ref()))
    } else {
        None
    };

    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let raw_message = resolve_commit_message_with_flags(
        &ctx.args,
        &flags,
        card_id,
        &work_root,
        amend_state
            .as_ref()
            .map(|state| state.record.message.as_str()),
    );
    let message = if flags.signoff {
        let signer = resolve_commit_committer(
            ctx,
            git_native_default,
            human_author.as_deref(),
            agent_id,
            cell_id,
            repo_view.as_ref(),
        );
        append_signoff_trailer(&raw_message, &signer.name, &signer.email)
    } else {
        raw_message
    };

    fg_core::diag_debug!(
        "commit",
        "policy={} tier={} staged={} target={} native={}",
        policy.name,
        policy.enforcement_tier(),
        staged_files.len(),
        target_ref.to_git_ref(),
        git_native_default
    );
    let source_ref = active_head
        .clone()
        .unwrap_or_else(|| target_ref.to_git_ref());

    let token_arg = find_arg_value(&ctx.args, &["--token"]);
    let strict_vault = branch_floor.tier == BranchEnforcementTier::Strict;
    if flags.no_verify && strict_vault && verify_human_authority(&ctx.git_dir, token_arg).is_err() {
        reject(
            CliTag::AUTHORITY_BREACH,
            "--no-verify is forbidden under Strict policy vault without verified human authority",
        );
    }

    let bypass = resolve_bypass_grant(&ctx.args, git_native_default, &message);
    if bypass.is_some() && strict_vault && verify_human_authority(&ctx.git_dir, token_arg).is_err()
    {
        reject(
            CliTag::AUTHORITY_BREACH,
            "--bypass-message-guard is forbidden under Strict policy vault without verified human authority",
        );
    }
    let initial_witness = if bypass.is_none() {
        let initial = verify_commit_governance(&message, &policy, &staged_files, &work_root);
        fg_core::diag_debug!(
            "commit",
            "pre-hook witness type={} scope={:?}",
            initial.commit_type,
            initial.scope
        );
        Some(initial)
    } else {
        None
    };

    let declared_add = find_all_arg_values(&ctx.args, &["--add"]);
    let allow_empty = ctx.args.iter().any(|arg| arg == "--allow-empty");
    if !allow_empty || !declared_add.is_empty() {
        let staged_refs: Vec<&str> = staged_files.iter().map(String::as_str).collect();
        super::blackboard::assert_blackboard_paths_permitted(&ctx.git_dir, &staged_refs);
    }

    let commit_type = initial_witness
        .as_ref()
        .map_or("feat", |witness| witness.commit_type.as_str());
    let diff_bounds_input = if flags.no_verify {
        None
    } else {
        match super::gate_slice::build_staged_diff_bounds_input_with_meta(
            ctx,
            super::gate_slice::StagedBoundsRequest {
                declared_add_files: &declared_add,
                enforce_admission_floor: strict_vault && bypass.is_none(),
                commit_type,
                is_strict: strict_vault && !git_native_default,
                repo_view: repo_view.as_ref(),
                cached_index: cached_index.as_ref(),
            },
        ) {
            Ok(input_opt) => input_opt,
            Err(bounds_err) => reject(
                CliTag::COMMIT_GOVERNANCE_FAIL,
                format!("DiffBounds slice inspection failed: {bounds_err}"),
            ),
        }
    };
    let audited_turnover = diff_bounds_input
        .as_ref()
        .filter(|_| !git_native_default)
        .map(|input| input.batch_totals.total_net_turnover);
    let strict_source_blobs = strict_vault
        && !git_native_default
        && policy.enforcement_tier() != fg_core::models::EnforcementTier::Native;
    let staged_blobs = if policy.enforcement_tier() == fg_core::models::EnforcementTier::Native {
        std::collections::BTreeMap::new()
    } else {
        match collect_staged_hook_blobs(
            &staged_files,
            &HookBlobRequest {
                ctx,
                work_root: &work_root,
                repo_view: repo_view.as_ref(),
                cached_index: cached_index.as_ref(),
                declared_add: &declared_add,
                strict_source_blobs,
            },
        ) {
            Ok(blobs) => blobs,
            Err(err) => reject(CliTag::COMMIT_GOVERNANCE_FAIL, err),
        }
    };

    let scope_input = super::worktree_projection::build_active_worktree_scope_input(
        &super::worktree_projection::WorktreeScopeRequest {
            git_dir: &ctx.git_dir,
            work_root: &work_root,
            staged_files: &staged_files,
            is_strict: strict_vault && !git_native_default,
            allow_empty_on_trunk: allow_empty,
            repo_view: repo_view.as_ref(),
            cached_index: cached_index.as_ref(),
            staged_blobs: Some(&staged_blobs),
        },
    );

    let pipeline_ctx = fg_gate::HookContext {
        phase: fg_core::models::HookPhase::PreCommit,
        tier: fg_gate::HookTier::SubToCard,
        source_ref: &source_ref,
        target_ref: &target_ref.to_git_ref(),
        actor: &actor,
        policy: &policy,
        hygiene: None,
        taxonomy: None,
        custom_hooks: None,
        staged_files: &staged_files,
        commit_message: if bypass.is_some() {
            None
        } else {
            Some(&message)
        },
        work_root: Some(&work_root),
        staged_blobs: Some(&staged_blobs),
    };
    super::pipeline_hooks::assert_pipeline_context_approved_with_repo(
        Some(&ctx.git_dir),
        &pipeline_ctx,
        diff_bounds_input,
        scope_input,
        flags.no_verify,
    );

    let final_message = message;
    let witness = match &bypass {
        Some(grant) => {
            record_bypass_audit(grant, &policy, &final_message);
            unvalidated_witness(&final_message, &policy)
        }
        None => initial_witness.unwrap_or_else(|| {
            verify_commit_governance(&final_message, &policy, &staged_files, &work_root)
        }),
    };
    fg_core::diag_debug!(
        "commit",
        "governance witness type={} scope={:?}",
        witness.commit_type,
        witness.scope
    );
    let affected_projects = verify_project_lease_authorization_cached(&ctx.git_dir, &staged_files);

    let fast_ctx = DaemonFastCommitCtx {
        flags: &flags,
        has_bypass: bypass.is_some(),
        repo_view: repo_view.as_ref(),
        target_ref: &target_ref,
        final_message: &final_message,
        human_author: human_author.as_deref(),
        agent_id,
        cell_id,
        git_native_default,
        policy: &policy,
        actor: &actor,
        witness: &witness,
        staged_files: &staged_files,
        affected_projects: &affected_projects,
        audited_turnover,
    };
    if try_commit_via_daemon_fast_path(ctx, &fast_ctx) {
        super::pipeline_hooks::dispatch_lifecycle_phase(
            &ctx.git_dir,
            &work_root,
            fg_core::models::HookPhase::PostCommit,
            &target_ref.to_git_ref(),
            &staged_files,
            flags.no_verify,
        );
        return;
    }

    let tx_id = format!("tx-{}-{}", agent_id, current_unix_seconds());
    let wal = open_and_begin_commit_wal(&ctx.git_dir, &tx_id);

    let materialized = materialize_staged_files(
        ctx,
        &staged_files,
        &final_message,
        human_author.as_deref(),
        (agent_id, cell_id, flags.reset_author),
        (&target_ref, amend_state.as_ref()),
        (
            repo_view.as_ref(),
            cached_index.as_ref(),
            active_head.as_deref(),
        ),
    );
    let sync_ctx = strip_message_file_flags(ctx);
    let detached_head = amend_state
        .as_ref()
        .is_some_and(|state| state.detached_head);
    if has_container {
        let target_git_ref = target_ref.to_git_ref();
        let active_head_sync =
            if !detached_head && find_arg_value(&ctx.args, &["--target"]).is_none() {
                active_head
                    .as_deref()
                    .filter(|head_ref| *head_ref != target_git_ref && !is_protected_trunk(head_ref))
            } else {
                None
            };
        let actor_name = actor.display_name();
        let op_desc = format!("commit: {}", witness.commit_type);
        if let Err(err) = run_container_txn(&ctx.git_dir, |txn| {
            let replacement_indx = if is_linked {
                None
            } else {
                let base_indx = txn.indx()?.clone();
                prepare_committed_native_index(
                    &sync_ctx,
                    (&tx_id, wal.as_ref()),
                    (&staged_files, &materialized.blob_oids, &materialized.modes),
                    cached_index.as_ref(),
                    repo_view.as_ref(),
                    &base_indx,
                )
            };
            let outcome = apply_commit_in_txn(
                txn,
                CommitContainerPatch {
                    target_ref: &target_git_ref,
                    commit_oid: materialized.commit_oid,
                    active_head_sync,
                    detached_head,
                    linked_worktree: is_linked,
                    bypass_audit_ref: None,
                    replacement_indx,
                    actor: &actor_name,
                    description: op_desc,
                },
            );
            Ok(match outcome {
                Ok(()) => fg_native::MutationOutcome::Commit(Ok(())),
                Err(detail) => fg_native::MutationOutcome::Unchanged(Err(detail)),
            })
        }) {
            fail_io("finalize commit container transaction", err);
        }
        if is_linked {
            sync_linked_commit_state(
                &sync_ctx,
                (&tx_id, wal.as_ref()),
                (&staged_files, &materialized.blob_oids, &materialized.modes),
                cached_index.as_ref(),
                repo_view.as_ref(),
                detached_head.then_some(materialized.commit_oid),
            );
        }
        finalize_commit_wal(&tx_id, wal.as_ref(), &target_ref, materialized.commit_oid);
        if let Some(ref grant) = bypass {
            persist_commit_bypass_audit_ref(
                &ctx.git_dir,
                materialized.commit_oid,
                grant,
                &policy,
                &final_message,
            );
        }
    } else {
        if let Some(ref grant) = bypass {
            persist_commit_bypass_audit_ref(
                &ctx.git_dir,
                materialized.commit_oid,
                grant,
                &policy,
                &final_message,
            );
        }
        sync_committed_index_and_container_cached(
            &sync_ctx,
            (&tx_id, wal.as_ref(), &target_ref),
            (
                &staged_files,
                materialized.commit_oid,
                &materialized.blob_oids,
                &materialized.modes,
            ),
            cached_index.as_ref(),
            repo_view.as_ref(),
        );
        if detached_head {
            let ref_store = DiskRefStore::new(&ctx.git_dir);
            if let Err(err) = ref_store.update_head_detached(&materialized.commit_oid) {
                fail_io("advance detached HEAD", err);
            }
        } else {
            advance_head_after_commit(&ctx.git_dir, &target_ref, &materialized.commit_oid);
        }
        record_commit_in_operation_graph(
            ctx,
            &materialized.commit_oid,
            &target_ref,
            &actor,
            &witness,
        );
    }
    record_block_provenance(ctx, &materialized, &staged_files, agent_id, cell_id);
    touch_affected_project_ids(&ctx.git_dir, &affected_projects);
    if let Some(turnover) = audited_turnover {
        let ledger_root = super::repo_view::resolve_work_root(&common_dir);
        let active_tier =
            super::worktree_projection::resolve_active_worktree_record(&ctx.git_dir, &work_root)
                .and_then(|rec| rec.projection_tier)
                .unwrap_or(fg_core::models::ProjectionTier::SystemTrunk);
        super::gate_slice::append_tiered_ledger_sample(
            &ledger_root,
            &materialized.commit_oid,
            turnover,
            active_tier,
            &witness.commit_type,
        );
    }
    super::daemon::daemon_transport::notify_daemon_async_audit(
        &ctx.git_dir,
        Some(&target_ref.to_git_ref()),
    );
    super::pipeline_hooks::dispatch_lifecycle_phase(
        &ctx.git_dir,
        &work_root,
        fg_core::models::HookPhase::PostCommit,
        &target_ref.to_git_ref(),
        &staged_files,
        flags.no_verify,
    );

    output_commit_result(
        ctx,
        &materialized.commit_oid,
        &materialized.tree_oid,
        &policy,
        &actor,
        &witness,
        &staged_files,
    );
}

fn resolve_commit_coordinates(
    ctx: &CliContext,
    branch_floor: &fg_gate::BranchGovernanceFloor,
    _human_author: Option<&str>,
) -> super::fractal_context::ActiveFractalCoordinates {
    match super::fractal_context::ActiveFractalCoordinates::resolve(
        &ctx.git_dir,
        &ctx.args,
        branch_floor,
    ) {
        Ok(coords) => coords,
        Err(coord_err) => {
            // Allow verified human authority seed commits on Tier 0/1 trunks without a cell branch.
            let token_arg = find_arg_value(&ctx.args, &["--token"]);
            let is_authorized_human = verify_human_authority(&ctx.git_dir, token_arg).is_ok();
            let head_branch = super::fractal_context::resolve_head_short_branch(&ctx.git_dir);
            let on_trunk = matches!(
                head_branch.as_deref().and_then(FractalRef::parse),
                Some(FractalRef::SystemTrunk { .. } | FractalRef::Trunk) | None
            );
            let explicit_cell = find_arg_value(&ctx.args, &["--cell"]);
            if is_authorized_human && on_trunk && explicit_cell.is_none() {
                super::fractal_context::ActiveFractalCoordinates {
                    cell_id: "governance".to_owned(),
                    card_id: find_arg_value(&ctx.args, &["--card"]).map(str::to_owned),
                    agent_id: find_arg_value(&ctx.args, &["--agent"])
                        .unwrap_or(fg_core::constants::policy::DEFAULT_AGENT_ID)
                        .to_owned(),
                    head_ref: head_branch.as_deref().and_then(FractalRef::parse),
                    head_short_branch: head_branch,
                    is_legacy_default_cell: false,
                }
            } else {
                reject(CliTag::VERIFY_FAIL, coord_err);
            }
        }
    }
}

/// Resolves default/explicit commit target reference and enforces policy floor invariants.
fn resolve_commit_target_and_policy(
    ctx: &CliContext,
    cell_id: &str,
    branch_floor: &fg_gate::BranchGovernanceFloor,
    active_head: Option<&str>,
    has_container: bool,
) -> (bool, FractalRef, TaxisPolicy) {
    let git_native_default = !has_container
        && !has_taxis_governance_flags(&ctx.args)
        && branch_floor.tier != fg_core::models::BranchEnforcementTier::Strict;
    let policy_name = find_arg_value(&ctx.args, &["--policy"]).unwrap_or(if git_native_default {
        "git-native"
    } else {
        "workspace-strict"
    });
    let explicit_target = find_arg_value(&ctx.args, &["--target"]);
    let target_ref_str = match explicit_target {
        Some(t) => t.to_string(),
        None => {
            let head_ref = active_head
                .map(str::to_owned)
                .unwrap_or_else(|| format!("refs/fractal/cell/{cell_id}/main"));
            engineering_default_target(head_ref, cell_id, !git_native_default)
        }
    };

    let policy = resolve_commit_policy(policy_name);
    if !git_native_default {
        let floor = PolicyFloor::resolve(&ctx.git_dir);
        if let Err(floor_error) = floor.assert_permits(&policy) {
            fg_core::diag_debug!(
                "governance",
                "policy floor refusal under policy '{}': {:?}",
                policy.name,
                floor_error
            );
            let is_diag = fg_core::diagnostics::is_diagnostic_mode();
            reject(
                CliTag::COMMIT_GOVERNANCE_FAIL,
                floor_error.user_display(is_diag),
            );
        }
    }

    let target_ref = match FractalRef::parse(&target_ref_str) {
        Some(fref) => fref,
        None => {
            if branch_floor.tier == BranchEnforcementTier::Strict
                && verify_human_authority(&ctx.git_dir, find_arg_value(&ctx.args, &["--token"]))
                    .is_err()
            {
                if let Err(err) =
                    FractalRef::from_git_ref_checked(&target_ref_str, &branch_floor.spec)
                {
                    reject(CliTag::VERIFY_FAIL, format!("{err}"));
                }
            }
            if let Some(branch) = target_ref_str.strip_prefix("refs/heads/") {
                FractalRef::SystemTrunk {
                    branch: branch.to_string(),
                }
            } else {
                FractalRef::CellMain {
                    cell_id: cell_id.into(),
                }
            }
        }
    };
    if explicit_target.is_some() {
        let human_authorized =
            verify_human_authority(&ctx.git_dir, find_arg_value(&ctx.args, &["--token"])).is_ok();
        if let Err(err) = fg_gate::BranchGuard::check_ref_mutation(
            branch_floor,
            &target_ref_str,
            false,
            human_authorized,
        ) {
            reject(CliTag::AUTHORITY_BREACH, format!("{err}"));
        }
    }

    (git_native_default, target_ref, policy)
}

/// Resolves the committing actor identity and verifies pre-receive target authorization.
fn authorize_commit_actor(
    ctx: &CliContext,
    actor_meta: (bool, &str, &str),
    target_and_policy: (
        &FractalRef,
        &mut TaxisPolicy,
        &fg_gate::BranchGovernanceFloor,
    ),
    repo_view: Option<&super::repo_view::RepoView>,
) -> ActorIdentity {
    let (git_native_default, cell_id, agent_id) = actor_meta;
    let (target_ref, policy, branch_floor) = target_and_policy;
    let human_author = find_arg_value(&ctx.args, &["--human"]).map(String::from);
    let auth_token = find_arg_value(&ctx.args, &["--token"]).map(String::from);

    let authority_secret = human_author.as_deref().map(|_| {
        verify_human_authority(&ctx.git_dir, auth_token.as_deref())
            .unwrap_or_else(|secret_err| reject(CliTag::AUTHORITY_BREACH, format!("{secret_err}")))
    });
    if let Some(secret) = authority_secret.as_ref() {
        policy.authority_secret = Some(secret.clone());
    }
    let actor = if git_native_default {
        let sig = resolve_git_native_signature(ctx, repo_view);
        ActorIdentity::human(sig.name, sig.email, "git-native")
    } else {
        resolve_actor_identity(
            human_author.as_deref(),
            auth_token,
            agent_id,
            cell_id,
            authority_secret.as_ref(),
        )
    };

    // Under `init --dev` (`Native` branch floor), non-trunk `refs/heads/<feature>` branches remain
    // editable without a Strict 5-tier rename while still verifying cell-level policy against CellMain.
    let dev_feature_cell_ref;
    let guard_ref = if branch_floor.tier != BranchEnforcementTier::Strict
        && matches!(target_ref, FractalRef::SystemTrunk { .. })
        && !is_protected_trunk(&target_ref.to_git_ref())
    {
        dev_feature_cell_ref = FractalRef::CellMain {
            cell_id: cell_id.into(),
        };
        &dev_feature_cell_ref
    } else {
        target_ref
    };

    if let Err(auth_err) = PreReceiveGuard::assert_actor_authorized(guard_ref, &actor, policy) {
        reject(
            CliTag::AUTHORITY_BREACH,
            format!(
                "Push to '{}' rejected: {}",
                target_ref.to_git_ref(),
                auth_err
            ),
        );
    }
    fg_core::diag_debug!(
        "pre_receive",
        "authorized actor={} target={}",
        actor.display_name(),
        target_ref.to_git_ref()
    );
    actor
}

pub(super) struct StagedSnapshot {
    pub(super) files: Vec<String>,
    pub(super) staged_index: Option<super::native_index::StagingIndex>,
    pub(super) active_head: Option<String>,
}

pub(super) fn collect_staged_snapshot(
    ctx: &CliContext,
    repo_view: Option<&super::repo_view::RepoView>,
) -> StagedSnapshot {
    let declared = find_all_arg_values(&ctx.args, &["--add"]);
    let loaded_index = match repo_view {
        Some(view) => view.index().ok().flatten(),
        None => super::native_index::StagingIndex::load(&ctx.git_dir)
            .ok()
            .flatten(),
    };
    let active_head = resolve_active_head_ref(&ctx.git_dir, repo_view);
    let stage_zero: Vec<&fg_index::IndexEntry> = loaded_index
        .as_ref()
        .map(|idx| idx.entries_at_stage(IndexStage::Normal).collect())
        .unwrap_or_default();

    let head_tree_opt = repo_view
        .and_then(|v| {
            let (_, oid) = v.effective_head_commit().ok().flatten()?;
            Some((v, oid))
        })
        .and_then(|(v, oid)| super::tree_view::flatten_commit_tree(v, &oid).ok());
    let delta_opt = head_tree_opt
        .as_ref()
        .map(|head_tree| diff_index_entries_against_tree(&stage_zero, head_tree));

    let files = if !declared.is_empty() {
        let mut merged: std::collections::BTreeSet<String> = match delta_opt {
            Some(delta) => delta.into_iter().collect(),
            None => stage_zero.iter().map(|e| e.path.clone()).collect(),
        };
        merged.extend(declared.into_iter().map(str::to_owned));
        merged.into_iter().collect()
    } else if !stage_zero.is_empty() {
        match delta_opt {
            Some(delta) => delta,
            None => stage_zero.iter().map(|e| e.path.clone()).collect(),
        }
    } else if let Some(delta) = delta_opt {
        delta
    } else {
        vec![DEFAULT_COMMIT_FILE.to_string()]
    };

    StagedSnapshot {
        files,
        staged_index: loaded_index,
        active_head,
    }
}

fn diff_index_entries_against_tree(
    stage_zero: &[&fg_index::IndexEntry],
    head_tree: &std::collections::BTreeMap<String, super::tree_view::TreeEntry>,
) -> Vec<String> {
    let staged_paths: std::collections::BTreeSet<&str> =
        stage_zero.iter().map(|entry| entry.path.as_str()).collect();
    stage_zero
        .iter()
        .filter_map(|entry| match head_tree.get(&entry.path) {
            Some(te) if te.oid == entry.oid && te.mode == entry.mode => None,
            _ => Some(entry.path.clone()),
        })
        .chain(
            head_tree
                .keys()
                .filter(|path| !staged_paths.contains(path.as_str()))
                .cloned(),
        )
        .collect()
}

struct HookBlobRequest<'a> {
    ctx: &'a CliContext,
    work_root: &'a Path,
    repo_view: Option<&'a super::repo_view::RepoView>,
    cached_index: Option<&'a super::native_index::StagingIndex>,
    declared_add: &'a [&'a str],
    strict_source_blobs: bool,
}

fn find_stage_zero_entry<'a>(
    entries: &'a [fg_index::IndexEntry],
    path: &str,
) -> Option<&'a fg_index::IndexEntry> {
    let pos = entries.partition_point(|entry| entry.path.as_str() < path);
    entries[pos..]
        .iter()
        .take_while(|entry| entry.path.as_str() == path)
        .find(|entry| entry.stage == IndexStage::Normal)
}

fn collect_staged_hook_blobs(
    staged_files: &[String],
    req: &HookBlobRequest<'_>,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>, String> {
    const MAX_HOOK_BLOB_BYTES: usize = 2 * 1024 * 1024;
    const MAX_TOTAL_HOOK_BYTES: usize = 64 * 1024 * 1024;
    let mut blobs = std::collections::BTreeMap::new();
    let mut total_bytes: usize = 0;
    let index_entries: &[fg_index::IndexEntry] = req
        .cached_index
        .map_or(&[], super::native_index::StagingIndex::entries);
    let fallback_odb = LooseOdb::new(&req.ctx.git_dir);
    let vault_bundle = super::pipeline_hooks::load_vault_hook_bundle(&req.ctx.git_dir);
    let hygiene_caps = vault_bundle
        .hygiene
        .unwrap_or_else(|| fg_core::models::HygieneProfile::Strict.default_capabilities());

    for path in staged_files {
        insert_single_staged_blob(
            path,
            (
                index_entries,
                req,
                &fallback_odb,
                (&vault_bundle.taxonomy, hygiene_caps),
                (MAX_HOOK_BLOB_BYTES, MAX_TOTAL_HOOK_BYTES),
            ),
            (&mut blobs, &mut total_bytes),
        )?;
    }
    Ok(blobs)
}

type HookBlobLookup<'a> = (
    &'a [fg_index::IndexEntry],
    &'a HookBlobRequest<'a>,
    &'a LooseOdb,
    (
        &'a fg_core::models::FileTaxonomyPolicy,
        fg_core::models::HygieneCapabilities,
    ),
    (usize, usize),
);

fn insert_single_staged_blob(
    path: &str,
    lookup: HookBlobLookup<'_>,
    state: (&mut std::collections::BTreeMap<String, Vec<u8>>, &mut usize),
) -> Result<(), String> {
    let (index_entries, req, fallback_odb, (taxonomy, hygiene_caps), (max_bytes, max_total_bytes)) =
        lookup;
    let (out, total_bytes) = state;
    let must_inspect = req.strict_source_blobs
        && fg_gate::auto_audit_hook::is_auditable_or_secret_path_with(path, taxonomy, hygiene_caps);

    if let Some(entry) = find_stage_zero_entry(index_entries, path) {
        if !matches!(
            entry.mode,
            fg_core::models::FileMode::RegularFile | fg_core::models::FileMode::ExecutableFile
        ) {
            return Ok(());
        }
        if let Some(bytes) = read_odb_blob_checked(
            (path, must_inspect),
            (req.repo_view, fallback_odb, &entry.oid),
            max_bytes,
        )? {
            push_hook_blob(
                (path, must_inspect),
                bytes,
                (out, total_bytes, max_total_bytes),
            )?;
        }
        return Ok(());
    }

    let from_worktree = req.declared_add.contains(&path)
        || (req.cached_index.is_none() && path == DEFAULT_COMMIT_FILE);
    if !from_worktree {
        return Ok(());
    }
    if let Ok(full_path) = fg_core::safe_join(req.work_root, path) {
        if let Ok(meta) = std::fs::symlink_metadata(&full_path) {
            if meta.is_file() {
                if meta.len() > max_bytes as u64 {
                    if must_inspect {
                        return Err(format!(
                            "FGT-POL-001: staged auditable/config file '{path}' ({} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance",
                            meta.len()
                        ));
                    }
                    return Ok(());
                }
                if let Ok(bytes) = std::fs::read(&full_path) {
                    push_hook_blob(
                        (path, must_inspect),
                        bytes,
                        (out, total_bytes, max_total_bytes),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn push_hook_blob(
    path_and_strict: (&str, bool),
    bytes: Vec<u8>,
    state: (
        &mut std::collections::BTreeMap<String, Vec<u8>>,
        &mut usize,
        usize,
    ),
) -> Result<(), String> {
    let (path, must_inspect) = path_and_strict;
    let (out, total_bytes, max_total_bytes) = state;
    let next_total = total_bytes.saturating_add(bytes.len());
    if next_total > max_total_bytes {
        if must_inspect {
            return Err(format!(
                "FGT-POL-001: cumulative staged hook payload exceeds {max_total_bytes} B limit on '{path}' under Strict governance"
            ));
        }
        return Ok(());
    }
    *total_bytes = next_total;
    out.insert(path.to_owned(), bytes);
    Ok(())
}

fn read_odb_blob_checked(
    path_and_strict: (&str, bool),
    store_and_oid: (
        Option<&super::repo_view::RepoView>,
        &LooseOdb,
        &fractal_git::Oid,
    ),
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, String> {
    let (path, must_inspect) = path_and_strict;
    let (repo_view, fallback_odb, oid) = store_and_oid;
    if let Some(view) = repo_view {
        if let Ok(Some(sz)) = view.object_size(oid) {
            if sz > max_bytes as u64 {
                if must_inspect {
                    return Err(format!(
                        "FGT-POL-001: staged auditable/config file '{path}' ({sz} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance"
                    ));
                }
                return Ok(None);
            }
        }
        if let Ok(Some((_, shared))) = view.object_shared(oid) {
            if shared.len() > max_bytes {
                if must_inspect {
                    return Err(format!(
                        "FGT-POL-001: staged auditable/config file '{path}' ({} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance",
                        shared.len()
                    ));
                }
                return Ok(None);
            }
            return Ok(Some(shared.as_ref().to_vec()));
        }
    }
    if let Ok(raw) = fg_core::traits::OdbStore::read_object(fallback_odb, oid) {
        if let Ok((_, body)) = fg_core::models::parse_loose_header(&raw) {
            if body.len() > max_bytes {
                if must_inspect {
                    return Err(format!(
                        "FGT-POL-001: staged auditable/config file '{path}' ({} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance",
                        body.len()
                    ));
                }
                return Ok(None);
            }
            return Ok(Some(body.to_vec()));
        }
    }
    Ok(None)
}

/// Resolves the symbolic reference currently pointed to by HEAD.
pub(super) fn resolve_active_head_ref(
    git_dir: &Path,
    repo_view: Option<&super::repo_view::RepoView>,
) -> Option<String> {
    if let Some(view) = repo_view {
        return view.head_symbolic_ref().ok().flatten();
    }
    DiskRefStore::new(git_dir)
        .read_symbolic_ref("HEAD")
        .ok()
        .flatten()
}

/// Materializes blobs, trees, the commit object, and the advanced reference.
pub(super) fn materialize_staged_files(
    ctx: &CliContext,
    staged_files: &[String],
    message: &str,
    human_author: Option<&str>,
    actor_meta: (&str, &str, bool),
    target_and_amend: (&FractalRef, Option<&AmendState>),
    cached: (
        Option<&super::repo_view::RepoView>,
        Option<&super::native_index::StagingIndex>,
        Option<&str>,
    ),
) -> fractal_git::MaterializedCommit {
    let (agent_id, cell_id, reset_author) = actor_meta;
    let (target_ref, amend_state) = target_and_amend;
    let (repo_view, cached_index, active_head) = cached;
    let timestamp_sec = chrono::Utc::now().timestamp();
    let git_native_default =
        !has_native_container(&ctx.git_dir) && !has_taxis_governance_flags(&ctx.args);
    let author = if git_native_default {
        resolve_git_native_signature(ctx, repo_view)
    } else {
        match human_author {
            Some(human_name) => {
                GitSignature::new(human_name, human_email(human_name), timestamp_sec)
            }
            None => GitSignature::for_agent(agent_id, cell_id, timestamp_sec),
        }
    };
    let committer = if git_native_default {
        resolve_commit_committer(ctx, true, human_author, agent_id, cell_id, repo_view)
    } else {
        author.clone()
    };

    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let target_ref_name = target_ref.to_git_ref();
    let odb = LooseOdb::new(&ctx.git_dir);
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    if target_ref_name.starts_with("refs/fractal/cell/")
        && ref_store.get_ref(&target_ref_name).ok().flatten().is_none()
    {
        if let Some(head_ref) = active_head {
            if let Ok(Some(trunk_oid)) = ref_store.get_ref(head_ref) {
                if let Err(seed_err) = ref_store.update_ref(&target_ref_name, &trunk_oid, None) {
                    fail_io("seed cell ref from active HEAD", seed_err);
                }
            }
        }
    }
    let merge_heads = read_merge_heads(&ctx.git_dir);
    let declared_files = find_all_arg_values(&ctx.args, &["--add"]);
    let has_direct_index = declared_files.is_empty()
        && (cached_index.is_some_and(|idx| !idx.entries().is_empty())
            || repo_view.is_some_and(|v| v.effective_head_commit().ok().flatten().is_some()));

    let materialized = if let Some(state) = amend_state {
        materialize_amend_commit(
            ctx,
            &AmendMaterializeSpec {
                odb: &odb,
                state,
                git_dir: &ctx.git_dir,
                declared_files: &declared_files,
                staged_files,
                work_root: &work_root,
                repo_view,
                cached_index,
                message,
                author_override: &author,
                committer: &committer,
                reset_author,
            },
        )
    } else if has_direct_index {
        materialize_from_git_index(
            ctx,
            &odb,
            &GitIndexCommitParams {
                ref_store: &ref_store,
                git_dir: &ctx.git_dir,
                cached_index,
                repo_view,
                message,
                author: &author,
                committer: &committer,
                target_ref: &target_ref_name,
                merge_heads: &merge_heads,
            },
        )
    } else {
        let request = CommitMaterializationRequest {
            files: staged_files.to_vec(),
            work_root: work_root.clone(),
            message: message.to_string(),
            author,
            target_ref: target_ref_name.clone(),
        };
        match write_commit_objects_with_parents(&odb, &ref_store, &request, &merge_heads) {
            Ok(written) => written,
            Err(materialize_err) => fail_io("materialize commit", materialize_err),
        }
    };

    if has_native_container(&ctx.git_dir) {
        return materialized;
    }

    if amend_state.is_some_and(|state| state.detached_head) {
        if let Err(update_err) = ref_store.update_head_detached(&materialized.commit_oid) {
            fail_io("advance detached HEAD", update_err);
        }
        clear_merge_state(&ctx.git_dir, !merge_heads.is_empty());
        return materialized;
    }

    if let Err(update_err) = ref_store.update_ref(
        &target_ref_name,
        &materialized.commit_oid,
        materialized.parent_oid.as_ref(),
    ) {
        fail_io("advance commit reference", update_err);
    }
    if find_arg_value(&ctx.args, &["--target"]).is_none() {
        if let Some(head_ref) = active_head {
            if head_ref != target_ref_name && !is_protected_trunk(head_ref) {
                if let Err(update_err) =
                    ref_store.update_ref(head_ref, &materialized.commit_oid, None)
                {
                    fail_io("sync active branch reference", update_err);
                }
            }
        }
    }
    clear_merge_state(&ctx.git_dir, !merge_heads.is_empty());
    materialized
}
