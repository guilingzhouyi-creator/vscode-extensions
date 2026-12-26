//! Module: taxis_cmd::registry_late — Worktree, Remote, and Maintenance Commands
//! File Path: src/bin/taxis_cmd/registry_late.rs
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

#[cfg(feature = "archive")]
use super::{archive, unarchive};
use super::{
    audit_cmd, bisect, blame, bundle, changed, checkpoint_cmd, config, daemon, diagnostics_tool,
    maintenance, maintenance_ops, pack_plumbing, preflight, project, quality, quarantine, reclaim,
    repack, schema_cmd, seed_cmd, submodule, topology_cmd, vfs_cmd,
};
#[cfg(feature = "network")]
use super::{clone, remote};

#[cfg(feature = "dev-ops")]
use super::bench_gate;
#[cfg(feature = "dev-ops")]
use super::registry::dev_cmd;
use super::registry::{cmd, strict_cmd, CommandSpec};
#[cfg(feature = "dev-ops")]
use super::verify_prod;
use crate::{handle_help, handle_version};

/// Commands in this range of the authoritative table.
pub(crate) const TABLE: &[CommandSpec] = &[
    strict_cmd("reclaim", &[], reclaim::handle_reclaim),
    cmd("gc", &[], maintenance::handle_gc),
    cmd("clean", &[], maintenance::handle_clean),
    cmd("prune", &[], maintenance::handle_prune),
    cmd("fsck", &[], maintenance::handle_fsck),
    #[cfg(feature = "network")]
    cmd("clone", &[], clone::handle_clone),
    cmd("repack", &["pack-objects"], repack::handle_repack),
    #[cfg(feature = "network")]
    cmd("remote", &[], remote::handle_remote),
    #[cfg(feature = "network")]
    cmd("fetch", &[], remote::handle_fetch),
    #[cfg(feature = "network")]
    cmd("push", &[], remote::handle_push),
    #[cfg(feature = "network")]
    cmd("pull", &[], remote::handle_pull),
    cmd("config", &["cfg"], config::handle_config),
    cmd("submodule", &["sub"], submodule::handle_submodule),
    strict_cmd("project", &["pj"], project::handle_project),
    strict_cmd("quality", &["trace"], quality::handle_quality),
    cmd("audit", &["aud"], audit_cmd::handle_audit),
    strict_cmd("quarantine", &["quar"], quarantine::handle_quarantine),
    #[cfg(feature = "archive")]
    cmd("archive", &[], archive::handle_archive),
    #[cfg(feature = "archive")]
    strict_cmd("unarchive", &["extract"], unarchive::handle_unarchive),
    cmd("bundle", &[], bundle::handle_bundle),
    cmd("blame", &[], blame::handle_blame),
    cmd("bisect", &[], bisect::handle_bisect),
    strict_cmd("daemon", &["serve"], daemon::handle_daemon),
    cmd("commit-graph", &[], maintenance_ops::handle_commit_graph),
    cmd("maintenance", &[], maintenance_ops::handle_maintenance),
    cmd("unpack-objects", &[], pack_plumbing::handle_unpack_objects),
    cmd("index-pack", &[], pack_plumbing::handle_index_pack),
    cmd(
        "multi-pack-index",
        &["midx"],
        pack_plumbing::handle_multi_pack_index,
    ),
    cmd(
        "diagnostics",
        &["diag"],
        diagnostics_tool::handle_diagnostics,
    ),
    #[cfg(feature = "dev-ops")]
    dev_cmd("verify-prod", &[], verify_prod::handle_verify_prod),
    #[cfg(feature = "dev-ops")]
    dev_cmd("bench-gate", &[], bench_gate::handle_bench_gate),
    strict_cmd("preflight", &[], preflight::handle_preflight),
    cmd("schema", &[], schema_cmd::handle_schema),
    strict_cmd("changed", &[], changed::handle_changed),
    cmd("topology", &["topo"], topology_cmd::handle_topology),
    strict_cmd("vfs", &[], vfs_cmd::handle_vfs),
    strict_cmd("checkpoint", &["ckpt"], checkpoint_cmd::handle_checkpoint),
    strict_cmd("seed", &[], seed_cmd::handle_seed),
    cmd("version", &["-v", "--version"], handle_version),
    cmd("help", &["-h", "--help"], handle_help),
];
