//! Module: taxis_cmd::schema_calls — Machine-Readable Call Contracts & Refusal Codes
//! File Path: src/bin/taxis_cmd/schema_calls.rs
//! Architecture Role: Exposes unified CLI call contracts and Ring 0 refusal codes under
//!   `taxis schema --calls [--group <name>] [--json]` while keeping transport binding stubbed.

use fg_core::traits::{ActionRefusalCode, CallContractSpec};
use fractal_git::constants::cli::CliTag;
use serde::Serialize;

use super::common::{print_json, reject, CliContext};
use super::registry::visible_commands;

const MERGE_REFUSALS: &[ActionRefusalCode] = &[
    ActionRefusalCode::EphemeralMergeBlocked,
    ActionRefusalCode::LwwSourceCodeBlocked,
    ActionRefusalCode::LwwPolicyDisabled,
];
const VFS_REFUSALS: &[ActionRefusalCode] = &[ActionRefusalCode::OverlayScopeEscape];
const SEED_REFUSALS: &[ActionRefusalCode] = &[ActionRefusalCode::SeedTrackedCollision];
const PROMOTE_REFUSALS: &[ActionRefusalCode] = &[
    ActionRefusalCode::Ring0GateRejected,
    ActionRefusalCode::EphemeralPushBlocked,
];
const WORKTREE_REFUSALS: &[ActionRefusalCode] = &[
    ActionRefusalCode::WarmSlotCorrupt,
    ActionRefusalCode::SeedTrackedCollision,
];

