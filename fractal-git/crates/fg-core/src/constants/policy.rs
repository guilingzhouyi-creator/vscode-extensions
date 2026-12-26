//! Module: fg-core — Governance Policy & Identity Constants
//! File Path: crates/fg-core/src/constants/policy.rs
//! Architecture Role: Canonical policy presets, default identities, and anti-gaming keywords.

/// Rust-grade strict governance policy preset name.
pub const POLICY_RUST_STRICT: &str = "rust-strict";

/// Workspace-wide strict governance policy preset name (the default floor).
///
/// Distinct from [`POLICY_RUST_STRICT`] only in that it additionally demands a project scope
/// declaration; both resolve to the same enforcement tier.
pub const POLICY_WORKSPACE_STRICT: &str = "workspace-strict";

/// Conventional commits semantic policy preset name.
pub const POLICY_CONVENTIONAL: &str = "conventional-semantic";

/// Native Git permissive policy preset name.
pub const POLICY_GIT_NATIVE: &str = "git-native";

/// Default Cell identifier for single-cell operations.
pub const DEFAULT_CELL_ID: &str = "cell-default";

/// Default Task Card identifier for unassigned checkpoints.
pub const DEFAULT_CARD_ID: &str = "card-000";

/// Default Agent identifier for primary worker transactions.
pub const DEFAULT_AGENT_ID: &str = "agent-primary";

/// Default role name for worker agents.
pub const DEFAULT_ROLE_WORKER: &str = "worker";

/// Default human architect operator name.
pub const DEFAULT_OPERATOR_HUMAN: &str = "Human Architect";

/// Staged promotion default TTL in seconds (1 hour).
pub const DEFAULT_STAGED_PROMOTION_TTL_SECONDS: u64 = 3600;

/// Default score delta required to supersede active promotion.
pub const DEFAULT_REPLACEMENT_SCORE_BASELINE_DELTA: f64 = 5.0;

/// Default minimum auto score required for staged promotion.
pub const DEFAULT_MINIMUM_PROMOTION_SCORE: f64 = 80.0;

/// Maximum cards per integration cell: builder, independent tester, cross reviewer.
pub const MAX_CARDS_PER_CELL: usize = 3;
/// Maximum SubAgents per parent-Agent worktree, bounded for the same reason one tier down.
pub const MAX_SUBAGENTS_PER_CARD: usize = 3;

