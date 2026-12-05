//! Module: taxis_cmd::registry — Command Table
//! File Path: src/bin/taxis_cmd/registry.rs
//! Architecture Role: The single authoritative declaration of every native subcommand, assembled
//!   from three contiguous ranges so no single file has to hold all of them.
//! Dependencies & Triggers: Read by the dispatcher, the help renderer, and the rejection message.
//! Responsibilities: Hold the assembled table and the spec type its ranges are declared with.
//! Exit Semantics & Design Rationale:
//!   - Three separate places must agree on the command set: dispatch, `--help`, and the
//!     "unimplemented" refusal. When the list was restated by hand in the refusal message it
//!     drifted, silently omitting the newest commands, so all three now read this table.
//!   - The ranges are contiguous slices of one ordering, not themes. A command filed under the
//!     wrong theme would be found by nobody; a positional split has no judgement to get wrong.
//!   - Every range is `&'static`, so assembly is a compile-time concern and lookup allocates
//!     nothing.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

use super::common::CliContext;
use super::registry_early::TABLE as EARLY;
use super::registry_late::TABLE as LATE;
use super::registry_middle::TABLE as MIDDLE;

/// Repository-mode scope required by a CLI subcommand.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandMode {
    /// Available in both `normal` (Git-equivalent) and `strict` repositories.
    Any,
    /// Available exclusively in `strict` repositories; refused fail-closed in `normal` mode.
    StrictOnly,
}

/// Builds a spec whose handler runs in both `normal` and `strict` repositories.
pub(crate) const fn cmd(
    canonical: &'static str,
    aliases: &'static [&'static str],
    handler: fn(&CliContext),
) -> CommandSpec {
    CommandSpec {
        canonical,
        aliases,
        handler,
        mode_scope: CommandMode::Any,
        dev_only: false,
    }
}

/// Builds a spec restricted to `strict` repositories (refused in `normal` mode).
pub(crate) const fn strict_cmd(
    canonical: &'static str,
    aliases: &'static [&'static str],
    handler: fn(&CliContext),
) -> CommandSpec {
    CommandSpec {
        canonical,
        aliases,
        handler,
        mode_scope: CommandMode::StrictOnly,
        dev_only: false,
    }
}

/// Builds a spec restricted to the developer `taxis-dev` binary (`dev-ops` feature).
#[cfg(feature = "dev-ops")]
pub(crate) const fn dev_cmd(
    canonical: &'static str,
    aliases: &'static [&'static str],
    handler: fn(&CliContext),
) -> CommandSpec {
    CommandSpec {
        canonical,
        aliases,
        handler,
        mode_scope: CommandMode::Any,
        dev_only: true,
    }
}

/// Specification for one Taxis CLI subcommand and its accepted shorthand aliases.
///
/// `Copy` because the assembled table is built by copying each range into a fixed-size array at
/// compile time; a move-only type would force a heap allocation on the dispatch path.
#[derive(Clone, Copy)]
pub(crate) struct CommandSpec {
    pub(crate) canonical: &'static str,
    pub(crate) aliases: &'static [&'static str],
    pub(crate) handler: fn(&CliContext),
    pub(crate) mode_scope: CommandMode,
    pub(crate) dev_only: bool,
}

/// Every native subcommand across production and developer builds.
pub(crate) const COMMAND_TABLE: &[CommandSpec] = &concat_tables();

/// Returns subcommands exposed by the active binary (`taxis` excludes `dev_only`).
pub(crate) fn visible_commands() -> impl Iterator<Item = &'static CommandSpec> {
    COMMAND_TABLE
        .iter()
        .filter(|spec| crate::IS_DEV_BINARY || !spec.dev_only)
}

/// Concatenates the three ranges at compile time.
const fn concat_tables() -> [CommandSpec; TOTAL_COMMANDS] {
    let mut out: [CommandSpec; TOTAL_COMMANDS] = [CommandSpec {
        canonical: "",
        aliases: &[],
        handler: placeholder_handler,
        mode_scope: CommandMode::Any,
        dev_only: false,
    }; TOTAL_COMMANDS];
    let mut i = 0;
    while i < EARLY.len() {
        out[i] = EARLY[i];
        i += 1;
    }
    i = 0;
    while i < MIDDLE.len() {
        out[EARLY.len() + i] = MIDDLE[i];
        i += 1;
    }
    i = 0;
    while i < LATE.len() {
        out[EARLY.len() + MIDDLE.len() + i] = LATE[i];
        i += 1;
    }
    out
}

/// Number of commands across all ranges.
const TOTAL_COMMANDS: usize = EARLY.len() + MIDDLE.len() + LATE.len();

/// Handler used only to fill the placeholder slots the const concatenation overwrites.
fn placeholder_handler(ctx: &CliContext) {
    let _ = ctx;
}
