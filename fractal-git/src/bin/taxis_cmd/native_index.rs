//! Module: taxis_cmd::native_index — TAXC Container Staging Index Adapter
//! File Path: src/bin/taxis_cmd/native_index.rs
//! Architecture Role: Bridges CLI staging commands (`add`, `status`, `diff`, `commit`,
//!   `checkout`, `merge`, `reset`, `ls-files`, `write-tree`, `read-tree`, `apply`) to the
//!   authoritative `INDX` section inside `repo.txc` with zero loose `.taxis/index` files.
//! Dependencies & Triggers: Consumed by `RepoView::index`, `checkout`, `commit`, `stage`,
//!   `status_collect`, `diff`, `apply`, `plumbing_tree`, `worktree`, `verify`, and `gate_slice`.
//! Responsibilities: Load `IndxSection` into `StagingIndex`, convert flag and stat fields
//!   losslessly, and persist mutations via locked zero-copy `RepoDocument::update_indx_atomic`.
//! Exit Semantics & Design Rationale:
//!   - All staging writes acquire `ContainerFileLock` and update only the `INDX` section,
//!     eliminating dual-write mtime races and preventing any `.taxis/index` DIRC file on disk.
//!   - Returns `Ok(None)` when no `repo.txc` container exists so read-only plumbing against
//!     empty directories degrades cleanly without fabricating synthetic DIRC bytes.

use std::path::Path;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::IndexStage;
use fg_index::IndexEntry;
use fg_native::sections::indx::{
    IndexEntry as NativeIndexEntry, IndxSection, StatCache, FLAG_ASSUME_VALID, FLAG_INTENT_TO_ADD,
    FLAG_SKIP_WORKTREE,
};
use fg_native::RepoDocument;

const LINKED_INDEX_FILENAME: &str = "index.txi";

/// Authoritative in-memory view of the staging index backed by `repo.txc` `INDX` (or linked `index.txi`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StagingIndex {
    entries: Vec<IndexEntry>,
}

impl StagingIndex {
    /// Builds an empty staging index with zero allocations.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Returns every staged entry in canonical `(path, stage)` order.
    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Iterates over entries occupying `stage`.
    pub fn entries_at_stage(&self, stage: IndexStage) -> impl Iterator<Item = &IndexEntry> {
        self.entries
            .iter()
            .filter(move |entry| entry.stage == stage)
    }

