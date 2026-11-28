//! Module: fg-storage::ephemeral_overlay — Persistent CRC32C VFS Overlay Session Store
//! File Path: crates/fg-storage/src/ephemeral_overlay/mod.rs
//! Architecture Role: Manages session-scoped `.taxis/cache/overlays/<session>.txo` files so
//!   agents can perform zero-disk exploration and sequential edits before flushing incrementally.

pub mod codec;
pub mod layers;
pub mod ops_read;
pub mod ops_write;
pub mod paths;
#[cfg(test)]
mod unit_tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use fg_core::models::Oid;

pub use codec::{EphemeralOverlay, OverlayEntry};
pub use layers::{project_overlay_tree, OverlayLayerSummary, ProjectedOverlayEntry};
pub use ops_read::{
    vfs_diff_summary, vfs_grep, vfs_list, vfs_read, vfs_stat, BaseTreeEntry, OverlaySource,
    VfsDiffSummary, VfsGrepHit, VfsStat,
};
pub use ops_write::{
    flush_overlay_to_worktree, vfs_edit_replace, vfs_edit_splice, vfs_remove, vfs_write,
    VfsEditOutcome, VfsFlushStats,
};
pub use paths::{normalize_overlay_rel_path, validate_session_id};

/// Subdirectory under `<common_dir>` storing serialized `.txo` overlays.
pub const OVERLAY_SUBDIR: &str = "cache/overlays";
const LOCK_TIMEOUT_MS: u64 = fg_core::constants::runtime::CONTAINER_LOCK_TIMEOUT_MS;

/// Health summary emitted by [`OverlayStore::inspect_health`] for `taxis doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayHealthSummary {
    pub present: bool,
    pub session_count: usize,
    pub healthy: bool,
    pub detail: String,
}

/// Pruning counters returned by [`OverlayStore::prune_all`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayPruneReport {
    pub sessions_removed: usize,
}

/// Store managing persistent `TXOV` session overlay files under `<common_dir>/cache/overlays`.
pub struct OverlayStore {
    root: PathBuf,
}

impl OverlayStore {
    /// Opens an overlay store at `root`.
    #[must_use]
    pub fn open(root: PathBuf) -> Self {
        Self { root }
    }

    /// Opens `<common_dir>/cache/overlays`.
    #[must_use]
    pub fn open_default(common_dir: &Path) -> Self {
        Self::open(common_dir.join(OVERLAY_SUBDIR))
    }

    /// Returns the store directory path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Loads an existing session overlay or returns an empty one anchored to `base_commit`.
    pub fn load_or_init(
        &self,
        session: &str,
        base_commit: Oid,
        scope_hash: u64,
    ) -> io::Result<EphemeralOverlay> {
        let path = self.session_path(session)?;
        if !path.is_file() {
            return Ok(EphemeralOverlay::empty(base_commit, scope_hash));
        }
        let loaded = EphemeralOverlay::load_verified(&path)
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidData, reason))?;
        if loaded.base_commit != Oid::ZERO
            && base_commit != Oid::ZERO
            && loaded.base_commit != base_commit
            && !loaded.entries.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "overlay session '{}' is anchored to {}, not {}; clear or commit first",
                    session,
                    loaded.base_commit.to_hex(),
                    base_commit.to_hex()
                ),
            ));
        }
        Ok(loaded)
    }

    /// Atomically persists an overlay session to disk under an advisory file lock.
    pub fn save(&self, session: &str, overlay: &EphemeralOverlay) -> io::Result<()> {
        let path = self.session_path(session)?;
        fs::create_dir_all(&self.root)?;
        let lock_path = self.session_lock_path(session)?;
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire overlay lock: {err}")))?;
        overlay.save_atomic(&path)
    }

    /// Deletes a persisted session overlay file if it exists.
    pub fn clear(&self, session: &str) -> io::Result<bool> {
        let path = self.session_path(session)?;
        let lock_path = self.session_lock_path(session)?;
        if !path.exists() {
            return Ok(false);
        }
        fs::create_dir_all(&self.root)?;
        let _lock = fg_native::ContainerFileLock::acquire(&lock_path, LOCK_TIMEOUT_MS)
            .map_err(|err| io::Error::other(format!("acquire overlay clear lock: {err}")))?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Lists all active session identifiers in sorted order.
    pub fn list_sessions(&self) -> io::Result<Vec<String>> {
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }
        let mut sessions = Vec::new();
        for dir_entry in fs::read_dir(&self.root)? {
            let child = dir_entry?;
            let path = child.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("txo") {
                if let Some(stem) = path.file_stem().and_then(|name| name.to_str()) {
                    sessions.push(stem.to_owned());
                }
            }
        }
        sessions.sort();
        Ok(sessions)
    }

    /// Verifies CRC32C integrity of all `.txo` session files for `taxis doctor`.
    #[must_use]
    pub fn inspect_health(&self) -> OverlayHealthSummary {
        let Ok(sessions) = self.list_sessions() else {
            return OverlayHealthSummary {
                present: self.root.exists(),
                session_count: 0,
                healthy: false,
                detail: "unable to scan overlay directory".to_owned(),
            };
        };
        if sessions.is_empty() {
            return OverlayHealthSummary {
                present: self.root.exists(),
                session_count: 0,
                healthy: true,
                detail: "no ephemeral overlays active".to_owned(),
            };
        }
        for session in &sessions {
            if let Ok(path) = self.session_path(session) {
                if let Err(err) = EphemeralOverlay::load_verified(&path) {
                    return corrupt_overlay_summary(sessions.len(), session, &err);
                }
            }
        }
        OverlayHealthSummary {
            present: true,
            session_count: sessions.len(),
            healthy: true,
            detail: format!("{} ephemeral overlay session(s) verified", sessions.len()),
        }
    }

    /// Deletes all `.txo` overlay files (used by `taxis gc --prune-cache`).
    pub fn prune_all(&self) -> io::Result<OverlayPruneReport> {
        let sessions = self.list_sessions()?;
        let mut removed = 0usize;
        for session in sessions {
            if self.clear(&session)? {
                removed += 1;
            }
        }
        Ok(OverlayPruneReport {
            sessions_removed: removed,
        })
    }

    fn session_path(&self, session: &str) -> io::Result<PathBuf> {
        validate_session_id(session)?;
        Ok(self.root.join(format!("{session}.txo")))
    }

    fn session_lock_path(&self, session: &str) -> io::Result<PathBuf> {
        validate_session_id(session)?;
        Ok(self.root.join(format!("{session}.txo.lock")))
    }
}

#[cold]
fn corrupt_overlay_summary(session_count: usize, session: &str, err: &str) -> OverlayHealthSummary {
    OverlayHealthSummary {
        present: true,
        session_count,
        healthy: false,
        detail: format!("corrupt overlay '{session}.txo': {err}"),
    }
}
