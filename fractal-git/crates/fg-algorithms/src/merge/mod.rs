//! Module: fg-algorithms — Merge Operators Facade
//! File Path: crates/fg-algorithms/src/merge/mod.rs
//! Architecture Role: Merge conflict operators, three-way merge, and algebraic merge facades.
//! Dependencies & Triggers: Utilized by lockless tree staging and CLI commit/merge operations.
//! Responsibilities: Re-exports algebraic merge, 3-way merge, and virtual base synthesizer.
//! Exit Semantics & Design Rationale: Exposes cleanly decoupled merge primitives.

pub mod algebraic;
pub mod block_merge;
pub mod last_write_wins;
pub mod rename_merge;
pub mod text_merge;
pub mod three_way;
pub mod virtual_base;

pub use algebraic::AlgebraicMerge;
pub use block_merge::{BlockMergeResult, BlockThreeWayMerge};
pub use last_write_wins::{evaluate_lww_eligibility, select_lww_winner, LwwDecision, LwwRuleSet};
pub use rename_merge::RenameMergeEngine;
pub use text_merge::{TextMergeResult, TextThreeWayMerge};
pub use three_way::{
    CanonicalConflictEntry, CanonicalMergeResult, ConflictEntry, FastPathMerge, ThreeWayMerge,
    ThreeWayMergeResult,
};
pub use virtual_base::{
    three_way_linear_scan, CompactTreeEntry, PathArena, PathId, VirtualMergeBaseSynthesizer,
};
