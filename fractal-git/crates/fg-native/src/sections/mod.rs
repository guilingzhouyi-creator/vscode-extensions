//! Module: fg-native — Section Codec Facade
//! File Path: crates/fg-native/src/sections/mod.rs
//! Architecture Role: Aggregates the TAXC section codecs behind one import surface.
//! Dependencies & Triggers: Consumed by fg-repo and the Taxis CLI.
//! Responsibilities: Re-export the metadata, head, reference, and index codecs plus their record
//!   types.
//! Exit Semantics & Design Rationale: Pure re-export module; it holds no logic and therefore has
//!   no failure paths of its own.
//!
//! `FileMode` and `IndexStage` are re-exported from `fg_core` rather than defined here: the
//! in-memory index writes the same bytes through the same types, so a second definition would let
//! one layer accept a value the other rejects.

pub mod conf;
mod conf_codec;
pub mod head;
pub mod indx;
pub mod indx_flat;
pub mod meta;
pub mod oplog;
pub mod prom;
pub mod refs;
pub mod workflow;
pub mod worktree_registry;

pub use conf::{parse_dotted_key, ConfEntry, ConfSection};
pub use head::HeadState;
pub use indx::{IndexEntry, IndxSection, StatCache};
pub use indx_flat::{FlatIndxEntryRef, FlatIndxIter, FlatIndxView};
pub use meta::{LayoutMode, MetaSection, ObjectFormat, REPO_ID_LEN};
pub use oplog::{OpLogEntry, OpLogParts, OpLogSection, MAX_OPLOG_ENTRIES};
pub use prom::{
    PromSection, PromotionRecord, PromotionStatus, CHALLENGE_NONCE_LEN, MAX_PROM_HISTORY,
};
pub use refs::{RefRecord, RefsSection};
pub use workflow::WkflSection;
pub use worktree_registry::{WktrSection, WorktreeMode, WorktreeRecord, WorktreeTier};

pub use fg_core::models::{FileMode, IndexStage, RepoMode};
