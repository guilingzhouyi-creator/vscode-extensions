//! Module: fg-object — Canonical Git Object Codecs Facade
//! File Path: crates/fg-object/src/lib.rs
//! Architecture Role: Pure Git object format codec engine (Blob, Tree, Commit, annotated Tag) for
//!   Fractal Git.
//! Dependencies & Triggers: Upstream of fg-storage, fg-index, fg-topology, and Taxis CLI.
//! Responsibilities: Facade re-exporting owned and zero-copy borrowed Git object models, exposing
//!   codec capabilities and loose-object header boundary validation.
//! Exit Semantics & Design Rationale: Centralizes object model exports with immutable facades and
//!   deterministic header bounds checks (`ARCH-FAC-001`, `FGT-OBJ-001`).
//!
//! Domain Governance Rules: FGT-OBJ-001 (object model facade), FGT-COR-001, FGT-PRF-001.
#![forbid(unsafe_code)]
//!
//! `FileMode` is deliberately *not* re-exported here: it lives in `fg_core::models` because the
//! index and the native container need it without depending on the object codec. Callers that
//! already depend on `fg-object` should import it from `fg_core::models::FileMode` so there is
//! exactly one path to the type.

use fg_core::models::ObjectKind;

pub mod blob;
pub mod borrowed;
pub mod commit;
pub mod tag;
pub mod tree;

pub use blob::GitBlob;
pub use borrowed::{GitCommitRef, GitTreeEntryRef, GitTreeIter, GitTreeRef, SmallParentList};
pub use commit::GitCommit;
pub use tag::{GitTag, TagCodecError};
pub use tree::{GitTree, GitTreeEntry};

/// Canonical schema version of the `fg-object` codec facade.
pub const OBJECT_CODEC_SCHEMA_VERSION: u16 = 1;

/// Maximum valid byte length of a canonical Git loose header (`"<kind> <decimal-len>\0"`).
pub const MAX_OBJECT_HEADER_LEN: usize = fg_core::models::git_object_id::MAX_OBJECT_HEADER_LEN;

/// Immutable capability manifest describing the supported Git object codecs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectCodecCapabilities {
    /// Facade contract schema version.
    pub schema_version: u16,
    /// Whether zero-copy borrowed tree and commit views are enabled.
    pub supports_borrowed_zero_copy: bool,
    /// Whether annotated Git tag encoding/decoding is enabled.
    pub supports_canonical_tags: bool,
    /// Hard ceiling in bytes accepted for a canonical Git loose header.
    pub max_header_bytes: usize,
}

/// Returns the compile-time immutable capability descriptor for `fg-object`.
pub const fn object_codec_capabilities() -> ObjectCodecCapabilities {
    ObjectCodecCapabilities {
        schema_version: OBJECT_CODEC_SCHEMA_VERSION,
        supports_borrowed_zero_copy: true,
        supports_canonical_tags: true,
        max_header_bytes: MAX_OBJECT_HEADER_LEN,
    }
}

/// Reports whether `fg-object` provides a zero-copy borrowed parser for `kind`.
pub const fn supports_zero_copy_codec(kind: ObjectKind) -> bool {
    matches!(kind, ObjectKind::Tree | ObjectKind::Commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_capabilities_work() {
        let caps = object_codec_capabilities();
        assert_eq!(caps.schema_version, OBJECT_CODEC_SCHEMA_VERSION);
        assert!(caps.supports_borrowed_zero_copy);
        assert_eq!(caps.max_header_bytes, MAX_OBJECT_HEADER_LEN);
        assert!(supports_zero_copy_codec(ObjectKind::Tree));
        assert!(supports_zero_copy_codec(ObjectKind::Commit));
        assert!(!supports_zero_copy_codec(ObjectKind::Blob));
    }
}
