//! Module: taxis_cmd::schema_cmd — Compact Machine Command Catalog for Agents
//! File Path: src/bin/taxis_cmd/schema_cmd.rs
//! Architecture Role: Provides a token-efficient structured directory of Taxis workflow groups
//!   and flags grouped by Agent task phase (`preflight`, `edit`, `verify`, `build`, `recovery`).
//! Dependencies & Triggers: Dispatched by `taxis schema [--group <name>] [--json]`.
//! Responsibilities: Eliminate reading 100+ lines of human `--help` per Agent bootstrap.
//! Exit Semantics & Design Rationale: Always succeeds with code 0; rejects unknown `--group` cleanly.

use serde::Serialize;

use super::common::{find_arg_value, print_json, reject, CliContext};
use super::registry::visible_commands;
use fractal_git::constants::cli::CliTag;

#[derive(Serialize)]
struct CommandSchemaEntry {
    group: &'static str,
    command: &'static str,
    key_flags: &'static [&'static str],
    purpose: &'static str,
}

const AGENT_SCHEMA: &[CommandSchemaEntry] = &[
    CommandSchemaEntry {
        group: "preflight",
        command: "preflight",
        key_flags: &["--scope", "--card", "--claim", "--ttl", "--json"],
        purpose: "Inspect status, blackboard collisions, quarantine, receipt, and recent commits in one call",
    },
    CommandSchemaEntry {
        group: "preflight",
        command: "topology",
        key_flags: &["tree", "--root", "--depth", "--dirty-only", "--json"],
        purpose: "Recursively inspect nested .taxis and .git repositories without cross-repo locks",
    },
    CommandSchemaEntry {
        group: "worktree",
        command: "worktree",
        key_flags: &["add", "reslice", "remove", "--recycle", "--seed-mount", "--scope"],
        purpose: "Manage scoped cow/virtual/sparse worktrees with warm-slot reuse and incremental reslice",
    },
    CommandSchemaEntry {
        group: "vfs",
        command: "vfs",
        key_flags: &[
            "read", "list", "stat", "grep", "write", "edit", "rm", "diff", "flush", "clear",
            "sessions",
        ],
        purpose: "Stage isolated high-frequency Agent edits in TXOV overlays before disk flush",
    },
    CommandSchemaEntry {
        group: "checkpoint",
        command: "checkpoint",
        key_flags: &["save", "fork", "rewind", "list", "diff", "promote"],
        purpose: "Manage ephemeral MCTS trial checkpoints and promote via Ring 0 governance gates",
    },
    CommandSchemaEntry {
        group: "seed",
        command: "seed",
        key_flags: &["create", "list", "mount", "prune", "--kind", "--lockfile"],
        purpose: "Create and mount orthogonal SM3-keyed environment dependency seeds across worktrees",
    },
    CommandSchemaEntry {
        group: "edit",
        command: "add",
        key_flags: &["--all", "--update", "--dry-run", "--json"],
        purpose: "Stage changes (forwards to active daemon hot session when available)",
    },
    CommandSchemaEntry {
        group: "edit",
        command: "diff",
        key_flags: &["--cached", "--scope", "--format=ast-summary", "--stat", "--json"],
        purpose: "Compare index/worktree/revs or emit compact AST symbol & complexity deltas",
    },
    CommandSchemaEntry {
        group: "verify",
        command: "commit",
        key_flags: &["-m", "--file", "--card", "--cell", "--json"],
        purpose: "Create governed atomic commit (forwards to daemon hot session when available)",
    },
    CommandSchemaEntry {
        group: "verify",
        command: "verify",
        key_flags: &["--exec", "--timeout", "--quarantine-on-fail", "--rollback-on-fail", "--json"],
        purpose: "Run multi-tier gate or measured build/test command with auto-quarantine/rollback",
    },
    CommandSchemaEntry {
        group: "build",
        command: "changed",
        key_flags: &["--since", "--deps", "--format=crates|packages|paths", "--json"],
        purpose: "Compute modified paths and downstream Cargo/npm workspace dependents",
    },
    CommandSchemaEntry {
        group: "recovery",
        command: "undo",
        key_flags: &["--json"],
        purpose: "Revert repository state cleanly to predecessor operation entry",
    },
    CommandSchemaEntry {
        group: "recovery",
        command: "quarantine",
        key_flags: &["list", "show", "restore", "discard", "--json"],
        purpose: "Manage isolated failed or unauthorized patches",
    },
    CommandSchemaEntry {
        group: "daemon",
        command: "daemon",
        key_flags: &["start", "stop", "--json"],
        purpose: "Run persistent hot-session IPC daemon for zero-lock Agent loops",
    },
];

/// Dispatches `taxis schema [--calls] [--group <name>] [--json]`.
pub fn handle_schema(ctx: &CliContext) {
    let group_filter = find_arg_value(&ctx.args, &["--group"]);
    if ctx.args.iter().any(|a| a == "--calls") {
        super::schema_calls::render_call_contracts(ctx, group_filter);
        return;
    }

    let entries: Vec<&CommandSchemaEntry> = AGENT_SCHEMA
        .iter()
        .filter(|e| group_filter.is_none_or(|g| e.group == g))
        .collect();

    if let Some(group) = group_filter {
        if entries.is_empty() {
            reject(
                CliTag::ERROR,
                format!("unknown schema group '{group}'; use preflight, worktree, vfs, checkpoint, seed, edit, verify, build, recovery, or daemon"),
            );
        }
    }

    let total_commands = visible_commands().count();
    if ctx.json_mode || ctx.args.iter().any(|a| a == "--compact") {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "schema",
            "surface": "cli-only-stub",
            "total_commands": total_commands,
            "global_flags": ["--json", "--compact", "--git-dir"],
            "commands": entries,
        }));
        return;
    }

    println!(
        "Taxis Agent CLI Schema (total commands: {}, global flags: --json --compact)",
        total_commands
    );
    for e in entries {
        println!(
            "  [{:9}] taxis {:10} flags={} -- {}",
            e.group,
            e.command,
            e.key_flags.join(" "),
            e.purpose
        );
    }
}
