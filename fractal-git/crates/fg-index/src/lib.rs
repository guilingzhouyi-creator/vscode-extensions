//! Module: fg-index — Lockless Staging Index Facade
//! File Path: crates/fg-index/src/lib.rs
//! Architecture Role: Manages in-memory staging state, multi-stage conflict slots during Agent
//!   branch merges, and hierarchical Git tree reconstruction.
//! Dependencies & Triggers: Upstream of fg-storage, fg-topology, and Taxis CLI index workflows.
//! Responsibilities: Staging slots, the in-memory index, dirty worktree collision detection,
//!   ignore/attribute matching, and stage conflict resolution.
//! Exit Semantics & Design Rationale:
//!   - `FileMode` and `IndexStage` are re-exported from `fg-core` rather than redefined here. The
//!     on-disk INDX section decodes the same bytes, so a second definition would let one layer
//!     accept a value the other rejects.
//!   - The entry type is named [`StagingEntry`]; no alias is kept for its former name. Two names
//!     for one type split call sites and hide which name is authoritative.
//!
//! Domain Governance Rules: FGT-IDX-001 (index staging facade), FGT-COR-001, FGT-LCK-001.
#![deny(unsafe_code)]

pub mod attributes;
pub mod cache_tree;
pub mod config;
mod config_format;
pub mod conflict_stage;
pub mod dense_index;
pub mod dirty_guard;
pub mod entry;
pub mod fs_enum;
#[cfg(windows)]
#[allow(unsafe_code)]
mod fs_enum_win;
pub mod ignore;
pub mod lockless_tree;
pub mod submodules;
pub mod untracked_cache;
pub mod worktree_cache;

pub use attributes::{blob_has_crlf, to_git_bytes, AttributeSet, AutoCrlf, CrlfAction};
pub use cache_tree::CacheTreeNode;
pub use config::{write_config_entry, RepoConfig};
pub use conflict_stage::ConflictStageSlot;
pub use dense_index::{
    ConflictSparseSet, DenseIndexColumns, DenseIndexIter, GermanPathView, IndexEntryRef,
};
pub use dirty_guard::{DirtyCollision, DirtyCollisionKind, DirtyWorktreeGuard};
pub use entry::{IndexEntry, StagingEntry};
pub use fg_core::crc32c as crc32c_castagnoli;
pub use fg_core::models::quarantine::{
    self, default_quarantine_dir, IsolateMutationRequest, QuarantineRecord, QuarantineRegistry,
    QuarantineStatus,
};
pub use fs_enum::{for_each_dir_entry_fast, read_dir_fast, FastDirEntry};
pub use ignore::{parse_line, IgnoreMatch, IgnoreMatcher, IgnorePattern};
pub use lockless_tree::InMemoryIndexTree;
pub use submodules::GitModules;
pub use untracked_cache::{probe_fs_mtime_reliability, UntrDirRecord, UntrackedCache};
pub use worktree_cache::{IndexFingerprintInput, WorktreeSidecarCache};

pub use fg_core::models::{FileMode, IndexStage};
