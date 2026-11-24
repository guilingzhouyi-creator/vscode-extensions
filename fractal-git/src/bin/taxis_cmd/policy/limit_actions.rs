//! Module: taxis_cmd::policy::limit_actions — Tiered Projection & Commit Budget CLI Handlers
//! File Path: src/bin/taxis_cmd/policy/limit_actions.rs
//! Architecture Role: Implements `taxis policy limits <show|set|reset>` against `.taxis-policy.txp`.

use fg_core::models::{FractalLimitOverrides, ProjectionTier, TierLimitOverride};
use fg_topology::{PolicyVaultState, PolicyVaultStore};
use fractal_git::constants::cli::CliTag;

use super::super::super::common::{fail_usage, find_arg_value, print_json, reject, CliContext};
use super::super::mutations::persist_updated_vault;
use super::super::{load_sealed_or_reject, require_authority};
use super::{parse_cli_tenths, parse_cli_u32, parse_cli_u64, parse_limit_tier};

pub(super) fn handle_limits_show(ctx: &CliContext) {
    let (limits, revision) = match PolicyVaultStore::load_state(&ctx.git_dir) {
        PolicyVaultState::Sealed(loaded) => (
            loaded.payload.limit_overrides.clone(),
            loaded.payload.revision,
        ),
        PolicyVaultState::UninitializedExternal => (FractalLimitOverrides::default(), 0),
        _ => {
            let loaded = load_sealed_or_reject(&ctx.git_dir, "limits show");
            (loaded.payload.limit_overrides, loaded.payload.revision)
        }
    };
    let global = limits.resolve_global_quota();
    let tiers = [
        ProjectionTier::SubAgent,
        ProjectionTier::AgentCard,
        ProjectionTier::IntegrationCell,
        ProjectionTier::SystemTrunk,
    ];

    if ctx.json_mode {
        let mut tier_rows = Vec::with_capacity(tiers.len());
        for tier in tiers {
            tier_rows.push(tier_limits_to_json(&limits, tier));
        }
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "policy_limits_show",
            "revision": revision,
            "global": {
                "max_concurrent_worktrees": global.max_concurrent_worktrees,
                "max_total_materialized_files": global.max_total_materialized_files,
                "max_cow_shared_files_ceiling": global.max_cow_shared_files_ceiling,
                "max_consecutive_micro_commits": global.max_consecutive_micro_commits,
                "max_workspace_disk_bytes": global.max_workspace_disk_bytes,
            },
            "tiers": tier_rows,
        }));
        return;
    }

    println!("=== Taxis Four-Tier Projection & Batch Limits (TXPF v3, rev={revision}) ===");
    println!(
        "  Global Quotas: max_worktrees={}, max_total_materialized={}, max_cow_shared={}, max_micro_streak={}, max_disk_bytes={}",
        global.max_concurrent_worktrees,
        global.max_total_materialized_files,
        global.max_cow_shared_files_ceiling,
        global.max_consecutive_micro_commits,
        global.max_workspace_disk_bytes,
    );
    for tier in tiers {
        let proj = limits.resolve_projection_budget(tier);
        let batch = limits.resolve_batch_policy(tier);
        println!(
            "  [{:16}] proj(writable={}, warn={}, sparse_root={}, cow={}, full={}) | batch(files={}/{}, add_eloc={:.1}/{:.1}, del_eloc={:.1}, floor_cap={:.1}, max_bytes={})",
            tier.as_str(),
            proj.max_writable_files,
            proj.soft_warn_writable_files,
            proj.max_sparse_root_shared,
            proj.max_cow_shared_files,
            proj.allow_full_in_strict,
            batch.max_batch_files,
            batch.max_batch_refactor_files,
            batch.max_batch_add_eloc,
            batch.max_batch_refactor_add_eloc,
            batch.max_batch_del_eloc,
            batch.admission_turnover_cap,
            batch.max_batch_payload_bytes,
        );
    }
}

