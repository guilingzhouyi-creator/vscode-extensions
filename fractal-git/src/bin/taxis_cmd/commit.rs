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

use std::fs;
use std::path::Path;

use fg_core::models::{
    current_unix_seconds, AuthoritySecret, BranchEnforcementTier, FileMode, Oid,
};
use fg_core::OdbStore;
use fg_gate::authority::verify_human_authority;
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::RepoDocument;
use fg_storage::commit_materializer::write_commit_objects_with_parents;
use fractal_git::constants::cli::CliTag;
use fractal_git::RefStore;
use fractal_git::{
    ActorIdentity, AgentPushContext, CommitMaterializationRequest, CommitMessageGuard,
    DiskRefStore, FractalRef, GitSignature, LooseOdb, PolicyFloor, PreReceiveGuard, TaxisPolicy,
    ValidatedCommitWitness,
};

use super::commit_amend::{load_amend_state, materialize_amend_commit, AmendState};
use super::commit_flags::{
    append_signoff_trailer, has_taxis_governance_flags, parse_commit_cli_flags,
    resolve_commit_message_with_flags, strip_message_file_flags,
};
pub(crate) use super::commit_ops::verify_project_lease_authorization;
use super::commit_ops::*;
use super::common::{fail_io, find_all_arg_values, find_arg_value, reject, CliContext};

