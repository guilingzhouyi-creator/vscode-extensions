//! Integration Test Harness: Governance, Policy, Promotion & Topology
//! File Path: tests/integration_governance.rs
//! Architecture Role: Consolidates governance rules, project lease, worktree boundary,
//!   and references integration tests into a single compiled binary harness.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "rust/support/cli_harness.rs"]
pub mod cli_harness;

#[path = "rust/test_governance.rs"]
mod test_governance;

#[path = "rust/test_commit_bypass_contract.rs"]
mod test_commit_bypass_contract;
#[path = "rust/test_commit_header_metrics.rs"]
mod test_commit_header_metrics;
#[path = "rust/test_commit_message_contract.rs"]
mod test_commit_message_contract;
#[path = "rust/test_commit_typography_contract.rs"]
mod test_commit_typography_contract;
#[path = "rust/test_declaration_anchor.rs"]
mod test_declaration_anchor;
#[path = "rust/test_diagnostics.rs"]
mod test_diagnostics;
#[path = "rust/test_diagnostics_ring.rs"]
mod test_diagnostics_ring;

#[path = "rust/test_governance_pipeline.rs"]
mod test_governance_pipeline;

#[path = "rust/test_uac_promotions.rs"]
mod test_uac_promotions;

#[path = "rust/test_project_leases.rs"]
mod test_project_leases;

#[path = "rust/test_bounded_worktree.rs"]
mod test_bounded_worktree;

#[path = "rust/test_refs.rs"]
mod test_refs;

#[path = "rust/test_relocate.rs"]
mod test_relocate;

#[path = "rust/test_remote_transport.rs"]
mod test_remote_transport;

#[path = "rust/test_self_hosted_ipc.rs"]
mod test_self_hosted_ipc;

#[path = "rust/test_fractal_projection_and_taxonomy.rs"]
mod test_fractal_projection_and_taxonomy;
#[path = "rust/test_fractal_stress.rs"]
mod test_fractal_stress;

#[path = "rust/async_audit_e2e/mod.rs"]
mod test_taxis_async_audit_e2e;

#[path = "rust/test_submodules.rs"]
mod test_submodules;

#[path = "rust/test_kernel_audit_antigaming.rs"]
mod test_kernel_audit_antigaming;

#[path = "rust/test_custom_hooks_and_taxonomy.rs"]
mod test_custom_hooks_and_taxonomy;

#[path = "rust/test_custom_hooks_security.rs"]
mod test_custom_hooks_security;

#[path = "rust/test_log_gc_and_hygiene.rs"]
mod test_log_gc_and_hygiene;