/// Maximum weighted writable files permitted inside a `SubAgent` worktree projection.
pub const MAX_WRITABLE_FILES_SUBAGENT: usize = 24;
/// Soft warning watermark for `SubAgent` writable projection file count.
pub const SOFT_WARN_WRITABLE_FILES_SUBAGENT: usize = 16;
/// Maximum weighted writable files permitted inside an `AgentCard` worktree projection.
pub const MAX_WRITABLE_FILES_CARD: usize = 96;
/// Soft warning watermark for `AgentCard` writable projection file count.
pub const SOFT_WARN_WRITABLE_FILES_CARD: usize = 64;
/// Maximum weighted writable files permitted inside an `IntegrationCell` worktree projection.
pub const MAX_WRITABLE_FILES_CELL: usize = 512;
/// Soft warning watermark for `IntegrationCell` writable projection file count.
pub const SOFT_WARN_WRITABLE_FILES_CELL: usize = 384;
/// Maximum shared root files materialized outside scope for `Sparse` `SubAgent` worktrees.
pub const MAX_SPARSE_ROOT_SHARED_SUBAGENT: usize = 64;
/// Maximum shared root files materialized outside scope for `Sparse` `AgentCard` worktrees.
pub const MAX_SPARSE_ROOT_SHARED_CARD: usize = 64;
/// Maximum shared root files materialized outside scope for `Sparse` `IntegrationCell` worktrees.
pub const MAX_SPARSE_ROOT_SHARED_CELL: usize = 128;
/// Hard safety ceiling on CoW shared out-of-scope files for bounded agent/cell worktrees.
pub const MAX_COW_SHARED_FILES_CEILING: usize = 50_000;
/// Hard safety ceiling on trunk-level worktree materialization replacing silent `.take()` truncation.
pub const MAX_TRUNK_MATERIALIZED_FILES_CEILING: usize = 100_000;
/// Aggregate ceiling on cumulative materialized files across all active registered worktrees.
pub const DEFAULT_MAX_TOTAL_MATERIALIZED_FILES: usize = 100_000;
/// Default upper bound for simultaneously allocated worktree slots across subagents.
pub const DEFAULT_MAX_CONCURRENT_WORKTREES: usize = 64;
/// Default cumulative physical disk quota limit (10 GiB) across active materialized worktrees.
pub const DEFAULT_MAX_WORKSPACE_DISK_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Maximum changed files in a plain `SubAgent` commit batch.
pub const MAX_BATCH_FILES_SUBAGENT: usize = 6;
/// Maximum changed files in a refactor-witnessed `SubAgent` commit batch.
pub const MAX_BATCH_REFACTOR_FILES_SUBAGENT: usize = 10;
/// Maximum changed files in a plain `AgentCard` commit batch.
pub const MAX_BATCH_FILES_CARD: usize = 12;
/// Maximum changed files in a refactor-witnessed `AgentCard` commit batch.
pub const MAX_BATCH_REFACTOR_FILES_CARD: usize = 20;
/// Maximum changed files in a plain `IntegrationCell` commit batch.
pub const MAX_BATCH_FILES_CELL: usize = 24;
/// Maximum changed files in a refactor-witnessed `IntegrationCell` commit batch.
pub const MAX_BATCH_REFACTOR_FILES_CELL: usize = 40;
/// Maximum weighted ELOC additions for plain `SubAgent` commits (+50% over 180.0).
pub const MAX_BATCH_ADD_ELOC_SUBAGENT: f64 = 270.0;
/// Maximum weighted ELOC additions for refactor-witnessed `SubAgent` commits (+50% over 260.0).
pub const MAX_BATCH_REFACTOR_ADD_ELOC_SUBAGENT: f64 = 390.0;
/// Maximum weighted ELOC additions for plain `AgentCard` commits (+50% over 360.0).
pub const MAX_BATCH_ADD_ELOC_CARD: f64 = 540.0;
/// Maximum weighted ELOC additions for refactor-witnessed `AgentCard` commits (+50% over 500.0).
pub const MAX_BATCH_REFACTOR_ADD_ELOC_CARD: f64 = 750.0;
/// Target weighted ELOC additions for `IntegrationCell` commits (+50% over 360.0).
pub const TARGET_BATCH_ADD_ELOC_CELL: f64 = 540.0;
/// Maximum weighted ELOC additions for plain `IntegrationCell` commits (+50% over 540.0).
pub const MAX_BATCH_ADD_ELOC_CELL: f64 = 810.0;
/// Maximum weighted ELOC additions for refactor-witnessed `IntegrationCell` commits (+50% over 720.0).
pub const MAX_BATCH_REFACTOR_ADD_ELOC_CELL: f64 = 1080.0;

/// Maximum effective ELOC deletions per `SubAgent` commit batch.
pub const MAX_BATCH_DEL_ELOC_SUBAGENT: f64 = 120.0;
/// Maximum effective ELOC deletions per `AgentCard` commit batch.
pub const MAX_BATCH_DEL_ELOC_CARD: f64 = 240.0;
/// Maximum effective ELOC deletions per `IntegrationCell` commit batch.
pub const MAX_BATCH_DEL_ELOC_CELL: f64 = 360.0;
/// Empirical turnover admission ceiling for `SubAgent` commits.
pub const ADMISSION_CAP_SUBAGENT: f64 = 8.0;
/// Empirical turnover admission ceiling for `AgentCard` commits.
pub const ADMISSION_CAP_CARD: f64 = 15.0;
/// Empirical turnover admission ceiling for `IntegrationCell` commits.
pub const ADMISSION_CAP_CELL: f64 = 25.0;
/// Maximum total staged payload bytes for a `SubAgent` commit batch (256 KiB).
pub const MAX_BATCH_PAYLOAD_BYTES_SUBAGENT: u64 = 256 * 1024;
/// Maximum total staged payload bytes for an `AgentCard` commit batch (512 KiB).
pub const MAX_BATCH_PAYLOAD_BYTES_CARD: u64 = 512 * 1024;
/// Maximum total staged payload bytes for an `IntegrationCell` commit batch (1 MiB).
pub const MAX_BATCH_PAYLOAD_BYTES_CELL: u64 = 1024 * 1024;

/// Maximum consecutive low-turnover non-fix micro-commits before anti-spam block triggers.
pub const MAX_CONSECUTIVE_MICRO_COMMITS: usize = 3;
/// Unified turnover weight applied to deleted 5D ELOC in net batch turnover.
pub const DELETION_TURNOVER_WEIGHT: f64 = 0.8;

/// Hard ceiling on custom extension overrides persisted inside `TXPF` v3.
pub const MAX_CUSTOM_EXTENSION_RULES: usize = 256;
