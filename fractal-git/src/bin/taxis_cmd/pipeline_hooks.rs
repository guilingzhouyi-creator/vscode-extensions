//! Module: taxis_cmd::pipeline_hooks — Native 3-Layer & 16-Phase Governance Hook Dispatcher
//! File Path: src/bin/taxis_cmd/pipeline_hooks.rs
//! Architecture Role: Connects Taxis lifecycle operations across all 16 fine-grained `HookPhase`
//!   points to the three-layer `HookPipeline` (Layer 0 invariants -> Layer 1 hygiene-profiled
//!   built-ins -> Layer 2 TXPF v4 constrained custom hooks) and records structured agent telemetry.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-GAT-001`: Three-layer non-bypassable hook governance
//! - `FGT-POL-001`: Sealed TXPF v4 policy vault resolution

use std::path::Path;

use fg_core::models::{
    current_unix_seconds, ActorIdentity, CustomHookRegistry, FileTaxonomyPolicy, HookPhase,
    HygieneCapabilities, LogRetentionPolicy, TaxisPolicy,
};
use fg_gate::hook::DiffBoundsHookInput;
use fg_gate::{HookContext, HookPipeline, HookTier, WorktreeScopeInput};
use fg_storage::{record_structured_op, LogOutcome, LogRecordClass, StructuredOpLogRecord};
use fg_topology::{PolicyVaultState, PolicyVaultStore};
use fractal_git::constants::cli::CliTag;

use super::common::reject;
use super::custom_hook_runner::ConstrainedCustomHookRunner;

/// Resolved TXPF v4 runtime bundle loaded once per lifecycle hook dispatch.
pub(crate) struct ResolvedVaultHookBundle {
    pub(crate) hygiene: Option<HygieneCapabilities>,
    pub(crate) taxonomy: FileTaxonomyPolicy,
    pub(crate) custom_hooks: CustomHookRegistry,
    pub(crate) log_retention: LogRetentionPolicy,
}

fn resolve_vault_hook_bundle_from_state(
    state: PolicyVaultState,
) -> Result<ResolvedVaultHookBundle, String> {
    match state {
        PolicyVaultState::Sealed(loaded) => Ok(ResolvedVaultHookBundle {
            hygiene: Some(loaded.payload.hygiene_policy.effective_capabilities()),
            taxonomy: loaded.payload.file_taxonomy,
            custom_hooks: loaded.payload.custom_hooks,
            log_retention: loaded.payload.log_retention,
        }),
        PolicyVaultState::UninitializedExternal => Ok(ResolvedVaultHookBundle {
            hygiene: None,
            taxonomy: FileTaxonomyPolicy::default(),
            custom_hooks: CustomHookRegistry::default(),
            log_retention: LogRetentionPolicy::default(),
        }),
        PolicyVaultState::MissingAfterInit { expected_path, .. } => Err(format!(
            "FGT-POL-001: policy vault missing after repository initialization ('{}'); run 'taxis policy init' with verified authority to rebuild",
            expected_path.display()
        )),
        PolicyVaultState::TamperedOrCorrupt { path, reason } => Err(format!(
            "FGT-POL-001: policy vault integrity failure at '{}': {reason}",
            path.display()
        )),
    }
}

/// Loads `HygieneCapabilities`, `FileTaxonomyPolicy`, `CustomHookRegistry`, and `LogRetentionPolicy`
/// from `.taxis-policy.txp` (allowing uninitialized external repos while failing closed on missing
/// or tampered vaults).
#[must_use]
pub(crate) fn load_vault_hook_bundle(git_dir: &Path) -> ResolvedVaultHookBundle {
    match resolve_vault_hook_bundle_from_state(PolicyVaultStore::load_state(git_dir)) {
        Ok(bundle) => bundle,
        Err(msg) => reject(CliTag::ERROR, msg),
    }
}

/// Parameter bundle for [`assert_pipeline_approved`] during archive-to-ODB ingestion.
#[cfg(feature = "archive")]
pub struct UnarchiveHookInput<'a> {
    pub git_dir: &'a Path,
    pub source_ref: &'a str,
    pub target_ref: &'a str,
    pub actor: &'a ActorIdentity,
    pub policy: &'a TaxisPolicy,
    pub staged_files: &'a [String],
    pub message: &'a str,
    pub staged_blobs: Option<&'a std::collections::BTreeMap<String, Vec<u8>>>,
}

