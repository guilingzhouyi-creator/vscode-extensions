//! Module: fg-index — Untracked Directory Cache (`UNTR`)
//! File Path: crates/fg-index/src/untracked_cache.rs
//! Architecture Role: Caches per-directory untracked files, subdirectories, and local `.gitignore`
//!   hashes keyed by directory modification time so `taxis status` skips unchanged directories.
//! Dependencies & Triggers: Embedded inside `WorktreeSidecarCache` (`worktree.txw`).
//! Responsibilities: Filesystem mtime reliability probing, deterministic bounded encoding/decoding,
//!   and fail-closed validation on corrupt inputs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const MAX_UNTR_DIRS: usize = 262_144;
const MAX_ENTRIES_PER_DIR: usize = 262_144;
const MAX_UNTR_STR_BYTES: usize = 16_384;
const MIN_DIR_RECORD_WIRE_BYTES: usize = 69;
const MIN_STR_WIRE_BYTES: usize = 4;

static PROBE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Cached untracked-scan state for a single worktree directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrDirRecord {
    /// Directory modification timestamp seconds relative to the Unix epoch.
    pub dir_mtime_secs: i64,
    /// Directory modification timestamp sub-second nanoseconds.
    pub dir_mtime_nanos: u32,
    /// SM3/SHA digest of `<dir>/.gitignore`, or all zeroes if absent.
    pub local_gitignore_hash: [u8; 32],
    /// Modification timestamp seconds of `<dir>/.gitignore` (`0` if absent).
    pub local_gitignore_mtime_secs: i64,
    /// Modification timestamp nanoseconds of `<dir>/.gitignore` (`0` if absent).
    pub local_gitignore_mtime_nanos: u32,
    /// Immediate untracked entry names discovered inside this directory.
    pub untracked_entries: Vec<String>,
    /// Immediate subdirectory names to traverse recursively.
    pub subdirs: Vec<String>,
    /// Whether this directory record is currently valid for reuse.
    pub valid: bool,
}

/// Persistent cache of per-directory untracked entries across the worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UntrackedCache {
    /// `true` once [`probe_fs_mtime_reliability`] confirmed reliable directory mtime updates.
    pub fs_mtime_verified: bool,
    /// Digest of global exclude files (`core.excludesFile` / repo exclude).
    pub global_exclude_hash: [u8; 32],
    /// Per-directory records keyed by normalized worktree-relative directory path.
    pub dirs: BTreeMap<String, UntrDirRecord>,
}

struct ProbeDirCleanup(PathBuf);

impl Drop for ProbeDirCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Probes whether the filesystem hosting `base_dir` updates directory `mtime` reliably when
/// files are created and deleted inside a directory.
///
/// Always cleans up its temporary probe directory before returning.
pub fn probe_fs_mtime_reliability(base_dir: &Path) -> bool {
    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe_dir = base_dir.join(format!(".taxis-mtime-probe-{}-{seq}", std::process::id()));
    if fs::create_dir(&probe_dir).is_err() {
        return false;
    }
    let _cleanup = ProbeDirCleanup(probe_dir.clone());

    let Ok(initial_meta) = fs::metadata(&probe_dir) else {
        return false;
    };
    let Ok(initial_mtime) = initial_meta.modified() else {
        return false;
    };

    let probe_file = probe_dir.join("probe.tmp");
    let Ok(file_handle) = fs::File::create(&probe_file) else {
        return false;
    };
    drop(file_handle);

    let after_create = fs::metadata(&probe_dir).and_then(|meta| meta.modified());
    if matches!(after_create, Ok(ts) if ts <= initial_mtime) {
        // Coarse clock-tick filesystems (such as Windows default 15.6ms ticks) need one tick.
        std::thread::sleep(Duration::from_millis(25));
    }

    if fs::remove_file(&probe_file).is_err() {
        return false;
    }
    let Ok(after_delete) = fs::metadata(&probe_dir).and_then(|meta| meta.modified()) else {
        return false;
    };
    after_delete > initial_mtime
}

impl UntrackedCache {
    /// Appends a deterministic little-endian binary representation into `out`.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.push(u8::from(self.fs_mtime_verified));
        out.extend_from_slice(&self.global_exclude_hash);
        out.extend_from_slice(&(self.dirs.len() as u32).to_le_bytes());
        for (dir_path, record) in &self.dirs {
            encode_str(out, dir_path);
            encode_dir_record(out, record);
        }
    }

    /// Decodes an [`UntrackedCache`] from `cursor`, returning `None` on corrupt or oversized input.
    pub fn decode_from(cursor: &mut &[u8]) -> Option<Self> {
        let verified_flag = read_bool(cursor)?;
        let global_exclude_hash = read_hash32(cursor)?;
        let dir_count = read_u32(cursor)? as usize;
        if dir_count > MAX_UNTR_DIRS
            || cursor.len() < dir_count.saturating_mul(MIN_DIR_RECORD_WIRE_BYTES)
        {
            return None;
        }
        let mut dirs = BTreeMap::new();
        for _ in 0..dir_count {
            let (dir_path, record) = decode_dir_entry(cursor)?;
            if dirs.insert(dir_path, record).is_some() {
                return None;
            }
        }
        Some(Self {
            fs_mtime_verified: verified_flag,
            global_exclude_hash,
            dirs,
        })
    }
}

