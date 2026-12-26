//! Module: fg-index — Staging Entry
//! File Path: crates/fg-index/src/entry.rs
//! Architecture Role: The in-memory staging entry that every add, status, and commit path reads
//!   and writes, plus the canonical four-stage merge slot it may occupy.
//! Dependencies & Triggers: Utilized by the lockless staging tree, the merge engine, and the
//!   worktree slots; projected onto the on-disk INDX section by fg-native.
//! Responsibilities: Represent one staged path with its mode, object id, merge stage, and
//!   sparse-checkout marker.
//! Exit Semantics & Design Rationale:
//!   - The stage type is [`fg_core::models::IndexStage`], not a local copy. The on-disk INDX
//!     section decodes the same byte, so two enums would let the writer emit a value the reader
//!     rejects — a corruption only visible after a round trip.
//!   - The sparse-directory marker is derived from the mode and the trailing `/` rather than being
//!     an independent boolean. An independent flag can contradict the path it describes, and no
//!     consumer would know which one to trust.
//!   - The name is `StagingEntry`, not `VirtualIndexEntry`: "virtual" described a former design in
//!     which the tree was synthesized on read. The entry is concrete staging state now, and a name
//!     that asserts otherwise misleads every new reader.

use fg_core::models::{FileMode, IndexStage, Oid};

/// A single staged file entry within the in-memory index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagingEntry {
    /// Worktree-relative path using `/` separators; sparse directories end with `/`.
    pub path: String,
    /// Kind of file recorded.
    pub mode: FileMode,
    /// Object the entry resolves to.
    pub oid: Oid,
    /// Merge stage the entry belongs to.
    pub stage: IndexStage,
}

impl StagingEntry {
    /// Creates a resolved (stage 0) entry.
    pub fn new(path: impl Into<String>, mode: FileMode, oid: Oid) -> Self {
        Self {
            path: path.into(),
            mode,
            oid,
            stage: IndexStage::Normal,
        }
    }

    /// Creates an entry occupying an explicit merge stage.
    pub fn with_stage(
        path: impl Into<String>,
        mode: FileMode,
        oid: Oid,
        stage: IndexStage,
    ) -> Self {
        Self {
            path: path.into(),
            mode,
            oid,
            stage,
        }
    }

    /// Creates a collapsed sparse-checkout entry pointing at a pre-computed tree object.
    ///
    /// The path carries a trailing `/` because that is how Git distinguishes a collapsed subtree
    /// from a directory that still has staged children.
    pub fn new_sparse_directory(path: impl Into<String>, tree_oid: Oid) -> Self {
        let mut sparse_path = path.into();
        if !sparse_path.ends_with('/') {
            sparse_path.push('/');
        }
        Self {
            path: sparse_path,
            mode: FileMode::Directory,
            oid: tree_oid,
            stage: IndexStage::Normal,
        }
    }

    /// Reports whether this entry represents resolved content.
    pub fn is_resolved(&self) -> bool {
        self.stage.is_resolved()
    }

    /// Reports whether this entry is a collapsed sparse-checkout subtree.
    ///
    /// Derived from the two facts that define it rather than stored separately, so the marker can
    /// never disagree with the path it describes.
    pub fn is_sparse_directory(&self) -> bool {
        self.mode.is_tree() && self.path.ends_with('/')
    }
}

/// Full 64-bit filesystem stat snapshot for an index entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntryStat {
    /// File size in bytes.
    pub size: u64,
    /// Modification time, whole seconds since the Unix epoch.
    pub mtime_seconds: i64,
    /// Modification time, sub-second nanoseconds.
    pub mtime_nanos: u32,
    /// Status-change (or creation on Windows) time, whole seconds since the Unix epoch.
    pub ctime_seconds: i64,
    /// Status-change (or creation on Windows) time, sub-second nanoseconds.
    pub ctime_nanos: u32,
    /// Device identifier of the containing filesystem.
    pub dev: u64,
    /// Inode number within that device.
    pub ino: u64,
}

#[cfg(not(unix))]
fn system_time_to_unix_parts(time: std::time::SystemTime) -> (i64, u32) {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(dur) => (
            i64::try_from(dur.as_secs()).unwrap_or(i64::MAX),
            dur.subsec_nanos(),
        ),
        Err(before_epoch) => {
            let dur = before_epoch.duration();
            let secs = i64::try_from(dur.as_secs()).unwrap_or(i64::MAX);
            if dur.subsec_nanos() == 0 {
                (-secs, 0)
            } else {
                (-secs - 1, 1_000_000_000 - dur.subsec_nanos())
            }
        }
    }
}