/// Evaluates both `PreCommit` (Layer 0 + Layer 1 built-ins) and `PreExchange` (vault custom hooks)
/// before materializing an unarchived tree/commit.
#[cfg(feature = "archive")]
pub fn assert_pipeline_approved(input: &UnarchiveHookInput<'_>) {
    let pre_commit_ctx = HookContext {
        phase: HookPhase::PreCommit,
        tier: HookTier::SubToCard,
        source_ref: input.source_ref,
        target_ref: input.target_ref,
        actor: input.actor,
        policy: input.policy,
        hygiene: None,
        taxonomy: None,
        custom_hooks: None,
        staged_files: input.staged_files,
        commit_message: Some(input.message),
        work_root: None,
        staged_blobs: input.staged_blobs,
    };
    assert_pipeline_context_approved_with_repo(
        Some(input.git_dir),
        &pre_commit_ctx,
        None,
        None,
        false,
    );
    let pre_exchange_ctx = HookContext {
        phase: HookPhase::PreExchange,
        ..pre_commit_ctx
    };
    assert_pipeline_context_approved_with_repo(
        Some(input.git_dir),
        &pre_exchange_ctx,
        None,
        None,
        false,
    );
}

/// Repository-aware 3-layer hook dispatcher wiring vault `HygieneProfile`, `FileTaxonomyPolicy`,
/// `CustomHookRegistry`, `ConstrainedCustomHookRunner`, and structured agent op-log recording.
pub fn assert_pipeline_context_approved_with_repo(
    git_dir: Option<&Path>,
    context: &HookContext<'_>,
    diff_bounds: Option<DiffBoundsHookInput>,
    worktree_scope: Option<WorktreeScopeInput>,
    no_verify: bool,
) {
    let bundle = git_dir.map(load_vault_hook_bundle);
    let mut enriched = context.clone();
    if let Some(ref vault) = bundle {
        enriched.hygiene = enriched.hygiene.or(vault.hygiene);
        if enriched.taxonomy.is_none() {
            enriched.taxonomy = Some(&vault.taxonomy);
        }
        if enriched.custom_hooks.is_none() && !vault.custom_hooks.hooks.is_empty() {
            enriched.custom_hooks = Some(&vault.custom_hooks);
        }
    }

    let retention = bundle
        .as_ref()
        .map_or_else(LogRetentionPolicy::default, |b| b.log_retention);
    let runner = git_dir.map(|dir| {
        let work_root = enriched
            .work_root
            .map(Path::to_path_buf)
            .or_else(|| dir.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| Path::new(".").to_path_buf());
        ConstrainedCustomHookRunner::new(dir.to_path_buf(), work_root, retention)
    });

    let pipeline = HookPipeline::with_full_options(diff_bounds, worktree_scope, no_verify);
    let exec_ref = runner
        .as_ref()
        .map(|exec| exec as &dyn fg_gate::CustomHookExecutor);
    if let Err(pipeline_error) = pipeline.assert_phase_approved(&enriched, no_verify, exec_ref) {
        if let Some(dir) = git_dir {
            record_blocked_phase(
                (dir, &retention),
                (enriched.phase.as_str(), enriched.target_ref),
                ("FGT-GAT-001", &pipeline_error.user_display(false)),
            );
        }
        fg_core::diag_debug!(
            "governance",
            "pipeline hook rejected phase '{}': {:?}",
            enriched.phase.as_str(),
            pipeline_error
        );
        let is_diag = fg_core::diagnostics::is_diagnostic_mode();
        let tag = if is_diag {
            CliTag::COMMIT_GOVERNANCE_FAIL
        } else {
            CliTag::ERROR
        };
        reject(
            tag,
            format!(
                "Hook pipeline rejected phase '{}': {}",
                enriched.phase.as_str(),
                pipeline_error.user_display(is_diag)
            ),
        );
    }
}