    /// Loads the `INDX` section from linked `index.txi` or `<git_dir>/repo.txc`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] or [`FractalError::CorruptStore`] when `repo.txc` or
    /// `index.txi` exists but cannot be read or decoded cleanly.
    pub fn load(git_dir: &Path) -> FractalResult<Option<Self>> {
        if super::repo_view_locate::is_linked_worktree(git_dir) {
            let index_path = git_dir.join(LINKED_INDEX_FILENAME);
            let bytes = match std::fs::read(&index_path) {
                Ok(raw) => raw,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(Some(Self::empty()));
                }
                Err(err) => return Err(FractalError::Io(err)),
            };
            let section = IndxSection::decode(&bytes).map_err(map_native_err)?;
            return Ok(Some(Self::from_native_section_owned(section)));
        }
        let container_path = fg_native::container_path(git_dir);
        if !container_path.is_file() {
            return Ok(None);
        }
        let section = RepoDocument::load_indx_section(&container_path).map_err(map_native_err)?;
        Ok(Some(Self::from_native_section_owned(section)))
    }

    /// Atomically replaces linked `index.txi` or `<git_dir>/repo.txc` `INDX` under file lock.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] if no `repo.txc` container exists, or propagates
    /// lock, encode, and atomic rename failures.
    pub fn save_atomic(git_dir: &Path, entries: &[IndexEntry]) -> FractalResult<()> {
        if super::repo_view_locate::is_linked_worktree(git_dir) {
            let replacement = Self::to_native_section(entries)?;
            let encoded = replacement.encode().map_err(map_native_err)?;
            let _worktree_lock =
                fg_native::ContainerFileLock::acquire(&git_dir.join("worktree.lock"), 5000)
                    .map_err(map_native_err)?;
            return fg_core::write_file_atomic(
                &git_dir.join(LINKED_INDEX_FILENAME),
                &encoded,
                false,
            )
            .map_err(FractalError::Io);
        }
        let container_path = fg_native::container_path(git_dir);
        if !container_path.is_file() {
            return Err(FractalError::CorruptStore(format!(
                "native repository container '{}' not found; initialize with 'taxis init'",
                container_path.display()
            )));
        }
        let replacement = Self::to_native_section(entries)?;
        RepoDocument::replace_indx_atomic(&container_path, replacement).map_err(map_native_err)
    }

    /// Projects a decoded TAXC `IndxSection` onto `StagingIndex`.
    #[must_use]
    pub fn from_native_section(section: &IndxSection) -> Self {
        let entries = section
            .entries()
            .iter()
            .map(|entry| IndexEntry {
                path: entry.path.clone(),
                mode: entry.mode,
                oid: entry.oid,
                stage: entry.stage,
                size: entry.stat.size,
                mtime_seconds: entry.stat.mtime_secs,
                mtime_nanos: entry.stat.mtime_nanos,
                ctime_seconds: entry.stat.ctime_secs,
                ctime_nanos: entry.stat.ctime_nanos,
                dev: entry.stat.dev,
                ino: entry.stat.ino,
                assume_valid: (entry.flags & FLAG_ASSUME_VALID) != 0,
                skip_worktree: (entry.flags & FLAG_SKIP_WORKTREE) != 0,
                intent_to_add: (entry.flags & FLAG_INTENT_TO_ADD) != 0,
            })
            .collect();
        Self { entries }
    }

    /// Consumes a decoded TAXC `IndxSection` into `StagingIndex` without cloning paths.
    #[must_use]
    pub fn from_native_section_owned(section: IndxSection) -> Self {
        let entries = section
            .into_entries()
            .into_iter()
            .map(|entry| IndexEntry {
                path: entry.path,
                mode: entry.mode,
                oid: entry.oid,
                stage: entry.stage,
                size: entry.stat.size,
                mtime_seconds: entry.stat.mtime_secs,
                mtime_nanos: entry.stat.mtime_nanos,
                ctime_seconds: entry.stat.ctime_secs,
                ctime_nanos: entry.stat.ctime_nanos,
                dev: entry.stat.dev,
                ino: entry.stat.ino,
                assume_valid: (entry.flags & FLAG_ASSUME_VALID) != 0,
                skip_worktree: (entry.flags & FLAG_SKIP_WORKTREE) != 0,
                intent_to_add: (entry.flags & FLAG_INTENT_TO_ADD) != 0,
            })
            .collect();
        Self { entries }
    }

    /// Converts CLI `IndexEntry` records into a validated TAXC `IndxSection`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] if any entry violates `IndxSection` path invariants.
    pub fn to_native_section(entries: &[IndexEntry]) -> FractalResult<IndxSection> {
        let mut native_entries = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut flags = 0u8;
            if entry.assume_valid {
                flags |= FLAG_ASSUME_VALID;
            }
            if entry.skip_worktree {
                flags |= FLAG_SKIP_WORKTREE;
            }
            if entry.intent_to_add {
                flags |= FLAG_INTENT_TO_ADD;
            }
            native_entries.push(NativeIndexEntry {
                path: entry.path.clone(),
                mode: entry.mode,
                oid: entry.oid,
                stage: entry.stage,
                flags,
                stat: StatCache {
                    size: entry.size,
                    mtime_secs: entry.mtime_seconds,
                    mtime_nanos: entry.mtime_nanos,
                    ctime_secs: entry.ctime_seconds,
                    ctime_nanos: entry.ctime_nanos,
                    dev: entry.dev,
                    ino: entry.ino,
                    uid: 0,
                    gid: 0,
                },
            });
        }
        IndxSection::from_entries(native_entries).map_err(map_native_err)
    }
}

