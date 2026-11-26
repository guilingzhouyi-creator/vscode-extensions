//! Module: taxis_cmd::commit_normal — Git-Equivalent Atomic Commit (`RepoMode::Normal`)
//! File Path: src/bin/taxis_cmd/commit_normal.rs
//! Architecture Role: Executes fast atomic Git-equivalent commits when the repository was
//!   initialized in immutable `RepoMode::Normal`, bypassing strict governance/vault pipelines while
//!   rejecting strict-only coordinate and policy flags fail-closed.

use fg_core::models::current_unix_seconds;
use fractal_git::constants::cli::CliTag;
use fractal_git::{ActorIdentity, DiskRefStore, FractalRef, TaxisPolicy};

use super::commit::{collect_staged_snapshot, materialize_staged_files, resolve_active_head_ref};
use super::commit_amend::load_amend_state;
use super::commit_flags::{
    append_signoff_trailer, resolve_commit_message_with_flags, strip_message_file_flags,
    CommitCliFlags,
};
use super::commit_identity::unvalidated_witness;
use super::commit_ops::*;
use super::common::{fail_io, find_arg_value, reject, CliContext};
use super::container_transaction::{apply_commit_in_txn, run_container_txn, CommitContainerPatch};

/// Executes a Git-equivalent atomic commit without strict governance when initialized in `RepoMode::Normal`.
pub(super) fn handle_normal_mode_commit(ctx: &CliContext, flags: &CommitCliFlags<'_>) {
    for strict_flag in [
        "--card",
        "--cell",
        "--agent",
        "--human",
        "--token",
        "--policy",
        "--bypass-message-guard",
        "--bypass-reason",
    ] {
        if ctx.args.iter().any(|arg| {
            arg == strict_flag
                || arg
                    .strip_prefix(strict_flag)
                    .is_some_and(|rest| rest.starts_with('='))
        }) {
            super::repo_mode::assert_strict_mode_or_reject(&ctx.git_dir, strict_flag);
        }
    }

    let repo_view = super::repo_view::RepoView::open(ctx).ok();
    let staged_snapshot = collect_staged_snapshot(ctx, repo_view.as_ref());
    let staged_files = staged_snapshot.files;
    let cached_index = staged_snapshot.staged_index;
    let active_head = staged_snapshot
        .active_head
        .or_else(|| resolve_active_head_ref(&ctx.git_dir, repo_view.as_ref()));
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let amend_state = if flags.amend {
        let head_ref_str = active_head.as_deref().unwrap_or("refs/heads/main");
        let parsed = FractalRef::parse(head_ref_str).unwrap_or(FractalRef::SystemTrunk {
            branch: head_ref_str
                .strip_prefix("refs/heads/")
                .unwrap_or("main")
                .to_owned(),
        });
        Some(load_amend_state(ctx, &parsed, repo_view.as_ref()))
    } else {
        None
    };

    if flags.message.is_none() && flags.msg_file.is_none() && amend_state.is_none() {
        reject(
            CliTag::ERROR,
            "Aborting commit due to empty commit message (pass -m <message> or -F <file>).",
        );
    }

    let raw_message = resolve_commit_message_with_flags(
        &ctx.args,
        flags,
        "normal",
        &work_root,
        amend_state
            .as_ref()
            .map(|state| state.record.message.as_str()),
    );
    if raw_message.trim().is_empty() {
        reject(
            CliTag::ERROR,
            "Aborting commit due to empty commit message.",
        );
    }
    let final_message = if flags.signoff {
        let signer =
            resolve_commit_committer(ctx, true, None, "git-user", "default", repo_view.as_ref());
        append_signoff_trailer(&raw_message, &signer.name, &signer.email)
    } else {
        raw_message
    };

    let target_ref_str = find_arg_value(&ctx.args, &["--target"])
        .map(str::to_owned)
        .or(active_head.clone())
        .unwrap_or_else(|| "refs/heads/main".to_owned());
    let target_ref = FractalRef::parse(&target_ref_str).unwrap_or_else(|| {
        let short = target_ref_str
            .strip_prefix("refs/heads/")
            .unwrap_or(target_ref_str.as_str());
        FractalRef::SystemTrunk {
            branch: short.to_owned(),
        }
    });

    let sig = resolve_git_native_signature(ctx, repo_view.as_ref());
    let actor = ActorIdentity::human(sig.name, sig.email, "git-native");
    let policy = TaxisPolicy::git_native();
    let witness = unvalidated_witness(&final_message, &policy);
    let target_git_ref = target_ref.to_git_ref();
    let source_ref = active_head
        .clone()
        .unwrap_or_else(|| target_git_ref.clone());
    let has_opt_in_vault = match fg_topology::PolicyVaultStore::load_state(&ctx.git_dir) {
        fg_topology::PolicyVaultState::Sealed(loaded) => {
            let hygiene_caps = loaded.payload.hygiene_policy.effective_capabilities();
            let pipeline_ctx = fg_gate::HookContext {
                phase: fg_core::models::HookPhase::PreCommit,
                tier: fg_gate::HookTier::SubToCard,
                source_ref: &source_ref,
                target_ref: &target_git_ref,
                actor: &actor,
                policy: &policy,
                hygiene: Some(hygiene_caps),
                taxonomy: Some(&loaded.payload.file_taxonomy),
                custom_hooks: Some(&loaded.payload.custom_hooks),
                staged_files: &staged_files,
                commit_message: Some(&final_message),
                work_root: Some(&work_root),
                staged_blobs: None,
            };
            super::pipeline_hooks::assert_pipeline_context_approved_with_repo(
                Some(&ctx.git_dir),
                &pipeline_ctx,
                None,
                None,
                flags.no_verify,
            );
            true
        }
        fg_topology::PolicyVaultState::UninitializedExternal => false,
        fg_topology::PolicyVaultState::MissingAfterInit { expected_path, .. } => reject(
            CliTag::ERROR,
            format!(
                "hidden policy vault '{}' is missing after init",
                expected_path.display()
            ),
        ),
        fg_topology::PolicyVaultState::TamperedOrCorrupt { path, reason } => reject(
            CliTag::AUTHORITY_BREACH,
            format!(
                "hidden policy vault '{}' failed HMAC-SM3 integrity check ({reason})",
                path.display()
            ),
        ),
    };
    let common_dir = super::repo_view_locate::resolve_common_dir(&ctx.git_dir);
    let is_linked = super::repo_view_locate::is_linked_worktree(&ctx.git_dir);
    let has_container = fg_native::container_path(&common_dir).is_file();

    let tx_id = format!("tx-normal-{}", current_unix_seconds());
    let wal = open_and_begin_commit_wal(&ctx.git_dir, &tx_id);
    let materialized = materialize_staged_files(
        ctx,
        &staged_files,
        &final_message,
        None,
        ("git-user", "default", flags.reset_author),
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
        let actor_name = actor.display_name();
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
                    active_head_sync: None,
                    detached_head,
                    linked_worktree: is_linked,
                    bypass_audit_ref: None,
                    replacement_indx,
                    actor: &actor_name,
                    description: "commit".to_owned(),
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
    } else {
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
    }

    if has_opt_in_vault {
        super::pipeline_hooks::dispatch_lifecycle_phase(
            &ctx.git_dir,
            &work_root,
            fg_core::models::HookPhase::PostCommit,
            &target_git_ref,
            &staged_files,
            flags.no_verify,
        );
    }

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
