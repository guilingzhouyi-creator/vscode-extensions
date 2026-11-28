//! Module: fg-core — Central Constants & SSOT Facade
//! File Path: crates/fg-core/src/constants/mod.rs
//! Architecture Role: Central domain constants aggregator and compile-time validation helpers
//!   across Git protocols, fractal namespaces, SSOT gate rules, benchmark metrics, and policies.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and immutable error contract guard
//! - `FGT-FAC-001`: Facade substantial burden (ELOC >= 15) and validation invariant guard
//! - `RCFG-RULE-DRIFT`: Full adherence to single source of truth rule catalog

pub mod branch;
pub mod cli;
pub mod edition;
pub mod env;
pub mod errors;
pub mod git;
pub mod metrics;
pub mod policy;
pub mod refs;
pub mod rules;
pub mod runtime;

pub use branch::*;
pub use cli::*;
pub use edition::*;
pub use env::*;
pub use errors::*;
pub use git::*;
pub use metrics::*;
pub use policy::*;
pub use refs::*;
pub use rules::*;
pub use runtime::*;

/// Validates whether a given rule identifier is a registered Fractal Git rule.
///
/// Ensures compliance with `RCFG-RULE-DRIFT` by verifying against the 46 authoritative rules.
#[inline]
pub fn is_registered_fgt_rule(rule_id: &str) -> bool {
    ALL_FGT_RULES.contains(&rule_id)
}

/// Validates whether a given string is a recognized benchmark metric key.
///
/// Prevents metric key drift between synthetic benches, baselines, and CI ratchets.
pub fn is_valid_benchmark_metric(metric_name: &str) -> bool {
    matches!(
        metric_name,
        METRIC_TREE_DIFF_STREAMING
            | METRIC_MYERS_DIFF_SWAR
            | METRIC_DAG_GENERATION_CUTOFF
            | METRIC_CORRECTED_COMMIT_DATE
            | METRIC_BLOOM_PATH_QUERY
            | METRIC_BUFFER_POOL_FREELIST
            | METRIC_BYTE_LRU_CACHE
            | METRIC_DAG_POSET_SCALE
            | METRIC_BLOOM_DENSE_HISTORY
            | METRIC_COMMIT_GUARD
            | METRIC_MONOREPO_SPARSE_DIFF
            | METRIC_CONCURRENT_TRANSACTIONS
            | METRIC_BIT_PARALLEL_MYERS
            | METRIC_FOSSIL_ROLLING_HASH
            | METRIC_FAST_CDC_STREAMING
            | METRIC_ROARING_BITMAP_OPS
            | METRIC_ELIAS_FANO_ACCESS
            | METRIC_IGNORE_GLOB_ADVERSARIAL
            | METRIC_PACK_WINDOW_LRU
            | METRIC_ODB_ROUTER_PACKED_COLD
            | METRIC_DAG_MERGE_BASE_DEEP
            | METRIC_IGNORE_MATCHER_REVERSE
            | METRIC_REPO_PATH_VALIDATE
            | METRIC_FAT_TEDDY_16BUCKET_SCAN
            | METRIC_REVSET_DAG_RANGE_POSET
            | METRIC_ELIAS_FANO_SUCCESSOR
            | METRIC_PACK_DELTA_SKETCH_SEARCH
            | METRIC_BIT_PARALLEL_WIDE_256
            | METRIC_AUDIT_LPT_PARALLEL_SLICES
    )
}

/// Validates whether a reference path belongs to the fractal namespace or standard system trunk.
#[inline]
pub fn is_recognized_ref_prefix(ref_path: &str) -> bool {
    ref_path.starts_with(REF_FRACTAL_PREFIX)
        || ref_path.starts_with(REF_HEADS_PREFIX)
        || ref_path == REF_HEAD
}

/// Formats a standardized elevation proposal summary report string.
pub fn format_elevation_proposal_summary(card_id: &str, task_desc: &str) -> String {
    format!(
        "Taxis Quality Gate: zero debt verification for task card [{}] - {}.",
        card_id, task_desc
    )
}
