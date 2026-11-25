//! Module: fg-storage::ephemeral_overlay::layers — Overlay Stack & Projected View Inspection
//! File Path: crates/fg-storage/src/ephemeral_overlay/layers.rs
//! Architecture Role: Provides read-only LayerFS-style stack introspection (`inspect_layer_stack`)
//!   and scope-filtered effective tree projection (`project_overlay_tree`) over `.txo` sessions.
//! Dependencies & Triggers: Paired with [`super::OverlayStore`] and used by `taxis view layers|tree`.
//! Responsibilities: Compute deterministic per-layer delta statistics, detect corrupt sessions without
//!   mutating storage, and compose base trees with overlay mutations under an optional `ProjectionScope`.
//! Exit Semantics & Design Rationale:
//!   - Introspection never creates lock files or writes to disk; corrupt `.txo` layers remain reported
//!     as unhealthy summaries rather than crashing workspace inspection.

use std::collections::BTreeMap;
use std::io;

use fg_core::models::{compute_object_oid, FileMode, ObjectKind, Oid, ProjectionScope};

use super::codec::{EphemeralOverlay, OverlayEntry};
use super::ops_read::{BaseTreeEntry, OverlaySource};
use super::OverlayStore;

/// Metadata summary of a single persisted `.txo` overlay layer on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayLayerSummary {
    /// Session identifier (stem of `<session>.txo`).
    pub session: String,
    /// Anchor commit OID the overlay writes relative to.
    pub base_commit: Oid,
    /// Projection scope digest recorded when the overlay was initialized.
    pub scope_hash: u64,
    /// Number of upsert (add/modify) entries in this layer.
    pub upsert_count: usize,
    /// Number of delete tombstones in this layer.
    pub delete_count: usize,
    /// Total buffered payload bytes held across all upserts in this layer.
    pub total_overlay_bytes: usize,
    /// Whether CRC32C verification succeeded when decoding this layer.
    pub healthy: bool,
    /// Diagnostic detail when `healthy == false`.
    pub detail: Option<String>,
}

/// Effective visible tree entry projected across immutable ODB base + an ephemeral overlay layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedOverlayEntry {
    /// Repository-relative normalized path.
    pub path: String,
    /// Which storage layer provided the effective bytes/OID (`Base` vs `Overlay`).
    pub source: OverlaySource,
    /// POSIX file mode (`100644`, `100755`, `120000`).
    pub mode: FileMode,
    /// Effective Git blob OID (computed for overlay payloads without writing loose ODB objects).
    pub oid: Oid,
    /// Effective byte length for overlay entries, or `0` when served lazily from `Base`.
    pub size: usize,
}

impl OverlayStore {
    /// Inspects every `.txo` session file in deterministic session order without mutating disk.
    ///
    /// # Errors
    ///
    /// Propagates directory-listing I/O errors from [`Self::list_sessions`]. Per-session decode or
    /// CRC failures are captured inline in `OverlayLayerSummary { healthy: false, .. }` so callers
    /// can inspect healthy sibling layers alongside damaged ones.
    pub fn inspect_layer_stack(&self) -> io::Result<Vec<OverlayLayerSummary>> {
        let sessions = self.list_sessions()?;
        let mut layers = Vec::with_capacity(sessions.len());
        for session in sessions {
            let path = self.session_path(&session)?;
            match EphemeralOverlay::load_verified(&path) {
                Ok(overlay) => {
                    let mut upsert_count = 0usize;
                    let mut delete_count = 0usize;
                    let mut total_overlay_bytes = 0usize;
                    for entry in overlay.entries.values() {
                        match entry {
                            OverlayEntry::Upsert { bytes, .. } => {
                                upsert_count += 1;
                                total_overlay_bytes =
                                    total_overlay_bytes.saturating_add(bytes.len());
                            }
                            OverlayEntry::Delete => {
                                delete_count += 1;
                            }
                        }
                    }
                    layers.push(OverlayLayerSummary {
                        session,
                        base_commit: overlay.base_commit,
                        scope_hash: overlay.scope_hash,
                        upsert_count,
                        delete_count,
                        total_overlay_bytes,
                        healthy: true,
                        detail: None,
                    });
                }
                Err(reason) => {
                    layers.push(OverlayLayerSummary {
                        session,
                        base_commit: Oid::ZERO,
                        scope_hash: 0,
                        upsert_count: 0,
                        delete_count: 0,
                        total_overlay_bytes: 0,
                        healthy: false,
                        detail: Some(reason),
                    });
                }
            }
        }
        Ok(layers)
    }
}