pub(super) fn handle_limits_set(ctx: &CliContext) {
    let is_global = ctx.args.iter().any(|arg| arg == "--global");
    let tier_arg = find_arg_value(&ctx.args, &["--tier"]);
    if !is_global && tier_arg.is_none() {
        fail_usage(
            "taxis policy limits set --tier <sub-agent|agent-card|integration-cell> ... OR --global ...",
        );
    }

    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "limits set");
    require_authority(ctx, "limits set");

    if is_global {
        let mut global = loaded.payload.limit_overrides.resolve_global_quota();
        if let Some(val) = find_arg_value(&ctx.args, &["--max-worktrees"]) {
            global.max_concurrent_worktrees = parse_cli_u32("--max-worktrees", val);
        }
        if let Some(val) = find_arg_value(&ctx.args, &["--max-total-files"]) {
            global.max_total_materialized_files = parse_cli_u32("--max-total-files", val);
        }
        if let Some(val) = find_arg_value(&ctx.args, &["--max-cow-shared"]) {
            global.max_cow_shared_files_ceiling = parse_cli_u32("--max-cow-shared", val);
        }
        if let Some(val) = find_arg_value(&ctx.args, &["--max-micro-streak"]) {
            global.max_consecutive_micro_commits = parse_cli_u32("--max-micro-streak", val);
        }
        if let Some(val) = find_arg_value(&ctx.args, &["--max-disk-bytes"]) {
            global.max_workspace_disk_bytes = parse_cli_u64("--max-disk-bytes", val);
        }
        loaded.payload.limit_overrides.global = Some(global);
    }

    if let Some(raw_tier) = tier_arg {
        let tier = parse_limit_tier(raw_tier);
        let mut ovr = match tier {
            ProjectionTier::SubAgent => loaded
                .payload
                .limit_overrides
                .sub_agent
                .unwrap_or_else(|| TierLimitOverride::from_defaults(tier)),
            ProjectionTier::AgentCard => loaded
                .payload
                .limit_overrides
                .agent_card
                .unwrap_or_else(|| TierLimitOverride::from_defaults(tier)),
            ProjectionTier::IntegrationCell => loaded
                .payload
                .limit_overrides
                .integration_cell
                .unwrap_or_else(|| TierLimitOverride::from_defaults(tier)),
            ProjectionTier::SystemTrunk => reject(
                CliTag::ERROR,
                "cannot override 'system-trunk' bounds directly; configure sub-agent, agent-card, integration-cell, or --global",
            ),
        };
        apply_tier_limit_flags(&ctx.args[2..], &mut ovr);
        match tier {
            ProjectionTier::SubAgent => loaded.payload.limit_overrides.sub_agent = Some(ovr),
            ProjectionTier::AgentCard => loaded.payload.limit_overrides.agent_card = Some(ovr),
            ProjectionTier::IntegrationCell => {
                loaded.payload.limit_overrides.integration_cell = Some(ovr);
            }
            ProjectionTier::SystemTrunk => {}
        }
    }

    if let Err(err) = loaded.payload.limit_overrides.validate_monotonicity() {
        reject(
            CliTag::ERROR,
            format!("limit monotonicity check failed: {err}"),
        );
    }
    persist_updated_vault(ctx, "limits_set", &mut loaded);
}

pub(super) fn handle_limits_reset(ctx: &CliContext) {
    let mut loaded = load_sealed_or_reject(&ctx.git_dir, "limits reset");
    require_authority(ctx, "limits reset");
    loaded.payload.limit_overrides = FractalLimitOverrides::default();
    persist_updated_vault(ctx, "limits_reset", &mut loaded);
}

fn apply_tier_limit_flags(args: &[String], ovr: &mut TierLimitOverride) {
    if let Some(v) = find_arg_value(args, &["--max-writable"]) {
        ovr.max_writable_files = parse_cli_u32("--max-writable", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-sparse-shared"]) {
        ovr.max_sparse_root_shared = parse_cli_u32("--max-sparse-shared", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-files"]) {
        ovr.max_batch_files = parse_cli_u32("--max-files", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-refactor-files"]) {
        ovr.max_batch_refactor_files = parse_cli_u32("--max-refactor-files", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-add-eloc"]) {
        ovr.max_batch_add_eloc_tenths = parse_cli_tenths("--max-add-eloc", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-refactor-add-eloc"]) {
        ovr.max_batch_refactor_add_eloc_tenths = parse_cli_tenths("--max-refactor-add-eloc", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-del-eloc"]) {
        ovr.max_batch_del_eloc_tenths = parse_cli_tenths("--max-del-eloc", v);
    }
    if let Some(v) = find_arg_value(args, &["--admission-cap"]) {
        ovr.admission_cap_tenths = parse_cli_tenths("--admission-cap", v);
    }
    if let Some(v) = find_arg_value(args, &["--max-bytes"]) {
        ovr.max_batch_payload_bytes = parse_cli_u64("--max-bytes", v);
    }
}

fn tier_limits_to_json(limits: &FractalLimitOverrides, tier: ProjectionTier) -> serde_json::Value {
    let proj = limits.resolve_projection_budget(tier);
    let batch = limits.resolve_batch_policy(tier);
    serde_json::json!({
        "tier": tier.as_str(),
        "max_writable_files": proj.max_writable_files,
        "soft_warn_writable_files": proj.soft_warn_writable_files,
        "max_sparse_root_shared": proj.max_sparse_root_shared,
        "max_cow_shared_files": proj.max_cow_shared_files,
        "allow_full_in_strict": proj.allow_full_in_strict,
        "max_batch_files": batch.max_batch_files,
        "max_batch_refactor_files": batch.max_batch_refactor_files,
        "max_batch_add_eloc": batch.max_batch_add_eloc,
        "max_batch_refactor_add_eloc": batch.max_batch_refactor_add_eloc,
        "max_batch_del_eloc": batch.max_batch_del_eloc,
        "admission_turnover_cap": batch.admission_turnover_cap,
        "max_batch_payload_bytes": batch.max_batch_payload_bytes,
        "max_consecutive_micro_commits": batch.max_consecutive_micro_commits,
    })
}
