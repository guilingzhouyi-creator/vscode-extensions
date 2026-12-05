//! Module: taxis_cmd::registry_middle — Object, Reference, and History Commands
//! File Path: src/bin/taxis_cmd/registry_middle.rs
//! Architecture Role: One contiguous range of the native subcommand table.
//! Dependencies & Triggers: Concatenated by `registry` into the single authoritative table.
//! Responsibilities: Declare the commands in this range with their aliases and handlers.
//! Exit Semantics & Design Rationale:
//!   - The split is positional on purpose. Grouping by theme invites disagreement about which
//!     theme a command belongs to, and a misfiled command is invisible; a positional split has no
//!     judgement to get wrong, and the assembled table is identical either way.
//!   - No lookup happens inside a range: only the assembled table is searched, so a command
//!     cannot be found in one place and missed in another.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard

#[cfg(feature = "dev-ops")]
use super::bench;
use super::{
    apply, blackboard, checkout, cherry_pick, gate_slice, lineage, log, merge, operation,
    plumbing_tree, promotion, read, rebase, reset, rev_list, stash, switch, tag, undo, verify,
    worktree,
};

#[cfg(feature = "dev-ops")]
use super::registry::dev_cmd;
use super::registry::{cmd, strict_cmd, CommandSpec};
use crate::handle_authority;

/// Commands in this range of the authoritative table.
pub(crate) const TABLE: &[CommandSpec] = &[
    cmd("check-ignore", &[], read::handle_check_ignore),
    cmd("log", &["lg"], log::handle_log),
    cmd("show", &["sh"], log::handle_show),
    cmd("checkout", &["co"], checkout::handle_checkout),
    cmd("switch", &["sw"], switch::handle_switch),
    cmd("merge", &["mg"], merge::handle_merge),
    cmd("reset", &[], reset::handle_reset),
    cmd("tag", &[], tag::handle_tag),
    cmd("cherry-pick", &["cp"], cherry_pick::handle_cherry_pick),
    cmd("revert", &[], cherry_pick::handle_revert),
    cmd("apply", &[], apply::handle_apply),
    cmd("range-diff", &[], lineage::handle_range_diff),
    cmd("cherry", &[], lineage::handle_cherry),
    cmd("patch-id", &[], lineage::handle_patch_id),
    cmd("merge-tree", &[], plumbing_tree::handle_merge_tree),
    cmd("mktree", &[], plumbing_tree::handle_mktree),
    cmd("read-tree", &[], plumbing_tree::handle_read_tree),
    cmd("mktag", &[], plumbing_tree::handle_mktag),
    cmd("name-rev", &[], plumbing_tree::handle_name_rev),
    cmd("verify-commit", &[], plumbing_tree::handle_verify_commit),
    cmd("verify-tag", &[], plumbing_tree::handle_verify_tag),
    cmd("stash", &[], stash::handle_stash),
    cmd("rebase", &["rb"], rebase::handle_rebase),
    cmd("worktree", &["wt"], worktree::handle_worktree),
    strict_cmd("blackboard", &["bb"], blackboard::handle_blackboard),
    strict_cmd("promotion", &["pm", "promo"], promotion::handle_promotion),
    #[cfg(feature = "dev-ops")]
    dev_cmd("bench", &["benchmark"], bench::handle_bench),
    strict_cmd("undo", &[], undo::handle_undo),
    strict_cmd("operation", &["op"], operation::handle_operation),
    cmd("rev-list", &[], rev_list::handle_rev_list),
    strict_cmd("verify", &["gate", "check"], verify::handle_verify),
    strict_cmd("gate-slice", &["slice-gate"], gate_slice::handle_gate_slice),
    strict_cmd("authority", &["auth"], handle_authority),
];
