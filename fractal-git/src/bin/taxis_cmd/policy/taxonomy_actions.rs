//! Module: taxis_cmd::policy::taxonomy_actions — Kernel-Native Binary Extension & Tier Limits CLI
//! File Path: src/bin/taxis_cmd/policy/taxonomy_actions.rs
//! Architecture Role: Dispatches `taxis policy ext` and `taxis policy limits` mutations against the
//!   encrypted binary `.taxis-policy.txp` vault and provides shared CLI value parsers.
//!
//! Domain Governance Rules: FGT-POL-001, FGT-GAT-001, FGT-COR-001, FGT-PRF-001.

#[path = "ext_actions.rs"]
mod ext_actions;
#[path = "limit_actions.rs"]
mod limit_actions;

use fg_core::models::ProjectionTier;
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_usage, reject, CliContext};

/// Dispatches `taxis policy ext <list|set|remove|reset|strict-unknown|inspect>`.
pub(super) fn handle_policy_ext(ctx: &CliContext) {
    let sub = ctx.args.get(1).map_or("list", String::as_str);
    match sub {
        "list" => ext_actions::handle_ext_list(ctx),
        "set" => ext_actions::handle_ext_set(ctx),
        "inspect" => ext_actions::handle_ext_inspect(ctx),
        "remove" | "rm" => ext_actions::handle_ext_remove(ctx),
        "reset" => ext_actions::handle_ext_reset(ctx),
        "strict-unknown" => ext_actions::handle_ext_strict_unknown(ctx),
        other => fail_usage(format!(
            "unknown 'policy ext' subcommand '{other}'; use list, set, inspect, remove, reset, or strict-unknown"
        )),
    }
}

/// Dispatches `taxis policy limits <show|set|reset>`.
pub(super) fn handle_policy_limits(ctx: &CliContext) {
    let sub = ctx.args.get(1).map_or("show", String::as_str);
    match sub {
        "show" | "list" => limit_actions::handle_limits_show(ctx),
        "set" => limit_actions::handle_limits_set(ctx),
        "reset" => limit_actions::handle_limits_reset(ctx),
        other => fail_usage(format!(
            "unknown 'policy limits' subcommand '{other}'; use show, set, or reset"
        )),
    }
}

fn parse_limit_tier(raw: &str) -> ProjectionTier {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sub-agent" | "subagent" | "sub" => ProjectionTier::SubAgent,
        "agent-card" | "card" => ProjectionTier::AgentCard,
        "integration-cell" | "cell" => ProjectionTier::IntegrationCell,
        "system-trunk" | "trunk" => ProjectionTier::SystemTrunk,
        other => reject(
            CliTag::ERROR,
            format!("unknown tier '{other}'; expected sub-agent, agent-card, or integration-cell"),
        ),
    }
}

fn parse_cli_bool(flag: &str, raw: &str) -> bool {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => true,
        "false" | "0" | "no" => false,
        _ => reject(CliTag::ERROR, format!("invalid boolean '{raw}' for {flag}")),
    }
}

fn parse_cli_u16(flag: &str, raw: &str) -> u16 {
    raw.trim()
        .parse::<u16>()
        .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid u16 '{raw}' for {flag}")))
}

fn parse_cli_u32(flag: &str, raw: &str) -> u32 {
    raw.trim()
        .parse::<u32>()
        .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid u32 '{raw}' for {flag}")))
}

fn parse_cli_u64(flag: &str, raw: &str) -> u64 {
    raw.trim()
        .parse::<u64>()
        .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid u64 '{raw}' for {flag}")))
}

fn parse_cli_tenths(flag: &str, raw: &str) -> u32 {
    let val = raw.trim().parse::<f64>().unwrap_or_else(|_| {
        reject(
            CliTag::ERROR,
            format!("invalid numeric value '{raw}' for {flag}"),
        )
    });
    if !val.is_finite() || val < 0.0 {
        reject(
            CliTag::ERROR,
            format!("negative/non-finite value '{raw}' for {flag}"),
        );
    }
    let scaled = (val * 10.0).round();
    if scaled > f64::from(u32::MAX) {
        reject(
            CliTag::ERROR,
            format!("value '{raw}' exceeds u32 tenths limit for {flag}"),
        );
    }
    scaled as u32
}
