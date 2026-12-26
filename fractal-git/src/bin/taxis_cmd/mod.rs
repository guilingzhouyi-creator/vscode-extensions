//! Module: taxis_cmd — Taxis CLI Subcommand Dispatchers
//! File Path: src/bin/taxis_cmd/mod.rs
//! Architecture Role: Modular subcommand dispatchers for the Taxis native binary,
//!   isolating promotion, benchmarking, worktree, and commit logic into focused units.
//! Dependencies & Triggers: Loaded by src/bin/taxis.rs.
//! Responsibilities: Submodule export and shared CLI command organization.
//! Exit Semantics & Design Rationale: Zero-cost abstraction organizing CLI subcommands cleanly.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

pub mod abbrev;
pub mod apply;
#[cfg(feature = "archive")]
pub mod archive;
pub mod audit_cmd;
#[cfg(feature = "dev-ops")]
pub mod bench;
#[cfg(feature = "dev-ops")]
pub mod bench_e2e;
#[cfg(feature = "dev-ops")]
pub mod bench_gate;
#[cfg(feature = "dev-ops")]
mod bench_gate_sandbox;
#[cfg(feature = "dev-ops")]
mod bench_gate_stats;
pub mod bisect;
pub mod blackboard;
pub mod blame;
pub mod branch;
pub mod branch_list;
pub mod branch_ops;
pub mod bundle;
pub mod changed;
mod changed_graph;
pub mod checkout;
pub mod checkout_refs;
#[cfg(test)]
mod checkout_tests;
pub mod checkpoint_cmd;
mod checkpoint_gates;
mod checkpoint_ops;
mod checkpoint_promote;
mod checkpoint_rewind;
mod checkpoint_tree;
pub mod cherry_pick;
pub mod cherry_pick_state;
pub mod cli_authority;
pub mod cli_help;
pub mod cli_root;
#[cfg(feature = "network")]
pub mod clone;
pub mod commit;
pub mod commit_amend;
pub mod commit_flags;
pub mod commit_identity;
mod commit_normal;
pub mod commit_ops;
pub mod commit_walk;
pub mod common;
pub mod config;
pub mod container_transaction;
mod custom_hook_exec;
pub mod custom_hook_runner;
pub mod daemon;
pub mod daemon_cli_bridge;
pub(crate) mod daemon_fsmonitor;
pub mod diagnostics_tool;
pub mod diff;
pub mod diff_ast;
pub mod diff_render;
pub mod diff_tree;
mod diff_worktree;
pub mod dispatch;
pub mod doctor;
pub mod fractal_context;
pub mod gate_slice;
pub mod gate_slice_ledger;
pub mod gate_slice_retire_matchers;
pub mod gate_slice_retirement;
#[cfg(test)]
mod gate_slice_tests;
pub mod hash_object;
pub mod index_plumbing;
pub mod init;
pub mod inspect;
pub mod inspect_grep;
pub mod install;
pub mod lineage;
pub mod list_files;
pub mod log;
pub mod log_projection;
pub mod log_render;
pub mod maintenance;
pub mod maintenance_ops;
pub mod merge;
pub mod merge_finish;
pub mod merge_lineage;
pub mod native_index;
pub mod operation;
pub mod pack_plumbing;
pub mod patch_parser;
pub mod path_filter;
pub mod pipeline_hooks;
pub mod plumbing_tree;
pub mod policy;
pub mod preflight;
pub mod project;
pub mod promotion;
pub mod quality;
pub mod quarantine;
pub mod read;
pub mod read_cat_file;
pub mod rebase;
pub mod rebase_state;
pub mod reclaim;
pub mod reclaim_branch;
pub mod reflog;
pub mod refs;
pub mod registry;
pub mod registry_early;
pub mod registry_late;
pub mod registry_middle;
pub mod relocate;
#[cfg(feature = "network")]
pub mod remote;
#[cfg(feature = "network")]
pub mod remote_sync;
#[cfg(feature = "network")]
pub mod remote_sync_push;
#[cfg(feature = "network")]
pub mod remote_upstream;
pub mod repack;
pub mod repo_mode;
pub mod repo_view;
mod repo_view_cache;
mod repo_view_locate;
pub mod reset;
pub mod rev_list;
pub mod schema_calls;
pub mod schema_cmd;
pub mod scope_flag;
pub mod seed_cmd;
pub mod stage;
pub mod stage_restore;
pub mod stage_worktree_ops;
pub mod stash;
pub mod stash_merge;
pub mod stash_stack;
pub mod status;
pub mod status_collect;
pub mod status_render;
mod status_sidecar;
pub mod status_untracked;
mod status_walk;
mod status_walk_pool;
mod status_walk_subtree;
pub mod submodule;
#[cfg(feature = "network")]
pub mod submodule_update;
pub mod switch;
pub mod tag;
pub mod topology_cmd;
pub mod tree_view;
#[cfg(feature = "archive")]
pub mod unarchive;
#[cfg(feature = "archive")]
pub mod unarchive_options;
#[cfg(feature = "archive")]
pub mod unarchive_space;
pub mod undo;
pub mod uninstall;
pub mod verify;
pub mod verify_exec;
mod verify_exec_isolate;
mod verify_exec_job;
mod verify_exec_runner;
#[cfg(feature = "dev-ops")]
pub mod verify_prod;
#[cfg(feature = "dev-ops")]
mod verify_prod_probes;
pub mod vfs_cmd;
mod vfs_ops;
mod vfs_write;
pub mod view_cmd;
pub(crate) mod workflow_state;
pub mod worktree;
pub mod worktree_branch_guard;
pub mod worktree_lifecycle;
mod worktree_lifecycle_args;
mod worktree_lifecycle_target;
pub mod worktree_projection;