fn encode_str(out: &mut Vec<u8>, text: &str) {
    let raw = text.as_bytes();
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(raw);
}

fn encode_str_list(out: &mut Vec<u8>, items: &[String]) {
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for entry in items {
        encode_str(out, entry);
    }
}

fn encode_dir_record(out: &mut Vec<u8>, record: &UntrDirRecord) {
    out.extend_from_slice(&record.dir_mtime_secs.to_le_bytes());
    out.extend_from_slice(&record.dir_mtime_nanos.to_le_bytes());
    out.extend_from_slice(&record.local_gitignore_hash);
    out.extend_from_slice(&record.local_gitignore_mtime_secs.to_le_bytes());
    out.extend_from_slice(&record.local_gitignore_mtime_nanos.to_le_bytes());
    out.push(u8::from(record.valid));
    encode_str_list(out, &record.untracked_entries);
    encode_str_list(out, &record.subdirs);
}

fn read_bytes<'a>(cursor: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    if cursor.len() < len {
        return None;
    }
    let (head, tail) = cursor.split_at(len);
    *cursor = tail;
    Some(head)
}

fn read_bool(cursor: &mut &[u8]) -> Option<bool> {
    match *read_bytes(cursor, 1)?.first()? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn read_u32(cursor: &mut &[u8]) -> Option<u32> {
    read_bytes(cursor, 4)?
        .try_into()
        .ok()
        .map(u32::from_le_bytes)
}

fn read_i64(cursor: &mut &[u8]) -> Option<i64> {
    read_bytes(cursor, 8)?
        .try_into()
        .ok()
        .map(i64::from_le_bytes)
}

fn read_hash32(cursor: &mut &[u8]) -> Option<[u8; 32]> {
    read_bytes(cursor, 32)?.try_into().ok()
}

fn decode_str(cursor: &mut &[u8]) -> Option<String> {
    let len = read_u32(cursor)? as usize;
    if len > MAX_UNTR_STR_BYTES {
        return None;
    }
    String::from_utf8(read_bytes(cursor, len)?.to_vec()).ok()
}

fn decode_str_list(cursor: &mut &[u8]) -> Option<Vec<String>> {
    let count = read_u32(cursor)? as usize;
    if count > MAX_ENTRIES_PER_DIR || cursor.len() < count.saturating_mul(MIN_STR_WIRE_BYTES) {
        return None;
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push(decode_str(cursor)?);
    }
    Some(entries)
}

fn decode_dir_entry(cursor: &mut &[u8]) -> Option<(String, UntrDirRecord)> {
    let dir_path = decode_str(cursor)?;
    let record = UntrDirRecord {
        dir_mtime_secs: read_i64(cursor)?,
        dir_mtime_nanos: read_u32(cursor)?,
        local_gitignore_hash: read_hash32(cursor)?,
        local_gitignore_mtime_secs: read_i64(cursor)?,
        local_gitignore_mtime_nanos: read_u32(cursor)?,
        valid: read_bool(cursor)?,
        untracked_entries: decode_str_list(cursor)?,
        subdirs: decode_str_list(cursor)?,
    };
    Some((dir_path, record))
}

#[cfg(test)]
mod tests {
    use super::{probe_fs_mtime_reliability, UntrDirRecord, UntrackedCache};
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn probe_mtime_reliability_succeeds_and_cleans_up() {
        let base = std::env::temp_dir().join(format!(
            "fg_index_untr_probe_{}_{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create probe parent");

        assert!(probe_fs_mtime_reliability(&base));
        let count = fs::read_dir(&base)
            .expect("read_dir")
            .filter_map(Result::ok)
            .count();
        assert_eq!(count, 0, "probe dir must be cleaned up");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn round_trip_and_corrupt_rejection() {
        let mut dirs = BTreeMap::new();
        dirs.insert(
            "".to_owned(),
            UntrDirRecord {
                dir_mtime_secs: 1_700_000_001,
                dir_mtime_nanos: 123_456_789,
                local_gitignore_hash: [0; 32],
                local_gitignore_mtime_secs: 0,
                local_gitignore_mtime_nanos: 0,
                untracked_entries: vec!["scratch.log".to_owned()],
                subdirs: vec!["src".to_owned()],
                valid: true,
            },
        );
        let cache = UntrackedCache {
            fs_mtime_verified: true,
            global_exclude_hash: [0x5A; 32],
            dirs,
        };

        let mut encoded = Vec::new();
        cache.encode_into(&mut encoded);
        let mut cursor = encoded.as_slice();
        let decoded = UntrackedCache::decode_from(&mut cursor).expect("decode");
        assert!(cursor.is_empty());
        assert_eq!(decoded, cache);

        let mut bad_bool = encoded.clone();
        bad_bool[0] = 2;
        assert!(UntrackedCache::decode_from(&mut bad_bool.as_slice()).is_none());

        let mut forged = vec![1u8];
        forged.extend_from_slice(&[0u8; 32]);
        forged.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(UntrackedCache::decode_from(&mut forged.as_slice()).is_none());
    }
}