/// Dispatches atomic commit creation with governance and identity checks.
pub fn handle_commit(ctx: &CliContext) {
    let flags = parse_commit_cli_flags(&ctx.args);
    if flags.stage_all {
        super::stage::stage_tracked_for_commit(ctx);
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
    let cached_index = staged_snapshot.git_index;
    let mut cached_doc = staged_snapshot.native_doc;
    let active_head = staged_snapshot
        .active_head
        .or_else(|| resolve_active_head_ref(&ctx.git_dir, cached_doc.as_ref()));

    let (git_native_default, target_ref, mut policy) = resolve_commit_target_and_policy(
        ctx,
        cell_id,
        &branch_floor,
        active_head.as_deref(),
        cached_doc.is_some(),
    );
    let actor = authorize_commit_actor(
        ctx,
        (git_native_default, cell_id, agent_id),
        (&target_ref, &mut policy, &branch_floor),
        repo_view.as_ref(),
    );
    let amend_state = if flags.amend {
        Some(load_amend_state(ctx, &target_ref))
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
    let hook_runner = super::git_hooks::discover(&ctx.git_dir, &work_root);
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

    // Order matters: check an explicit `--bypass-message-guard` grant BEFORE running commit
    // message validation so deliberate audited bypasses skip message rejection cleanly while
    // still running the remaining pipeline checks and recording a durable telemetry audit ref.
    let pre_bypass = resolve_bypass_grant(&ctx.args, git_native_default, &message);
    let initial_witness = if pre_bypass.is_none() {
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
    let pipeline_ctx = fg_gate::HookContext {
        tier: fg_gate::HookTier::SubToCard,
        source_ref: &source_ref,
        target_ref: &target_ref.to_git_ref(),
        actor: &actor,
        policy: &policy,
        staged_files: &staged_files,
        commit_message: if pre_bypass.is_some() {
            None
        } else {
            Some(&message)
        },
    };
    super::git_hooks::assert_pipeline_context_approved(&pipeline_ctx);

    // The witness must describe the message that is actually written, not only the one that entered
    // the hook chain: `prepare-commit-msg` and `commit-msg` may rewrite the text, so a witness
    // captured before them attests to something the repository never stored. The post-hook result
    // is therefore the witness that accompanies the commit. With `--no-verify`, pre-commit and
    // commit-msg hooks are skipped while prepare-commit-msg still runs.
    let final_message = if flags.no_verify {
        super::git_hooks::run_prepare_chain(&hook_runner, &ctx.git_dir, &message, "message")
    } else {
        super::git_hooks::run_commit_chain(&hook_runner, &ctx.git_dir, &message)
    };
    let bypass = resolve_bypass_grant(&ctx.args, git_native_default, &final_message);
    let witness = match &bypass {
        // A recorded bypass skips message validation because that is what the flag promises, and
        // records an audit entry instead. Refusing the commit here while still accepting the flag
        // would leave a governance surface that is visible but inert.
        Some(grant) => {
            record_bypass_audit(grant, &policy, &final_message);
            unvalidated_witness(&final_message, &policy)
        }
        None if final_message == message => initial_witness.unwrap_or_else(|| {
            verify_commit_governance(&final_message, &policy, &staged_files, &work_root)
        }),
        None => verify_commit_governance(&final_message, &policy, &staged_files, &work_root),
    };
    fg_core::diag_debug!(
        "commit",
        "governance witness type={} scope={:?}",
        witness.commit_type,
        witness.scope
    );
    let affected_projects = verify_project_lease_authorization_cached(&ctx.git_dir, &staged_files);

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
    if let Some(ref grant) = bypass {
        persist_commit_bypass_audit_ref(
            &ctx.git_dir,
            materialized.commit_oid,
            grant,
            &policy,
            &final_message,
        );
    }

    let sync_ctx = strip_message_file_flags(ctx);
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
        cached_doc.take(),
    );
    if amend_state
        .as_ref()
        .is_some_and(|state| state.detached_head)
    {
        let ref_store = DiskRefStore::new(&ctx.git_dir);
        if let Err(err) = ref_store.update_head_detached(&materialized.commit_oid) {
            fail_io("advance detached HEAD", err);
        }
    } else {
        advance_head_after_commit(&ctx.git_dir, &target_ref, &materialized.commit_oid);
    }

    super::git_hooks::run_post_hook(&hook_runner, "post-commit", &[]);
    if let Some(ref state) = amend_state {
        super::git_hooks::run_post_rewrite(
            &hook_runner,
            "amend",
            &[(state.amended_oid.to_hex(), materialized.commit_oid.to_hex())],
        );
    }
    record_commit_in_operation_graph(ctx, &materialized.commit_oid, &target_ref, &actor, &witness);
    record_block_provenance(ctx, &materialized, &staged_files, agent_id, cell_id);
    touch_affected_project_ids(&ctx.git_dir, &affected_projects);
    super::daemon::daemon_transport::notify_daemon_async_audit(
        &ctx.git_dir,
        Some(&target_ref.to_git_ref()),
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
                    FractalRef::from_git_ref_checked(&target_ref_str, &branch_floor.spec, true)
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

/// Returns true if the reference designates a protected system trunk (`main`, `master`, `trunk`).
#[inline]
pub(crate) fn is_protected_trunk(ref_name: &str) -> bool {
    let clean = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
    clean == "main" || clean == "master" || clean == "trunk"
}

/// Chooses the destination for a commit that named no `--target`.
///
/// Only two situations get the sandbox treatment, and both are deliberate: the engineering edition,
/// where the product's stated purpose is unattended local work, and a Taxis-governed repository
/// whose HEAD points at a protected trunk.
///
/// A `git-native` repository (no native container) is left alone, because it is not a Taxis
/// governance scenario and redirecting it would be surprising.
///
/// The redirection is *announced* rather than silent. A commit that landed somewhere other than HEAD
/// without saying so would be its own kind of dishonesty, and the reader needs the ref name to find
/// the work afterwards.
fn engineering_default_target(head_ref: String, cell_id: &str, taxis_governed: bool) -> String {
    let edition = fg_core::constants::Edition::CURRENT;
    let is_trunk = is_protected_trunk(&head_ref);
    if !taxis_governed || !is_trunk || edition != fg_core::constants::Edition::Engineering {
        return head_ref;
    }

    let sandbox_ref = format!("refs/fractal/cell/{cell_id}/main");
    fg_core::diag_info!(
        "commit",
        "HEAD '{}' is a protected trunk; landing on sandbox '{}' in the {} edition",
        head_ref,
        sandbox_ref,
        edition.as_str()
    );
    eprintln!(
        "note: HEAD points at the protected trunk '{head_ref}', which requires a human authority token."
    );
    eprintln!("      Committing to sandbox '{sandbox_ref}' instead (engineering edition default).");
    eprintln!(
        "      Pass --target {head_ref} with --human/--token to advance the trunk deliberately."
    );
    sandbox_ref
}

/// Resolves commit governance policy based on requested policy name.
fn resolve_commit_policy(policy_name: &str) -> TaxisPolicy {
    match policy_name {
        "conventional" | "conventional-semantic" => TaxisPolicy::conventional_semantic(),
        "native" | "git-native" => TaxisPolicy::git_native(),
        "rust-strict" => TaxisPolicy::rust_strict(),
        _ => TaxisPolicy::workspace_strict(),
    }
}

/// Constructs actor identity differentiating human authority from agent sub-processes.
pub(crate) fn resolve_actor_identity(
    human_author: Option<&str>,
    auth_token: Option<String>,
    agent_id: &str,
    cell_id: &str,
    authority_secret: Option<&AuthoritySecret>,
) -> ActorIdentity {
    match human_author {
        Some(human_name) => {
            let token = match auth_token {
                Some(presented) if !presented.trim().is_empty() => presented,
                _ => reject(
                    CliTag::AUTHORITY_BREACH,
                    concat!(
                        "--human requires a verified --token; a bare name is a claim, ",
                        "not a credential"
                    ),
                ),
            };
            let secret = authority_secret.unwrap_or_else(|| {
                reject(
                    CliTag::AUTHORITY_BREACH,
                    concat!(
                        "--human requires a configured authority secret; set ",
                        "TAXIS_AUTHORITY_SECRET or core.authoritysecret"
                    ),
                )
            });
            let identity = ActorIdentity::human(human_name, human_email(human_name), token);
            identity
                .verify_authority(Some(secret), current_unix_seconds())
                .unwrap_or_else(|verify_err| {
                    reject(
                        CliTag::AUTHORITY_BREACH,
                        format!("--token rejected: {verify_err}"),
                    )
                });
            identity
        }
        None => ActorIdentity::agent(AgentPushContext {
            agent_uid: agent_id.into(),
            cell_id: cell_id.into(),
            role: "worker".into(),
            is_force_push: false,
        }),
    }
}
/// Derives the corporate email address for a human author name.
fn human_email(human_name: &str) -> String {
    format!(
        "{}@company.internal",
        human_name.to_lowercase().replace(' ', ".")
    )
}

/// A recorded decision to skip commit-message validation.
///
/// Constructed only by [`resolve_bypass_grant`], so the presence of this value is itself the proof
/// that a reason was supplied. Callers cannot fabricate one from the argument vector.
pub(crate) struct BypassGrant {
    /// Why the message contract could not be met, as supplied by the author.
    reason: String,
    /// Opaque digest of the skipped message, so the audit entry names what was skipped without
    /// copying the text into a governance record.
    message_digest: String,
}

/// Resolves a bypass grant from the argument vector, rejecting an unexplained one.
///
/// A bypass is legitimate when it is deliberate and recorded. Without a reason the call is
/// indistinguishable from an accident, so it is refused rather than honoured.
///
/// The grant is only resolvable in governance mode. Under a native-format repository there is no
/// message contract to skip, so the flag would imply an exemption that does not exist.
fn resolve_bypass_grant(
    args: &[String],
    git_native_default: bool,
    message: &str,
) -> Option<BypassGrant> {
    if !args.iter().any(|arg| arg == "--bypass-message-guard") {
        return None;
    }
    let reason = find_arg_value(args, &["--reason"])
        .map(str::trim)
        .unwrap_or_default();
    if reason.chars().count() < 10 {
        reject(
            CliTag::COMMIT_GOVERNANCE_FAIL,
            concat!(
                "--bypass-message-guard requires --reason with at least 10 characters. ",
                "A message guard exception must state why the contract cannot be met."
            ),
        );
    }
    if git_native_default {
        reject(
            CliTag::COMMIT_GOVERNANCE_FAIL,
            concat!(
                "--bypass-message-guard applies only to a governed repository; ",
                "a native-format repository has no message contract to exempt."
            ),
        );
    }
    Some(BypassGrant {
        reason: reason.to_string(),
        message_digest: fg_core::crypto::sm3_hash(message.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    })
}

/// Writes a durable blob receipt and telemetry ref `refs/fractal/telemetry/commit-bypass/<oid>`.
fn persist_commit_bypass_audit_ref(
    git_dir: &Path,
    commit_oid: Oid,
    grant: &BypassGrant,
    policy: &TaxisPolicy,
    message: &str,
) {
    let payload = serde_json::json!({
        "rule": fg_core::constants::rules::RULE_FGT_MSG_011,
        "commit": commit_oid.to_hex(),
        "policy": policy.name,
        "tier": policy.enforcement_tier(),
        "reason": grant.reason,
        "message_digest": grant.message_digest,
        "message_chars": message.chars().count(),
        "recorded_at": current_unix_seconds(),
    });
    let serialized = match serde_json::to_vec_pretty(&payload) {
        Ok(bytes) => bytes,
        Err(err) => reject(
            CliTag::ERROR,
            format!("serialize commit bypass audit receipt: {err}"),
        ),
    };
    let odb = LooseOdb::new(git_dir);
    let receipt_oid = match odb.write_object("blob", &serialized) {
        Ok(oid) => oid,
        Err(err) => fail_io("write commit bypass audit blob", err),
    };
    let audit_ref = FractalRef::CommitBypassAudit { commit_oid }.to_git_ref();
    let ref_store = DiskRefStore::new(git_dir);
    if let Err(err) = ref_store.update_ref(&audit_ref, &receipt_oid, Some(&Oid::ZERO)) {
        fail_io("write commit bypass audit ref", err);
    }
}

/// Appends the bypass decision to the telemetry audit ledger.
///
/// The entry is written as a durable diagnostic event rather than only to the terminal: a bypass
/// that leaves no trace is indistinguishable from a gate that never ran. Failure to record is
/// reported but does not abort the commit, because the commit itself has already been decided and
/// losing the audit line should not silently turn into a failed operation the user cannot explain.
fn record_bypass_audit(grant: &BypassGrant, policy: &TaxisPolicy, message: &str) {
    fg_core::diagnostics::record_event(
        fg_core::diagnostics::LogLevel::Warn,
        "taxis::gate",
        "commit_guard_bypass",
        &format!(
            "{}: commit message guard bypassed under policy '{}': {}",
            fg_core::constants::rules::RULE_FGT_MSG_011,
            policy.name,
            grant.reason
        ),
        Some(fg_core::constants::rules::RULE_FGT_MSG_011),
        Some(serde_json::json!({
            "policy": policy.name,
            "tier": policy.enforcement_tier(),
            "reason": grant.reason,
            "message_digest": grant.message_digest,
            "message_chars": message.chars().count(),
        })),
    );
}

/// Builds the witness for a commit whose message validation was deliberately skipped.
///
/// The `commit_type` is recorded as `"bypassed"` rather than as the message's apparent conventional
/// type. A witness that looked identical to a validated one would make a skipped check
/// indistinguishable from a passed one in every downstream consumer, including the commit output.
fn unvalidated_witness(message: &str, _policy: &TaxisPolicy) -> ValidatedCommitWitness {
    let header = message.lines().next().unwrap_or_default().trim();
    ValidatedCommitWitness::new(
        "bypassed",
        None,
        header,
        message.trim().chars().count(),
        std::collections::HashMap::new(),
        message,
    )
}

/// Resolves the committer signature used for commit headers and `--signoff`.
fn resolve_commit_committer(
    ctx: &CliContext,
    git_native_default: bool,
    human_author: Option<&str>,
    agent_id: &str,
    cell_id: &str,
    repo_view: Option<&super::repo_view::RepoView>,
) -> GitSignature {
    let timestamp_sec = chrono::Utc::now().timestamp();
    if git_native_default {
        if let Some(view) = repo_view {
            return super::index_plumbing::resolve_git_signature(
                view,
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL",
                "GIT_COMMITTER_DATE",
            );
        }
        if let Ok(view) = super::repo_view::RepoView::open(ctx) {
            return super::index_plumbing::resolve_git_signature(
                &view,
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL",
                "GIT_COMMITTER_DATE",
            );
        }
        return resolve_git_native_signature(ctx, repo_view);
    }
    match human_author {
        Some(human_name) => GitSignature::new(human_name, human_email(human_name), timestamp_sec),
        None => GitSignature::for_agent(agent_id, cell_id, timestamp_sec),
    }
}

/// Resolves author signature from Git environment variables or `.git/config`.
fn resolve_git_native_signature(
    ctx: &CliContext,
    repo_view: Option<&super::repo_view::RepoView>,
) -> GitSignature {
    if let Some(view) = repo_view {
        return super::index_plumbing::resolve_git_signature(
            view,
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_AUTHOR_DATE",
        );
    }
    if let Ok(view) = super::repo_view::RepoView::open(ctx) {
        return super::index_plumbing::resolve_git_signature(
            &view,
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_AUTHOR_DATE",
        );
    }
    GitSignature::new("Taxis User", "taxis@local", current_unix_seconds())
}

struct StagedSnapshot {
    files: Vec<String>,
    git_index: Option<fg_index::GitIndex>,
    native_doc: Option<RepoDocument>,
    active_head: Option<String>,
}

/// Collects every path the caller declares as part of this commit, or reads changed paths from index.
#[allow(dead_code)]
pub(crate) fn collect_staged_files(ctx: &CliContext) -> Vec<String> {
    collect_staged_snapshot(ctx, None).files
}

fn collect_staged_snapshot(
    ctx: &CliContext,
    repo_view: Option<&super::repo_view::RepoView>,
) -> StagedSnapshot {
    let declared = find_all_arg_values(&ctx.args, &["--add"]);
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let mut files = std::collections::BTreeSet::new();
    let mut index_entries: std::collections::BTreeMap<String, (Oid, FileMode)> =
        std::collections::BTreeMap::new();

    let index_file = ctx.git_dir.join("index");
    let loaded_index = fg_index::GitIndex::load(&index_file).ok();
    if let Some(ref git_index) = loaded_index {
        for e in git_index.entries() {
            if work_root.join(&e.path).exists() {
                files.insert(e.path.clone());
                index_entries.insert(e.path.clone(), (e.oid, e.mode));
            }
        }
    }

    let container_path = fg_native::container_path(&ctx.git_dir);
    let loaded_doc = RepoDocument::load(&container_path).ok();
    if let Some(ref doc) = loaded_doc {
        for e in doc.indx.entries() {
            if work_root.join(&e.path).exists() {
                files.insert(e.path.clone());
                index_entries
                    .entry(e.path.clone())
                    .or_insert((e.oid, e.mode));
            }
        }
    }

    let active_head = resolve_active_head_ref(&ctx.git_dir, loaded_doc.as_ref());

    if !declared.is_empty() {
        for path in declared {
            files.insert(path.to_string());
        }
        return StagedSnapshot {
            files: files.into_iter().collect(),
            git_index: loaded_index,
            native_doc: loaded_doc,
            active_head,
        };
    }

    if !index_entries.is_empty() {
        let owned_view;
        let view_ref = match repo_view {
            Some(v) => Some(v),
            None => {
                owned_view = super::repo_view::RepoView::open(ctx).ok();
                owned_view.as_ref()
            }
        };
        if let Some(view) = view_ref {
            if let Ok(Some((_, head_oid))) = view.effective_head_commit() {
                if let Ok(head_tree) = super::tree_view::flatten_commit_tree(view, &head_oid) {
                    let changed: Vec<String> = index_entries
                        .iter()
                        .filter_map(|(path, (oid, mode))| match head_tree.get(path) {
                            Some(te) if te.oid == *oid && te.mode == *mode => None,
                            _ => Some(path.clone()),
                        })
                        .collect();
                    if !changed.is_empty() {
                        return StagedSnapshot {
                            files: changed,
                            git_index: loaded_index,
                            native_doc: loaded_doc,
                            active_head,
                        };
                    }
                }
            }
        }
    }

    let resolved_files = if !files.is_empty() {
        files.into_iter().collect()
    } else {
        vec![DEFAULT_COMMIT_FILE.to_string()]
    };
    StagedSnapshot {
        files: resolved_files,
        git_index: loaded_index,
        native_doc: loaded_doc,
        active_head,
    }
}

/// Resolves the symbolic reference currently pointed to by HEAD.
fn resolve_active_head_ref(git_dir: &Path, cached_doc: Option<&RepoDocument>) -> Option<String> {
    let head_file = git_dir.join("HEAD");
    if let Ok(content) = fs::read_to_string(&head_file) {
        let trimmed = content.trim();
        if let Some(target) = trimmed.strip_prefix("ref:") {
            return Some(target.trim().to_string());
        }
    }
    if let Some(doc) = cached_doc {
        if let NativeHeadState::Symbolic { ref target } = doc.head {
            return Some(target.clone());
        }
        return None;
    }
    let container_path = fg_native::container_path(git_dir);
    if let Ok(doc) = RepoDocument::load(&container_path) {
        if let NativeHeadState::Symbolic { target } = doc.head {
            return Some(target);
        }
    }
    None
}

/// Verifies commit message against policy constraints, exiting on failure.
fn verify_commit_governance(
    message: &str,
    policy: &TaxisPolicy,
    staged_files: &[String],
    work_root: &Path,
) -> ValidatedCommitWitness {
    // Declaration anchoring compares the verification text against the symbols the staged files
    // actually declare, so the candidates are collected here where the working tree is reachable.
    let candidates = collect_staged_symbols(staged_files, work_root);
    match CommitMessageGuard::parse_and_verify_with_symbols(
        message,
        policy,
        Some(staged_files),
        &candidates,
    ) {
        Ok(commit_witness) => commit_witness,
        Err(gov_err) => {
            fg_core::diag_debug!(
                "governance",
                "commit governance rejection under policy '{}': {:?}",
                policy.name,
                gov_err
            );
            let is_diag = fg_core::diagnostics::is_diagnostic_mode();
            let display_msg = gov_err.user_display(is_diag);
            if is_diag {
                reject(
                    CliTag::COMMIT_GOVERNANCE_FAIL,
                    format!(
                        "Commit message rejected by Taxis policy '{}':\n{}",
                        policy.name, display_msg
                    ),
                );
            } else {
                reject(
                    CliTag::ERROR,
                    format!("commit message rejected:\n{display_msg}"),
                );
            }
        }
    }
}

/// Collects declaration symbols from the staged files that are readable as text.
///
/// A binary or unreadable file simply contributes nothing; the anchor check then sees whatever the
/// rest of the change introduced. It never fails on a read: a message complaint is the actionable
/// signal, an I/O error mid-gate is not.
fn collect_staged_symbols(
    staged_files: &[String],
    work_root: &Path,
) -> Vec<fg_gate::commit_guard::declaration::CandidateSymbol> {
    let mut candidates = Vec::new();
    for path in staged_files {
        let lower = path.to_lowercase();
        let is_source = [".rs", ".ts", ".gd", ".js"]
            .iter()
            .any(|extension| lower.ends_with(extension));
        if !is_source {
            continue;
        }
        let Ok(content) = fs::read_to_string(work_root.join(path)) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().collect();
        for symbol in
            fg_gate::commit_guard::declaration::extract_candidate_symbols_from_lines(&lines)
        {
            if !candidates.iter().any(
                |existing: &fg_gate::commit_guard::declaration::CandidateSymbol| {
                    existing.name == symbol.name
                },
            ) {
                candidates.push(symbol);
            }
        }
    }
    candidates
}

/// Materializes blobs, trees, the commit object, and the advanced reference.
fn materialize_staged_files(
    ctx: &CliContext,
    staged_files: &[String],
    message: &str,
    human_author: Option<&str>,
    actor_meta: (&str, &str, bool),
    target_and_amend: (&FractalRef, Option<&AmendState>),
    cached: (
        Option<&super::repo_view::RepoView>,
        Option<&fg_index::GitIndex>,
        Option<&str>,
    ),
) -> fractal_git::MaterializedCommit {
    let (agent_id, cell_id, reset_author) = actor_meta;
    let (target_ref, amend_state) = target_and_amend;
    let (repo_view, cached_index, active_head) = cached;
    let timestamp_sec = chrono::Utc::now().timestamp();
    let git_native_default = !fg_native::container_path(&ctx.git_dir).is_file()
        && !has_taxis_governance_flags(&ctx.args);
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
        if let Some(view) = repo_view {
            super::index_plumbing::resolve_git_signature(
                view,
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL",
                "GIT_COMMITTER_DATE",
            )
        } else {
            super::repo_view::RepoView::open(ctx)
                .map(|view| {
                    super::index_plumbing::resolve_git_signature(
                        &view,
                        "GIT_COMMITTER_NAME",
                        "GIT_COMMITTER_EMAIL",
                        "GIT_COMMITTER_DATE",
                    )
                })
                .unwrap_or_else(|_| author.clone())
        }
    } else {
        author.clone()
    };

    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let target_ref_name = target_ref.to_git_ref();
    let odb = LooseOdb::new(&ctx.git_dir);
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    let hook_runner = super::git_hooks::discover(&ctx.git_dir, &work_root);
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
    let previous_head = ref_store.get_ref("HEAD").ok().flatten();
    let merge_heads = read_merge_heads(&ctx.git_dir);
    let declared_files = find_all_arg_values(&ctx.args, &["--add"]);
    let index_file = ctx.git_dir.join("index");

    let materialized = if let Some(state) = amend_state {
        materialize_amend_commit(
            ctx,
            &odb,
            state,
            (&index_file, &declared_files, staged_files, &work_root),
            (message, &author, &committer, reset_author),
        )
    } else if declared_files.is_empty() && index_file.is_file() {
        materialize_from_git_index(
            ctx,
            &odb,
            &GitIndexCommitParams {
                ref_store: &ref_store,
                index_file: &index_file,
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

    if amend_state.is_some_and(|state| state.detached_head) {
        let head_rows = [super::git_hooks::ReferenceUpdate {
            previous: previous_head,
            next: materialized.commit_oid.to_hex(),
            name: "HEAD".to_string(),
        }];
        if !super::git_hooks::run_reference_transaction(&hook_runner, "preparing", &head_rows)
            || !super::git_hooks::run_reference_transaction(&hook_runner, "prepared", &head_rows)
        {
            let _ =
                super::git_hooks::run_reference_transaction(&hook_runner, "aborted", &head_rows);
            reject(
                CliTag::ERROR,
                "reference-transaction hook rejected the commit reference update",
            );
        }
        if let Err(update_err) = ref_store.update_head_detached(&materialized.commit_oid) {
            let _ =
                super::git_hooks::run_reference_transaction(&hook_runner, "aborted", &head_rows);
            fail_io("advance detached HEAD", update_err);
        }
        let _ = super::git_hooks::run_reference_transaction(&hook_runner, "committed", &head_rows);
        clear_merge_state(&ctx.git_dir, !merge_heads.is_empty());
        return materialized;
    }

    let branch_update = super::git_hooks::ReferenceUpdate {
        previous: materialized.parent_oid,
        next: materialized.commit_oid.to_hex(),
        name: target_ref_name.clone(),
    };
    let mut head_update: Vec<super::git_hooks::ReferenceUpdate> = Vec::new();
    if active_head == Some(target_ref_name.as_str()) {
        head_update.push(super::git_hooks::ReferenceUpdate {
            previous: previous_head,
            next: materialized.commit_oid.to_hex(),
            name: "HEAD".to_string(),
        });
    }
    if !super::git_hooks::run_reference_transaction(&hook_runner, "preparing", &head_update) {
        let _ = super::git_hooks::run_reference_transaction(&hook_runner, "aborted", &head_update);
        reject(
            CliTag::ERROR,
            "reference-transaction hook rejected the commit reference update",
        );
    }
    let branch_rows = std::slice::from_ref(&branch_update);
    if !super::git_hooks::run_reference_transaction(&hook_runner, "prepared", branch_rows) {
        let _ = super::git_hooks::run_reference_transaction(&hook_runner, "aborted", branch_rows);
        reject(
            CliTag::ERROR,
            "reference-transaction hook rejected the commit reference update",
        );
    }
    if let Err(update_err) = ref_store.update_ref(
        &target_ref_name,
        &materialized.commit_oid,
        materialized.parent_oid.as_ref(),
    ) {
        let _ = super::git_hooks::run_reference_transaction(&hook_runner, "aborted", branch_rows);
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
    let _ = super::git_hooks::run_reference_transaction(&hook_runner, "committed", branch_rows);
    clear_merge_state(&ctx.git_dir, !merge_heads.is_empty());
    materialized
}
