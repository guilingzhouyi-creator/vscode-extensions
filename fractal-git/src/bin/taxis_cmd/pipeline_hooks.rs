//! Module: taxis_cmd::pipeline_hooks — Native Rust Governance Hook Pipeline Bridge
//! File Path: src/bin/taxis_cmd/pipeline_hooks.rs
//! Architecture Role: Connects Taxis commit and unarchive dispatchers directly to the in-process
//!   Rust [`HookPipeline`] without spawning any external `.git/hooks/*` shell subprocesses.
//! Dependencies & Triggers: Called by `commit.rs` and `unarchive.rs` before durable object writes.
//! Responsibilities: Evaluate tier-governed built-in hooks and map rejections to CLI exit status.
//! Exit Semantics & Design Rationale: Fail-closed in-process Rust evaluation eliminates shell
//!   startup latency, OS-dependent shell fragility, and external hook script execution.

use fg_gate::hook::DiffBoundsHookInput;
use fractal_git::constants::cli::CliTag;
#[cfg(feature = "archive")]
use fractal_git::{ActorIdentity, HookTier, TaxisPolicy};
use fractal_git::{HookContext, HookPipeline};

use super::common::reject;

/// Evaluates the built-in fractal hook pipeline before materializing a commit.
#[cfg(feature = "archive")]
pub fn assert_pipeline_approved(
    source_ref: &str,
    target_ref: &str,
    actor: &ActorIdentity,
    policy: &TaxisPolicy,
    staged_files: &[String],
    message: &str,
) {
    let context = HookContext {
        tier: HookTier::SubToCard,
        source_ref,
        target_ref,
        actor,
        policy,
        staged_files,
        commit_message: Some(message),
    };
    assert_pipeline_context_approved(&context);
}

/// Evaluates the Fractal hook pipeline for an already-constructed hook context.
pub fn assert_pipeline_context_approved(context: &HookContext<'_>) {
    assert_pipeline_context_approved_with_bounds(context, None);
}

/// Evaluates the Fractal hook pipeline with an optional precomputed differential bounds snapshot.
pub fn assert_pipeline_context_approved_with_bounds(
    context: &HookContext<'_>,
    diff_bounds: Option<DiffBoundsHookInput>,
) {
    assert_pipeline_context_approved_with_options(context, diff_bounds, false);
}

/// Evaluates the Fractal hook pipeline with optional differential bounds and `--no-verify` bypass.
pub fn assert_pipeline_context_approved_with_options(
    context: &HookContext<'_>,
    diff_bounds: Option<DiffBoundsHookInput>,
    no_verify: bool,
) {
    let pipeline = HookPipeline::with_options(diff_bounds, no_verify);
    if let Err(pipeline_error) = pipeline.assert_tier_approved(context.tier, context) {
        fg_core::diag_debug!(
            "governance",
            "pipeline hook rejected commit: {:?}",
            pipeline_error
        );
        let is_diag = fg_core::diagnostics::is_diagnostic_mode();
        let display_msg = pipeline_error.user_display(is_diag);
        if is_diag {
            reject(
                CliTag::COMMIT_GOVERNANCE_FAIL,
                format!("Fractal hook pipeline rejected the commit: {display_msg}"),
            );
        } else {
            reject(
                CliTag::ERROR,
                format!("hook pipeline rejected the commit: {display_msg}"),
            );
        }
    }
}
