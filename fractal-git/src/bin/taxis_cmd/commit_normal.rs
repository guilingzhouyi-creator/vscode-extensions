//! Module: taxis_cmd::commit_normal — Git-Equivalent Atomic Commit (`RepoMode::Normal`)
//! File Path: src/bin/taxis_cmd/commit_normal.rs
//! Architecture Role: Executes fast atomic Git-equivalent commits when the repository was
//!   initialized in immutable `RepoMode::Normal`, bypassing strict governance/vault pipelines while
//!   rejecting strict-only coordinate and policy flags fail-closed.

use fg_core::models::current_unix_seconds;
use fractal_git::constants::cli::CliTag;
use fractal_git::{ActorIdentity, FractalRef, TaxisPolicy};

use super::commit::{collect_staged_snapshot, materialize_staged_files, resolve_active_head_ref};
use super::commit_amend::load_amend_state;
use super::commit_flags::{
    append_signoff_trailer, resolve_commit_message_with_flags, strip_message_file_flags,
    CommitCliFlags,
};
use super::commit_identity::unvalidated_witness;
use super::commit_ops::*;
use super::common::{find_arg_value, reject, CliContext};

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
    let is_linked = super::repo_view_locate::is_linked_worktree(&ctx.git_dir);
    let common_dir = super::repo_view_locate::resolve_common_dir(&ctx.git_dir);
    let use_wal = is_linked || !fg_native::container_path(&common_dir).is_file();

    let tx_id = format!("tx-normal-{}", current_unix_seconds());
    let wal = if use_wal {
        open_and_begin_commit_wal(&ctx.git_dir, &tx_id)
    } else {
        None
    };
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

    let actor_name = actor.display_name();
    finalize_native_commit_txn(NativeCommitTxnRequest {
        sync_ctx: &sync_ctx,
        tx_id: &tx_id,
        wal: wal.as_ref(),
        target_ref: &target_ref,
        target_git_ref: &target_git_ref,
        active_head_sync: None,
        commit_oid: materialized.commit_oid,
        detached_head,
        is_linked,
        actor_name: &actor_name,
        description: "commit".to_owned(),
        staged_files: &staged_files,
        blob_oids: &materialized.blob_oids,
        modes: &materialized.modes,
        cached_index: cached_index.as_ref(),
        repo_view: repo_view.as_ref(),
    });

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
