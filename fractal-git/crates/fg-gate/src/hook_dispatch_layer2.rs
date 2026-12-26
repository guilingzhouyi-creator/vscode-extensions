//! Module: fg-gate::hook_dispatch_layer2 — Layer-2 Vault Custom Hook Scheduler
//! File Path: crates/fg-gate/src/hook_dispatch_layer2.rs
//! Architecture Role: Executes vault-registered Layer-2 custom hooks (`InProcessDeclarative`,
//!   `ConstrainedCommand`, `WasmReserved`) after Layer-0 invariants and Layer-1 built-in hooks.

use std::time::Instant;

use fg_core::error::FractalResult;
use fg_core::models::{
    CustomHookRegistry, CustomHookRuntime, CustomHookSpec, FileTaxonomyPolicy, HookPhase,
    HookTierFilter,
};

use super::{
    elapsed_us, evaluate_declarative_hook, make_hook_run_record, CustomHookExecutor, HookRunRecord,
    MatchedHookFile,
};
use crate::hook::{HookContext, HookTier, HookVerdict};
use crate::hook_dispatch_eval::{
    apply_failure_mode, custom_hook_has_file_filter, filter_files_for_custom_hook,
    preclassify_staged_files,
};

pub(super) fn evaluate_layer2_hooks(
    dispatch_input: (&CustomHookRegistry, &HookContext<'_>, bool),
    executor: Option<&dyn CustomHookExecutor>,
    records: &mut Vec<HookRunRecord>,
) -> FractalResult<(bool, bool)> {
    let (registry, ctx, no_verify) = dispatch_input;
    let specs = collect_custom_hooks_for_context(registry, ctx);
    if specs.is_empty() {
        return Ok((false, false));
    }
    let default_taxonomy = FileTaxonomyPolicy::default();
    let preclassified = preclassify_staged_files(
        ctx,
        ctx.taxonomy.unwrap_or(&default_taxonomy),
        ctx.effective_hygiene(),
    );
    let mut matched_files = Vec::with_capacity(preclassified.len());
    let (mut blocked, mut quarantine_requested) = (false, false);

    for spec in specs {
        if !tier_filter_matches(spec.tier_filter, ctx.tier) {
            continue;
        }
        if no_verify && spec.allow_no_verify_skip {
            records.push(make_skip_record(&spec.id, "skipped via --no-verify"));
            continue;
        }
        filter_files_for_custom_hook(spec, &preclassified, &mut matched_files);
        if custom_hook_has_file_filter(spec) && matched_files.is_empty() {
            records.push(make_skip_record(
                &spec.id,
                "no staged files matched taxonomy/extension filter",
            ));
            continue;
        }
        let started = Instant::now();
        let raw = run_custom_hook_runtime(spec, ctx, (&matched_files, executor))?;
        let (verdict, req_quarantine) = apply_failure_mode(ctx.phase, spec.failure_mode, raw);
        quarantine_requested |= req_quarantine;
        blocked |= !verdict.is_passing();
        records.push(make_hook_run_record(
            &spec.id,
            2,
            (verdict, elapsed_us(started)),
        ));
    }
    Ok((blocked, quarantine_requested))
}

fn collect_custom_hooks_for_context<'a>(
    registry: &'a CustomHookRegistry,
    ctx: &HookContext<'_>,
) -> Vec<&'a CustomHookSpec> {
    let include_commit_msg = ctx.phase == HookPhase::PreCommit && ctx.commit_message.is_some();
    let mut specs: Vec<&CustomHookSpec> = registry
        .hooks
        .iter()
        .filter(|s| {
            s.enabled
                && (s.phase == ctx.phase || (include_commit_msg && s.phase == HookPhase::CommitMsg))
        })
        .collect();
    specs.sort_by(|l, r| (l.priority, l.id.as_str()).cmp(&(r.priority, r.id.as_str())));
    specs
}

fn run_custom_hook_runtime(
    spec: &CustomHookSpec,
    ctx: &HookContext<'_>,
    exec_ctx: (&[MatchedHookFile], Option<&dyn CustomHookExecutor>),
) -> FractalResult<HookVerdict> {
    let (matched_files, executor) = exec_ctx;
    match &spec.runtime {
        CustomHookRuntime::InProcessDeclarative { .. } => {
            Ok(evaluate_declarative_hook(spec, ctx, matched_files))
        }
        CustomHookRuntime::ConstrainedCommand { .. } => match executor {
            Some(runner) => runner.execute_constrained_command(spec, ctx, matched_files),
            None => Ok(block_runtime_unavailable(false)),
        },
        CustomHookRuntime::WasmReserved => Ok(block_runtime_unavailable(true)),
    }
}

fn tier_filter_matches(filter: HookTierFilter, tier: HookTier) -> bool {
    matches!(
        (filter, tier),
        (HookTierFilter::Any, _)
            | (HookTierFilter::SubToCard, HookTier::SubToCard)
            | (HookTierFilter::CardToCell, HookTier::CardToCell)
            | (HookTierFilter::CellToTrunk, HookTier::CellToTrunk)
    )
}

fn make_skip_record(hook_id: &str, reason: &str) -> HookRunRecord {
    HookRunRecord {
        hook_id: hook_id.to_owned(),
        layer: 2,
        verdict: HookVerdict::Skip {
            reason: reason.to_owned(),
        },
        duration_us: 0,
    }
}

#[cold]
fn block_runtime_unavailable(is_wasm: bool) -> HookVerdict {
    let msg = if is_wasm {
        "FGT-HOOK-WASM-UNSUPPORTED: Wasm sandbox runtime is reserved and fail-closed"
    } else {
        "FGT-HOOK-NO-RUNNER: constrained subprocess runner unavailable"
    };
    HookVerdict::Block {
        reason: msg.to_owned(),
    }
}
