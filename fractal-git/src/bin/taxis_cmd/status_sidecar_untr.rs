//! Module: taxis_cmd::status_sidecar_untr — `UNTR` Mtime Reliability & Exclude Digestion Helpers
//! File Path: src/bin/taxis_cmd/status_sidecar_untr.rs
//! Architecture Role: Validates directory mtimes, `.gitignore` digests, global exclude hashes,
//!   and cached `UNTR` subtrees for `status_sidecar`.
//! Dependencies & Triggers: Submodule of `status_sidecar`, re-exported to `status_untracked`,
//!   `status_collect`, and `status_walk_subtree`.
//! Responsibilities: Global exclude SM3 hashing, filesystem mtime reliability probing, directory
//!   `UNTR` stamp reading, and `UNTR` subtree freshness validation.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use fg_core::Sm3Hasher;
use fg_index::{probe_fs_mtime_reliability, AutoCrlf, UntrDirRecord, UntrackedCache};

use super::super::config;
use super::super::repo_view::RepoView;
use super::super::status::{StatusEntry, CODE_UNTRACKED};
use super::{DirUntrStamp, SIDECAR_DIR};

/// Computes an SM3 digest over global ignore/attribute files and status-affecting config knobs.
pub(in super::super) fn compute_global_exclude_hash(
    view: &RepoView,
    trust_ctime: bool,
) -> [u8; 32] {
    let mut hasher = Sm3Hasher::new();
    hasher.update(b"TXWC-GLOBAL-EXCL-V2\0");
    hash_optional_file(&mut hasher, &view.work_root().join(".gitignore"));
    hash_optional_file(&mut hasher, &view.common_dir().join("info").join("exclude"));
    match configured_excludes_file(view) {
        Some(excludes_path) => hash_optional_file(&mut hasher, &excludes_path),
        None => hasher.update(&[0]),
    }
    hash_optional_file(&mut hasher, &view.work_root().join(".gitattributes"));
    hash_optional_file(
        &mut hasher,
        &view.common_dir().join("info").join("attributes"),
    );
    let crlf_tag = match view.config().auto_crlf() {
        AutoCrlf::False => 0u8,
        AutoCrlf::Input => 1u8,
        AutoCrlf::True => 2u8,
    };
    hasher.update(&[
        crlf_tag,
        u8::from(trust_ctime),
        u8::from(view.config().trust_executable_bit()),
    ]);
    hasher.finalize()
}

fn configured_excludes_file(view: &RepoView) -> Option<PathBuf> {
    let key = fg_index::config::ConfigKey::new("core", None, "excludesfile").ok()?;
    let value =
        config::read_repo_value(config::ConfigTarget::RepoDir(view.common_dir()), &key).ok()??;
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

fn hash_optional_file(hasher: &mut Sm3Hasher, path: &Path) {
    match fs::read(path) {
        Ok(bytes) => {
            hasher.update(&[1]);
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
        }
        Err(io_err) if io_err.kind() == ErrorKind::NotFound => hasher.update(&[0]),
        Err(_) => hasher.update(&[2]),
    }
}

/// Returns `true` if directory mtime reliability was previously verified or passes a live probe.
pub(in super::super) fn verify_or_probe_mtime_reliability(
    view: &RepoView,
    prev: Option<&UntrackedCache>,
) -> bool {
    if prev.is_some_and(|cache| cache.fs_mtime_verified) {
        return true;
    }
    let cache_dir = view.git_dir().join(SIDECAR_DIR);
    fs::create_dir_all(&cache_dir).is_ok() && probe_fs_mtime_reliability(&cache_dir)
}

fn meta_mtime_unix(meta: &fs::Metadata) -> Option<(i64, u32)> {
    match meta.modified().ok()?.duration_since(UNIX_EPOCH) {
        Ok(dur) => Some((i64::try_from(dur.as_secs()).ok()?, dur.subsec_nanos())),
        Err(before) => {
            let dur = before.duration();
            let secs = i64::try_from(dur.as_secs()).ok()?;
            let nsec = dur.subsec_nanos();
            Some(if nsec == 0 {
                (-secs, 0)
            } else {
                (-secs - 1, 1_000_000_000 - nsec)
            })
        }
    }
}

/// Reads the current directory mtime and optional local `.gitignore` mtime/hash for `dir`,
/// failing closed (`None`) if `.gitignore` exists as a non-file or cannot be read cleanly.
pub(in super::super) fn read_dir_untr_stamp(dir: &Path) -> Option<DirUntrStamp> {
    let (dir_mtime_secs, dir_mtime_nanos) = meta_mtime_unix(&fs::metadata(dir).ok()?)?;
    let ignore_path = dir.join(".gitignore");
    let (gitignore_mtime_secs, gitignore_mtime_nanos, gitignore_hash) =
        match fs::metadata(&ignore_path) {
            Ok(ignore_meta) if ignore_meta.is_file() => {
                let (secs, nanos) = meta_mtime_unix(&ignore_meta)?;
                let bytes = fs::read(&ignore_path).ok()?;
                let mut hasher = Sm3Hasher::new();
                hasher.update(&bytes);
                (secs, nanos, hasher.finalize())
            }
            Ok(_) => return None,
            Err(io_err) if io_err.kind() == ErrorKind::NotFound => (0, 0, [0u8; 32]),
            Err(_) => return None,
        };
    Some(DirUntrStamp {
        dir_mtime_secs,
        dir_mtime_nanos,
        gitignore_hash,
        gitignore_mtime_secs,
        gitignore_mtime_nanos,
    })
}

/// Checks whether a cached directory record matches the live directory and `.gitignore` metadata.
pub(in super::super) fn dir_record_matches_disk(dir: &Path, record: &UntrDirRecord) -> bool {
    record.valid
        && read_dir_untr_stamp(dir).is_some_and(|live| {
            live.dir_mtime_secs == record.dir_mtime_secs
                && live.dir_mtime_nanos == record.dir_mtime_nanos
                && live.gitignore_mtime_secs == record.local_gitignore_mtime_secs
                && live.gitignore_mtime_nanos == record.local_gitignore_mtime_nanos
                && live.gitignore_hash == record.local_gitignore_hash
        })
}

/// Recursively verifies that `rel_dir` and every recorded descendant in `untr` have unchanged mtimes.
pub(in super::super) fn is_untr_subtree_fresh(
    work_root: &Path,
    rel_dir: &str,
    untr: &UntrackedCache,
) -> bool {
    let Some(record) = untr.dirs.get(rel_dir) else {
        return false;
    };
    let abs_dir = if rel_dir.is_empty() {
        work_root.to_path_buf()
    } else {
        work_root.join(rel_dir)
    };
    if !dir_record_matches_disk(&abs_dir, record) {
        return false;
    }
    let mut child_rel = String::with_capacity(rel_dir.len() + 32);
    for sub in &record.subdirs {
        child_rel.clear();
        if !rel_dir.is_empty() {
            child_rel.push_str(rel_dir);
            child_rel.push('/');
        }
        child_rel.push_str(sub);
        if !is_untr_subtree_fresh(work_root, &child_rel, untr) {
            return false;
        }
    }
    true
}

/// Collects all cached untracked entries across `untr` sorted canonically as `StatusEntry` values.
pub(in super::super) fn collect_untr_entries(untr: &UntrackedCache) -> Vec<StatusEntry> {
    let mut entries: Vec<StatusEntry> = untr
        .dirs
        .values()
        .flat_map(|rec| rec.untracked_entries.iter())
        .map(|path| StatusEntry::new(CODE_UNTRACKED, CODE_UNTRACKED, path))
        .collect();
    entries.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    entries
}