/// Lightweight fine-grained lifecycle hook trigger for any of the 16 `HookPhase` points.
///
/// Unconditionally enforces the Layer-0 path jail on every touched path even when no custom hooks
/// are registered for `phase`.
pub fn dispatch_lifecycle_phase(
    git_dir: &Path,
    work_root: &Path,
    phase: HookPhase,
    ref_name: &str,
    touched_files: &[String],
    no_verify: bool,
) {
    let bundle = load_vault_hook_bundle(git_dir);
    for touched_path in touched_files {
        if let Err(jail_err) = fg_core::validate_repo_relative_path(touched_path) {
            reject_lifecycle_path_jail(
                (git_dir, &bundle.log_retention),
                (phase, ref_name),
                (touched_path, &jail_err),
            );
        }
    }
    if bundle.custom_hooks.hooks_for_phase(phase).is_empty() {
        return;
    }

    let actor = ActorIdentity::unverified_human("taxis-cli", "cli@taxis.local");
    let policy = TaxisPolicy::git_native();
    let ctx = HookContext {
        phase,
        tier: HookTier::SubToCard,
        source_ref: ref_name,
        target_ref: ref_name,
        actor: &actor,
        policy: &policy,
        hygiene: bundle.hygiene,
        taxonomy: Some(&bundle.taxonomy),
        custom_hooks: Some(&bundle.custom_hooks),
        staged_files: touched_files,
        commit_message: None,
        work_root: Some(work_root),
        staged_blobs: None,
    };
    let runner = ConstrainedCustomHookRunner::new(
        git_dir.to_path_buf(),
        work_root.to_path_buf(),
        bundle.log_retention,
    );
    if let Err(err) = HookPipeline::new().assert_phase_approved(&ctx, no_verify, Some(&runner)) {
        record_blocked_phase(
            (git_dir, &bundle.log_retention),
            (phase.as_str(), ref_name),
            ("FGT-HOOK-CUSTOM", &err.user_display(false)),
        );
        reject(
            CliTag::ERROR,
            format!(
                "lifecycle hook '{}' rejected operation: {}",
                phase.as_str(),
                err.user_display(fg_core::diagnostics::is_diagnostic_mode())
            ),
        );
    }
}

fn record_blocked_phase(
    log_target: (&Path, &LogRetentionPolicy),
    phase_ref: (&str, &str),
    rule_summary: (&str, &str),
) {
    let (git_dir, retention) = log_target;
    let (phase_name, ref_name) = phase_ref;
    let (rule_id, summary) = rule_summary;
    let _ = record_structured_op(
        git_dir,
        retention,
        StructuredOpLogRecord {
            ts_secs: current_unix_seconds(),
            op_id: fg_core::diagnostics::trace_id().to_owned(),
            cmd: phase_name.to_owned(),
            outcome: LogOutcome::Blocked,
            is_mutating: true,
            rule_id: Some(rule_id.to_owned()),
            ref_name: Some(ref_name.to_owned()),
            summary: summary.to_owned(),
            class: LogRecordClass::Anomaly,
        },
    );
}

#[cold]
fn reject_lifecycle_path_jail(
    log_target: (&Path, &LogRetentionPolicy),
    phase_ref: (HookPhase, &str),
    violation: (&str, &dyn std::fmt::Display),
) -> ! {
    let (phase, ref_name) = phase_ref;
    let (touched_path, jail_err) = violation;
    let detail = format!("FGT-GAT-001: Path jail violation for '{touched_path}': {jail_err}");
    record_blocked_phase(
        log_target,
        (phase.as_str(), ref_name),
        ("FGT-GAT-001", &detail),
    );
    reject(
        CliTag::ERROR,
        format!(
            "lifecycle hook '{}' rejected operation: {detail}",
            phase.as_str()
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::resolve_vault_hook_bundle_from_state;
    use fg_topology::PolicyVaultState;
    use std::path::PathBuf;

    #[test]
    fn uninitialized_external_vault_returns_default_bundle() {
        let bundle = resolve_vault_hook_bundle_from_state(PolicyVaultState::UninitializedExternal)
            .expect("external repo without vault should succeed");
        assert!(bundle.hygiene.is_none());
    }

    #[test]
    fn missing_or_tampered_vault_fails_closed() {
        let missing = PolicyVaultState::MissingAfterInit {
            common_dir: PathBuf::from(".taxis"),
            expected_path: PathBuf::from(".taxis/.taxis-policy.txp"),
        };
        let err_missing = match resolve_vault_hook_bundle_from_state(missing) {
            Ok(_) => panic!("missing vault must fail closed"),
            Err(err) => err,
        };
        assert!(err_missing.contains("FGT-POL-001"));

        let tampered = PolicyVaultState::TamperedOrCorrupt {
            path: PathBuf::from(".taxis/.taxis-policy.txp"),
            reason: "HMAC mismatch".to_owned(),
        };
        let err_tampered = match resolve_vault_hook_bundle_from_state(tampered) {
            Ok(_) => panic!("tampered vault must fail closed"),
            Err(err) => err,
        };
        assert!(err_tampered.contains("FGT-POL-001"));
        assert!(err_tampered.contains("HMAC mismatch"));
    }
}