/// Extracts a full 64-bit [`EntryStat`] snapshot from filesystem metadata.
pub fn stat_from_metadata(meta: &std::fs::Metadata) -> EntryStat {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        EntryStat {
            size: meta.len(),
            mtime_seconds: meta.mtime(),
            mtime_nanos: u32::try_from(meta.mtime_nsec().max(0)).unwrap_or(0),
            ctime_seconds: meta.ctime(),
            ctime_nanos: u32::try_from(meta.ctime_nsec().max(0)).unwrap_or(0),
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
    #[cfg(not(unix))]
    {
        let (mtime_seconds, mtime_nanos) = meta
            .modified()
            .ok()
            .map_or((0, 0), system_time_to_unix_parts);
        let (ctime_seconds, ctime_nanos) = meta
            .created()
            .ok()
            .map_or((0, 0), system_time_to_unix_parts);
        EntryStat {
            size: meta.len(),
            mtime_seconds,
            mtime_nanos,
            ctime_seconds,
            ctime_nanos,
            dev: 0,
            ino: 0,
        }
    }
}

/// One staged entry with its cached filesystem metadata and behavioural flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    /// Worktree-relative path using `/` separators.
    pub path: String,
    /// Kind of file recorded.
    pub mode: FileMode,
    /// Object the entry resolves to.
    pub oid: Oid,
    /// Merge stage the entry belongs to.
    pub stage: IndexStage,
    /// Cached `st_size` from the last hash.
    pub size: u64,
    /// Cached modification time, seconds since the epoch.
    pub mtime_seconds: i64,
    /// Cached modification time nanoseconds.
    pub mtime_nanos: u32,
    /// Cached status-change time, seconds since the epoch.
    pub ctime_seconds: i64,
    /// Cached status-change time nanoseconds.
    pub ctime_nanos: u32,
    /// Cached device identifier.
    pub dev: u64,
    /// Cached inode number.
    pub ino: u64,
    /// Whether the entry is marked assume-valid.
    pub assume_valid: bool,
    /// Whether the entry is marked skip-worktree.
    pub skip_worktree: bool,
    /// Whether the entry records an intent-to-add path.
    pub intent_to_add: bool,
}

impl IndexEntry {
    /// Projects this entry onto the minimal in-memory staging record.
    pub fn to_staging_entry(&self) -> StagingEntry {
        StagingEntry::with_stage(self.path.clone(), self.mode, self.oid, self.stage)
    }

    /// Extracts the cached 64-bit stat snapshot carried by this entry.
    pub const fn stat(&self) -> EntryStat {
        EntryStat {
            size: self.size,
            mtime_seconds: self.mtime_seconds,
            mtime_nanos: self.mtime_nanos,
            ctime_seconds: self.ctime_seconds,
            ctime_nanos: self.ctime_nanos,
            dev: self.dev,
            ino: self.ino,
        }
    }
}

#[cfg(test)]
mod tests {
    use fg_core::models::{FileMode, IndexStage, Oid};

    use super::StagingEntry;

    fn oid_from(seed: u8) -> Oid {
        let mut raw = [0u8; 20];
        raw[0] = seed;
        Oid::from_bytes(raw)
    }

    #[test]
    fn new_entry_is_resolved() {
        let entry = StagingEntry::new("a.txt", FileMode::RegularFile, oid_from(1));
        assert!(entry.is_resolved());
        assert_eq!(entry.stage, IndexStage::Normal);
        assert!(!entry.is_sparse_directory());
    }

    #[test]
    fn conflict_entry_is_not_resolved() {
        let entry = StagingEntry::with_stage(
            "a.txt",
            FileMode::RegularFile,
            oid_from(1),
            IndexStage::Theirs,
        );
        assert!(!entry.is_resolved());
    }

    #[test]
    fn sparse_directory_appends_missing_slash() {
        let entry = StagingEntry::new_sparse_directory("vendor", oid_from(2));
        assert_eq!(entry.path, "vendor/");
        assert!(entry.is_sparse_directory());
    }

    #[test]
    fn sparse_directory_keeps_existing_slash() {
        let entry = StagingEntry::new_sparse_directory("vendor/", oid_from(2));
        assert_eq!(entry.path, "vendor/");
    }

    #[test]
    fn directory_without_slash_is_not_sparse() {
        let entry = StagingEntry::new("src", FileMode::Directory, oid_from(3));
        assert!(!entry.is_sparse_directory());
    }

    #[test]
    fn regular_file_with_slash_is_not_sparse() {
        let entry = StagingEntry::new("weird/", FileMode::RegularFile, oid_from(4));
        assert!(!entry.is_sparse_directory());
    }

    #[test]
    fn stat_from_metadata_populates_size_and_timestamps() {
        let path = std::env::temp_dir().join(format!(
            "fg_entry_stat_{}_{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::write(&path, b"hello stat").expect("write temp file");
        let meta = std::fs::metadata(&path).expect("metadata");
        let stat = super::stat_from_metadata(&meta);
        assert_eq!(stat.size, 10);
        assert!(stat.mtime_seconds > 0);
        let _ = std::fs::remove_file(&path);
    }
}
