//! Integration Test Harness: CLI Commands, Porcelain & Parity Contracts
//! File Path: tests/integration_cli.rs
//! Architecture Role: Consolidates CLI read/write, plumbing parity, Git differential,
//!   and hook pipeline integration tests into a single compiled binary harness.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "rust/support/branch_test_fixtures.rs"]
pub mod branch_test_fixtures;
#[path = "rust/support/cli_harness.rs"]
pub mod cli_harness;
#[path = "rust/support/wave2_fixtures.rs"]
pub mod wave2_fixtures;

#[path = "rust/test_cli_contract_parity.rs"]
mod test_cli_contract_parity;

#[path = "rust/test_read_commands.rs"]
mod test_read_commands;

#[path = "rust/test_plumbing_parity.rs"]
mod test_plumbing_parity;

#[path = "rust/test_config_parity.rs"]
mod test_config_parity;

#[path = "rust/test_git_differential.rs"]
mod test_git_differential;

#[path = "rust/test_edge_porcelain.rs"]
mod test_edge_porcelain;

#[path = "rust/test_interactive_operations.rs"]
mod test_interactive_operations;

#[path = "rust/test_offline_workflow_parity.rs"]
mod test_offline_workflow_parity;

#[path = "rust/test_operations.rs"]
mod test_operations;

#[path = "rust/test_cli_diagnostics_privacy.rs"]
mod test_cli_diagnostics_privacy;
#[path = "rust/test_commercial_diagnostics_parity.rs"]
mod test_commercial_diagnostics_parity;
#[path = "rust/test_conflict_state_parity.rs"]
mod test_conflict_state_parity;
#[path = "rust/test_edition_capability.rs"]
mod test_edition_capability;
#[path = "rust/test_engineering_default_target.rs"]
mod test_engineering_default_target;
#[path = "rust/test_fractal_branch_fork_merge.rs"]
mod test_fractal_branch_fork_merge;
#[path = "rust/test_fractal_branch_worktree.rs"]
mod test_fractal_branch_worktree;
#[path = "rust/test_hosted_git_archive_parity.rs"]
mod test_hosted_git_archive_parity;
#[path = "rust/test_hosted_git_parity.rs"]
mod test_hosted_git_parity;
#[path = "rust/test_hosted_git_remote_parity.rs"]
mod test_hosted_git_remote_parity;
#[path = "rust/test_hosted_git_workflow_parity.rs"]
mod test_hosted_git_workflow_parity;
#[path = "rust/test_inspect_commands.rs"]
mod test_inspect_commands;
#[path = "rust/test_kernel_cascade_migrate.rs"]
mod test_kernel_cascade_migrate;
#[path = "rust/test_kernel_head_penetration.rs"]
mod test_kernel_head_penetration;
#[path = "rust/test_kernel_lineage_reclaim.rs"]
mod test_kernel_lineage_reclaim;
#[path = "rust/test_kernel_policy_vault.rs"]
mod test_kernel_policy_vault;
#[path = "rust/test_kernel_review_hardening.rs"]
mod test_kernel_review_hardening;
#[path = "rust/test_kernel_strict_bypasses.rs"]
mod test_kernel_strict_bypasses;
#[path = "rust/test_kernel_strict_wave2.rs"]
mod test_kernel_strict_wave2;
#[path = "rust/test_kernel_strict_wave2_guards.rs"]
mod test_kernel_strict_wave2_guards;
#[path = "rust/test_lineage_commands.rs"]
mod test_lineage_commands;
#[path = "rust/test_list_files_parity.rs"]
mod test_list_files_parity;
#[path = "rust/test_log_options_parity.rs"]
mod test_log_options_parity;
#[path = "rust/test_log_projection.rs"]
mod test_log_projection;
#[path = "rust/test_maintenance_ops_parity.rs"]
mod test_maintenance_ops_parity;
#[path = "rust/test_native_purification_invariants.rs"]
mod test_native_purification_invariants;
#[path = "rust/test_patch_commands.rs"]
mod test_patch_commands;
#[path = "rust/test_pathspec_resolution.rs"]
mod test_pathspec_resolution;

#[path = "rust/test_agent_cli_json_envelope.rs"]
mod test_agent_cli_json_envelope;
#[path = "rust/test_agent_primitives.rs"]
mod test_agent_primitives;
#[path = "rust/test_build_changed_and_verify_exec.rs"]
mod test_build_changed_and_verify_exec;
#[path = "rust/test_cli_daemon_forwarding.rs"]
mod test_cli_daemon_forwarding;
#[path = "rust/test_cli_semantics_core.rs"]
mod test_cli_semantics_core;
#[path = "rust/test_cli_semantics_ops.rs"]
mod test_cli_semantics_ops;
#[path = "rust/test_plumbing_tree_commands.rs"]
mod test_plumbing_tree_commands;
#[path = "rust/test_ref_commands.rs"]
mod test_ref_commands;
#[path = "rust/test_switch_parity.rs"]
mod test_switch_parity;
#[path = "rust/test_topology_tree.rs"]
mod test_topology_tree;
#[path = "rust/test_wave3_native_transactions.rs"]
mod test_wave3_native_transactions;
#[path = "rust/test_wave4_hotpath_and_daemon.rs"]
mod test_wave4_hotpath_and_daemon;
#[path = "rust/test_worktree_checkout_parity.rs"]
mod test_worktree_checkout_parity;

#[path = "rust/test_linked_worktree_isolation.rs"]
mod test_linked_worktree_isolation;

#[path = "rust/test_worktree_lifecycle.rs"]
mod test_worktree_lifecycle;

#[path = "rust/test_env_seed_last_write_wins_and_schema.rs"]
mod test_env_seed_last_write_wins_and_schema;
#[path = "rust/test_overlay_and_checkpoints.rs"]
mod test_overlay_and_checkpoints;
#[path = "rust/test_ring_cache_phase1.rs"]
mod test_ring_cache_phase1;
#[path = "rust/test_warm_slot_reslice_phase2.rs"]
mod test_warm_slot_reslice_phase2;

#[path = "rust/test_projection_view_visibility.rs"]
mod test_projection_view_visibility;
#[path = "rust/test_repo_mode_immutability.rs"]
mod test_repo_mode_immutability;