/// Canonical call contracts mapped directly to native `COMMAND_TABLE` entries.
pub(super) const CALL_CONTRACTS: &[CallContractSpec] = &[
    CallContractSpec {
        id: "taxis.preflight.inspect",
        group: "preflight",
        cli_subcommand: "preflight",
        cli_flags: &["--scope", "--card", "--claim", "--ttl", "--json"],
        mutating: false,
        ring0_gated: false,
        refusal_codes: &[],
        summary: "Inspect status, blackboard collisions, quarantine, and recent commits in one call",
    },
    CallContractSpec {
        id: "taxis.worktree.lifecycle",
        group: "worktree",
        cli_subcommand: "worktree",
        cli_flags: &["add", "reslice", "remove", "--recycle", "--seed-mount", "--scope", "--mode"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: WORKTREE_REFUSALS,
        summary: "Allocate warm-slot incremental worktrees or recycle sanitized slots safely",
    },
    CallContractSpec {
        id: "taxis.vfs.overlay",
        group: "vfs",
        cli_subcommand: "vfs",
        cli_flags: &[
            "read", "list", "stat", "grep", "write", "edit", "rm", "diff", "flush", "clear",
            "sessions", "--session",
        ],
        mutating: true,
        ring0_gated: true,
        refusal_codes: VFS_REFUSALS,
        summary: "Stage fast off-disk overlay edits in TXOV/daemon ring cache and flush incrementally",
    },
    CallContractSpec {
        id: "taxis.checkpoint.mcts",
        group: "checkpoint",
        cli_subcommand: "checkpoint",
        cli_flags: &["save", "fork", "rewind", "list", "diff", "promote", "--from-vfs", "--to-vfs"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: PROMOTE_REFUSALS,
        summary: "Snapshot, fork, rewind ephemeral trials and promote only through Ring 0 gates",
    },
    CallContractSpec {
        id: "taxis.seed.env",
        group: "seed",
        cli_subcommand: "seed",
        cli_flags: &["create", "list", "mount", "prune", "--kind", "--lockfile", "--from", "--mount-path"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: SEED_REFUSALS,
        summary: "Share SM3-keyed dependency trees orthogonally across worktrees without polluting git trees",
    },
    CallContractSpec {
        id: "taxis.edit.stage_and_diff",
        group: "edit",
        cli_subcommand: "add",
        cli_flags: &["--all", "--update", "--dry-run", "--json"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: &[],
        summary: "Stage validated path changes into native TAXC INDX with daemon forwarding",
    },
    CallContractSpec {
        id: "taxis.edit.merge",
        group: "edit",
        cli_subcommand: "merge",
        cli_flags: &["--squash", "--no-commit", "--json"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: MERGE_REFUSALS,
        summary: "Merge governed branches with ephemeral ref blocks and policy-gated non-source LWW",
    },
    CallContractSpec {
        id: "taxis.verify.commit",
        group: "verify",
        cli_subcommand: "commit",
        cli_flags: &["-m", "--file", "--card", "--cell", "--json"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: PROMOTE_REFUSALS,
        summary: "Seal an atomic governed commit checked by commit, slice, and TKCV Ring 0 gates",
    },
    CallContractSpec {
        id: "taxis.verify.exec",
        group: "verify",
        cli_subcommand: "verify",
        cli_flags: &["--exec", "--timeout", "--quarantine-on-fail", "--rollback-on-fail", "--json"],
        mutating: false,
        ring0_gated: true,
        refusal_codes: &[ActionRefusalCode::Ring0GateRejected],
        summary: "Execute static audits or build verification with automatic quarantine on failure",
    },
    CallContractSpec {
        id: "taxis.recovery.quarantine",
        group: "recovery",
        cli_subcommand: "quarantine",
        cli_flags: &["list", "show", "restore", "discard", "--json"],
        mutating: true,
        ring0_gated: true,
        refusal_codes: &[],
        summary: "Inspect, restore, or discard isolated patches quarantined by Ring 0 gates",
    },
    CallContractSpec {
        id: "taxis.daemon.hot_session",
        group: "daemon",
        cli_subcommand: "daemon",
        cli_flags: &["start", "stop", "--json"],
        mutating: true,
        ring0_gated: false,
        refusal_codes: &[ActionRefusalCode::SurfaceNotWired],
        summary: "Serve persistent hot tree, ODB, and overlay SIEVE ring caches over local IPC",
    },
];

#[derive(Serialize)]
struct RefusalCodeDescriptor {
    code: ActionRefusalCode,
    wire_name: &'static str,
}

/// Renders CLI-only call contracts and refusal code catalogs for `taxis schema --calls`.
pub(super) fn render_call_contracts(ctx: &CliContext, group_filter: Option<&str>) {
    let matched: Vec<&CallContractSpec> = CALL_CONTRACTS
        .iter()
        .filter(|spec| group_filter.is_none_or(|group| spec.group == group))
        .collect();

    if let Some(group) = group_filter {
        if matched.is_empty() {
            reject(
                CliTag::ERROR,
                format!(
                    "unknown schema call group '{group}'; use preflight, worktree, vfs, checkpoint, seed, edit, verify, recovery, or daemon"
                ),
            );
        }
    }

    let refusal_codes: Vec<RefusalCodeDescriptor> = ActionRefusalCode::all()
        .iter()
        .map(|&code| RefusalCodeDescriptor {
            code,
            wire_name: code.as_str(),
        })
        .collect();

    let total_commands = visible_commands().count();
    if ctx.json_mode || ctx.args.iter().any(|arg| arg == "--compact") {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "schema_calls",
            "surface": "cli-only-stub",
            "total_commands": total_commands,
            "contracts": matched,
            "refusal_codes": refusal_codes,
        }));
        return;
    }

    println!(
        "Taxis Call Contracts (surface=cli-only-stub, total commands={})",
        total_commands
    );
    for spec in matched {
        println!(
            "  [{:10}] {:28} cli={} gated={} flags={}",
            spec.group,
            spec.id,
            spec.cli_subcommand,
            spec.ring0_gated,
            spec.cli_flags.join(" ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::CALL_CONTRACTS;
    use crate::taxis_cmd::registry::COMMAND_TABLE;

    #[test]
    fn every_call_contract_maps_to_registered_command() {
        for spec in CALL_CONTRACTS {
            assert!(
                COMMAND_TABLE
                    .iter()
                    .any(|cmd_spec| cmd_spec.canonical == spec.cli_subcommand),
                "call contract '{}' references unknown command '{}'",
                spec.id,
                spec.cli_subcommand
            );
        }
    }
}