/// Maps a native container/section error onto [`FractalError`].
pub(crate) fn map_native_err(err: fg_native::NativeError) -> FractalError {
    match err {
        fg_native::NativeError::Io(io_err) => FractalError::Io(io_err),
        other => FractalError::CorruptStore(other.to_string()),
    }
}

/// Validated clean worktree stat update eligible for opportunistic `INDX` cache refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatRefreshUpdate {
    /// Repository-relative path of the stage-0 index entry.
    pub path: String,
    /// Verified object identifier that must still match the live `INDX` entry.
    pub expected_oid: fg_core::models::Oid,
    /// Verified file mode that must still match the live `INDX` entry.
    pub expected_mode: fg_core::models::FileMode,
    /// Fresh 64-bit worktree stat snapshot to persist.
    pub stat: fg_index::entry::EntryStat,
}

fn apply_stat_updates(indx: &mut IndxSection, updates: &[StatRefreshUpdate]) -> bool {
    let mut changed = false;
    for update in updates {
        let Some(existing) = indx.get_clean(&update.path) else {
            continue;
        };
        if existing.oid != update.expected_oid || existing.mode != update.expected_mode {
            continue;
        }
        let next_stat = StatCache {
            mtime_secs: update.stat.mtime_seconds,
            mtime_nanos: update.stat.mtime_nanos,
            ctime_secs: update.stat.ctime_seconds,
            ctime_nanos: update.stat.ctime_nanos,
            size: update.stat.size,
            dev: update.stat.dev,
            ino: update.stat.ino,
            uid: existing.stat.uid,
            gid: existing.stat.gid,
        };
        if existing.stat == next_stat {
            continue;
        }
        let mut updated = existing.clone();
        updated.stat = next_stat;
        if indx.upsert(updated).is_ok() {
            changed = true;
        }
    }
    changed
}

/// Opportunistically refreshes cached stat metadata in `INDX` without blocking on container locks.
///
/// Returns `Ok(true)` when refreshed stats were committed, or `Ok(false)` when the container lock
/// is contended, no native container exists, the volume is read-only, or no entry changed.
pub fn try_refresh_index_stats(
    view: &super::repo_view::RepoView,
    updates: &[StatRefreshUpdate],
) -> FractalResult<bool> {
    if updates.is_empty() {
        return Ok(false);
    }
    let git_dir = view.git_dir();
    if super::repo_view_locate::is_linked_worktree(git_dir) {
        let Ok(Some(_lock)) =
            fg_native::ContainerFileLock::try_acquire(&git_dir.join("worktree.lock"))
        else {
            return Ok(false);
        };
        let index_path = git_dir.join(LINKED_INDEX_FILENAME);
        let Ok(raw_bytes) = std::fs::read(&index_path) else {
            return Ok(false);
        };
        let Ok(mut section) = IndxSection::decode(&raw_bytes) else {
            return Ok(false);
        };
        if !apply_stat_updates(&mut section, updates) {
            return Ok(false);
        }
        let Ok(encoded) = section.encode() else {
            return Ok(false);
        };
        return Ok(fg_core::write_file_atomic(&index_path, &encoded, false).is_ok());
    }

    let container_path = fg_native::container_path(git_dir);
    if !container_path.is_file() {
        return Ok(false);
    }
    match RepoDocument::try_mutate_sections_atomic(&container_path, |txn| {
        let mut cloned = txn.indx()?.clone();
        if !apply_stat_updates(&mut cloned, updates) {
            return Ok(fg_native::MutationOutcome::Unchanged(false));
        }
        txn.replace_indx(cloned);
        Ok(fg_native::MutationOutcome::Commit(true))
    }) {
        Ok(Some(committed)) => Ok(committed),
        Ok(None) | Err(_) => Ok(false),
    }
}
