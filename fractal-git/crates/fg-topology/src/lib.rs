//! Module: fg-topology — Fractal Topology and State Machine Facade
//! File Path: crates/fg-topology/src/lib.rs
//! Architecture Role: Manages self-similar fractal reference spaces, topological
//!   merge assertions, worktree lifecycle state machine transitions, Path Jail
//!   sandboxes, anti-inflation commit telemetry, and staged promotion UAC
//!   authorization ledgers.
//! Dependencies & Triggers: Upstream of Taxis CLI and test suites.
//! Responsibilities: Central facade for refs, promotion ledger, worktrees, and operation DAG.
//! Exit Semantics & Design Rationale: Exposes high-level state machine interfaces cleanly.
//!
//! Domain Governance Rules: FGT-TOP-001 (topology state machine facade), FGT-COR-001, FGT-LCK-001.
#![forbid(unsafe_code)]

pub mod acceptance;
pub mod audit_tree;
pub mod authorizer;
pub mod bisect;
pub mod blackboard;
pub mod branch_grammar;
pub mod conflict_tree;
pub mod fanout;
mod fractal_ref_ext;
pub mod history_rollup;
pub mod incremental_graph;
pub mod lineage;
pub mod manifold;
mod native_refs;
pub mod operation;
pub mod project_store;
pub mod promotion_ledger;
pub mod provenance;
pub mod refs;
pub mod refs_audit;
mod refs_protection;
#[cfg(test)]
mod refs_tests;
pub mod state_machine;
pub mod submodule;
pub mod telemetry;
pub mod verifier;
mod verifier_branch;
#[cfg(test)]
mod verifier_branch_tests;
pub mod worktree;

pub use acceptance::{read_commit_header, write_acceptance};
pub use audit_tree::{
    AuditArtifactEntry, AuditChildRollupMeta, AuditCommitSpec, AuditCommitTrace,
    AuditMaterializeResult, AuditTreeMaterializer,
};
pub use authorizer::{ElevationAuthorizer, StandardNonceAuthorizer};
pub use bisect::{BisectEngine, BisectState, BisectStep};
pub use blackboard::{DiskBlackboardStore, BLACKBOARD_DIR};
pub use conflict_tree::{AgentConflictSliceReport, ConflictSlice, ConflictTreeManager};
pub use fanout::{assert_fanout_available, assert_fanout_available_in};
pub use fg_native::policy_vault::{LoadedPolicyVault, PolicyVaultState, PolicyVaultStore};
pub use history_rollup::{HierarchicalHistoryRollup, MilestoneRollupEntry};
pub use incremental_graph::{
    IncrementalGraphStats, IncrementalQueryGraph, QueryEvalKind, QueryEvalOutcome, QueryKey,
    Revision, MAX_CACHED_NODES,
};
pub use lineage::{FractalLineageReceipt, LineageEventKind, LineageLedger, LineageRecordParams};
pub use manifold::{Riemann5DPhaseVector, TrinityManifoldEvaluator, TrinityManifoldSnapshot};
pub use operation::{Operation, OperationGraph, OperationMetadata, RepoViewSnapshot};
pub use project_store::{DiskProjectStore, PROJECTS_CACHE_FILE, PROJECTS_DIR};
pub use promotion_ledger::{PromotionLedgerData, PromotionStagingLedger};
pub use provenance::{DiskProvenanceStore, PROVENANCE_FILE};
pub use refs::{DiskRefStore, FractalRef, HeadState};
pub use state_machine::{FractalWorkspaceNode, WorktreeState};
pub use submodule::{SubmoduleController, SubmoduleStatus};
pub use telemetry::{
    CommitCountVerdict, CommitCounter, CommitTelemetryConfig, TelemetryCommitNode,
};
pub use verifier::TopologyVerifier;
pub use worktree::{FractalWorktree, PathJail, ScopeProjection};

/// Returns `true` when `<repo_dir>/repo.txc` (or its resolved common repo container) exists.
#[must_use]
pub fn has_native_container(repo_dir: &std::path::Path) -> bool {
    if fg_native::container_path(repo_dir).is_file() {
        return true;
    }
    let common_dir = PolicyVaultStore::resolve_common_repo_dir(repo_dir);
    common_dir != repo_dir && fg_native::container_path(&common_dir).is_file()
}

/// Reads one configuration value from a native TAXC container's `CONF` section, if present.
#[must_use]
pub fn read_native_conf_value(
    repo_dir: &std::path::Path,
    section: &str,
    subsection: Option<&str>,
    name: &str,
) -> Option<String> {
    let container = fg_native::container_path(repo_dir);
    if !container.is_file() {
        return None;
    }
    fg_native::RepoDocument::load_conf_section(&container)
        .ok()?
        .get(section, subsection, name)
        .map(str::to_owned)
}