/// Composes `base` tree entries with `overlay` mutations and filters by optional `scope`.
///
/// Tombstones (`OverlayEntry::Delete`) hide underlying base paths cleanly, and overlay upserts
/// shadow matching base paths with computed Git blob OIDs.
#[must_use]
pub fn project_overlay_tree(
    base: &BTreeMap<String, BaseTreeEntry>,
    overlay: &EphemeralOverlay,
    scope: Option<&ProjectionScope>,
) -> Vec<ProjectedOverlayEntry> {
    let mut projected = Vec::with_capacity(base.len() + overlay.entries.len());

    for (rel_path, base_entry) in base {
        if overlay.entries.contains_key(rel_path) {
            continue;
        }
        if scope.is_some_and(|filter| !filter.admits(rel_path)) {
            continue;
        }
        projected.push(ProjectedOverlayEntry {
            path: rel_path.clone(),
            source: OverlaySource::Base,
            mode: base_entry.mode,
            oid: base_entry.oid,
            size: 0,
        });
    }

    for (rel_path, entry) in &overlay.entries {
        let OverlayEntry::Upsert { bytes, mode } = entry else {
            continue;
        };
        if scope.is_some_and(|filter| !filter.admits(rel_path)) {
            continue;
        }
        projected.push(ProjectedOverlayEntry {
            path: rel_path.clone(),
            source: OverlaySource::Overlay,
            mode: *mode,
            oid: compute_object_oid(ObjectKind::Blob, bytes),
            size: bytes.len(),
        });
    }

    projected.sort_by(|left, right| left.path.cmp(&right.path));
    projected
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use fg_core::models::{
        compute_object_oid, FileMode, ObjectKind, Oid, ProjectionScope, ProjectionTier,
    };

    use super::super::codec::{EphemeralOverlay, OverlayEntry};
    use super::super::ops_read::{BaseTreeEntry, OverlaySource};
    use super::{project_overlay_tree, OverlayStore};

    fn test_temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fg-layers-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir temp layers");
        dir
    }

    #[test]
    fn layer_stack_reports_counts_and_projected_tree_shadows_tombstones() {
        let root = test_temp_dir("stack");
        let store = OverlayStore::open(root.clone());
        let base_oid = Oid::from_bytes([0x11; 20]);
        let mut overlay = EphemeralOverlay::empty(base_oid, 42);
        overlay.entries.insert(
            "crates/fg-core/new.rs".to_owned(),
            OverlayEntry::Upsert {
                bytes: b"pub fn added() {}\n".to_vec(),
                mode: FileMode::RegularFile,
            },
        );
        overlay
            .entries
            .insert("crates/fg-core/old.rs".to_owned(), OverlayEntry::Delete);
        store.save("agent-alpha", &overlay).expect("save overlay");

        let stack = store.inspect_layer_stack().expect("inspect stack");
        assert_eq!(stack.len(), 1);
        assert_eq!(stack[0].session, "agent-alpha");
        assert_eq!(stack[0].upsert_count, 1);
        assert_eq!(stack[0].delete_count, 1);
        assert!(stack[0].healthy);
        assert_eq!(stack[0].total_overlay_bytes, b"pub fn added() {}\n".len());

        let mut base = BTreeMap::new();
        base.insert(
            "crates/fg-core/old.rs".to_owned(),
            BaseTreeEntry {
                oid: compute_object_oid(ObjectKind::Blob, b"old"),
                mode: FileMode::RegularFile,
            },
        );
        base.insert(
            "crates/fg-core/kept.rs".to_owned(),
            BaseTreeEntry {
                oid: compute_object_oid(ObjectKind::Blob, b"kept"),
                mode: FileMode::RegularFile,
            },
        );
        base.insert(
            "docs/readme.md".to_owned(),
            BaseTreeEntry {
                oid: compute_object_oid(ObjectKind::Blob, b"doc"),
                mode: FileMode::RegularFile,
            },
        );

        let scope = ProjectionScope::restricted(
            ProjectionTier::AgentCard,
            vec!["crates/fg-core/**".to_owned()],
            Vec::new(),
        )
        .expect("restricted scope");
        let entries = project_overlay_tree(&base, &overlay, Some(&scope));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "crates/fg-core/kept.rs");
        assert_eq!(entries[0].source, OverlaySource::Base);
        assert_eq!(entries[1].path, "crates/fg-core/new.rs");
        assert_eq!(entries[1].source, OverlaySource::Overlay);

        let _ = std::fs::remove_dir_all(&root);
    }
}
