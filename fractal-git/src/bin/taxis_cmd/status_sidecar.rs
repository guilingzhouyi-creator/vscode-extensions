//! Module: taxis_cmd::status_sidecar — Ephemeral Worktree Sidecar (`worktree.txw`) Coordinator
//! File Path: src/bin/taxis_cmd/status_sidecar.rs
//! Architecture Role: Loads, validates, constructs, and atomically persists `.taxis/cache/worktree.txw`
//!   (`WorktreeSidecarCache`) carrying `CacheTreeNode` (`TREE`), `UntrackedCache` (`UNTR`), and the
//!   daemon FSMonitor epoch bound cryptographically to the active `INDX` fingerprint.
//! Dependencies & Triggers: Consumed by `status_collect`, `status_untracked`, and `status_walk_subtree`.
//! Responsibilities: Index-fingerprint binding, canonical Git tree OID computation via `fg_object::GitTree`,
//!   global exclude digesting, directory mtime validation, and fail-closed sidecar I/O.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::models::FileMode;
use fg_index::entry::EntryStat;
use fg_index::{CacheTreeNode, IndexEntry, IndexFingerprintInput, WorktreeSidecarCache};
use fg_object::{GitTree, GitTreeEntry};

use super::native_index::StatRefreshUpdate;
use super::repo_view::RepoView;

#[path = "status_sidecar_untr.rs"]
mod untr;
pub(super) use untr::{
    collect_untr_entries, compute_global_exclude_hash, is_untr_subtree_fresh, read_dir_untr_stamp,
    verify_or_probe_mtime_reliability,
};

const SIDECAR_DIR: &str = "cache";
const SIDECAR_FILE: &str = "worktree.txw";

/// Directory and optional local `.gitignore` timestamp/hash stamp for `UNTR` freshness checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DirUntrStamp {
    pub(super) dir_mtime_secs: i64,
    pub(super) dir_mtime_nanos: u32,
    pub(super) gitignore_hash: [u8; 32],
    pub(super) gitignore_mtime_secs: i64,
    pub(super) gitignore_mtime_nanos: u32,
}

/// Returns the worktree-scoped sidecar cache path `<git_dir>/cache/worktree.txw`.
pub(super) fn sidecar_path(git_dir: &Path) -> PathBuf {
    git_dir.join(SIDECAR_DIR).join(SIDECAR_FILE)
}

/// Computes the deterministic SM3 fingerprint over sorted stage-0 index entries, optionally
/// overlaying freshly committed stat-cache updates so the saved sidecar stays hot on Run 2.
pub(super) fn compute_stage_zero_fingerprint(
    stage_zero: &[&IndexEntry],
    refreshed: &[StatRefreshUpdate],
) -> [u8; 32] {
    let overrides: HashMap<&str, &EntryStat> = refreshed
        .iter()
        .map(|update| (update.path.as_str(), &update.stat))
        .collect();
    let inputs: Vec<IndexFingerprintInput<'_>> = stage_zero
        .iter()
        .map(|entry| {
            let stat = overrides
                .get(entry.path.as_str())
                .map_or_else(|| entry.stat(), |st| **st);
            let flags = u8::from(entry.assume_valid)
                | (u8::from(entry.skip_worktree) << 1)
                | (u8::from(entry.intent_to_add) << 2);
            IndexFingerprintInput {
                path: entry.path.as_str(),
                mode: entry.mode.to_u32(),
                oid: entry.oid,
                size: stat.size,
                mtime_secs: stat.mtime_seconds,
                mtime_nanos: stat.mtime_nanos,
                ctime_secs: stat.ctime_seconds,
                ctime_nanos: stat.ctime_nanos,
                dev: stat.dev,
                ino: stat.ino,
                flags,
            }
        })
        .collect();
    WorktreeSidecarCache::compute_index_fingerprint(&inputs)
}

/// Loads and validates `worktree.txw` against `fingerprint`, failing closed on any drift or error.
pub(super) fn load_sidecar(
    view: &RepoView,
    fingerprint: &[u8; 32],
) -> Option<WorktreeSidecarCache> {
    WorktreeSidecarCache::load_if_valid(&sidecar_path(view.git_dir()), fingerprint)
}

/// Persists `cache` atomically to `<git_dir>/cache/worktree.txw`, ignoring read-only I/O failures.
pub(super) fn save_sidecar_best_effort(view: &RepoView, cache: &WorktreeSidecarCache) {
    let target = sidecar_path(view.git_dir());
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = cache.save_atomic(&target);
}

/// Builds a canonical `CacheTreeNode` hierarchy directly from sorted stage-0 index entries in RAM.
pub(super) fn build_cache_tree_from_stage_zero(stage_zero: &[&IndexEntry]) -> CacheTreeNode {
    build_subtree("", "", stage_zero)
}

fn build_subtree(dir_name: &str, prefix: &str, slice: &[&IndexEntry]) -> CacheTreeNode {
    let (mut tree_entries, mut children) = (Vec::new(), Vec::new());
    let mut child_prefix = String::with_capacity(prefix.len() + 32);
    let (mut idx, mut any_invalid) = (0usize, false);

    while idx < slice.len() {
        let rel = &slice[idx].path[prefix.len()..];
        let Some(slash_pos) = rel.find('/') else {
            tree_entries.push(GitTreeEntry::new(slice[idx].mode, rel, slice[idx].oid));
            idx += 1;
            continue;
        };
        let child_name = &rel[..slash_pos];
        child_prefix.clear();
        child_prefix.push_str(prefix);
        child_prefix.push_str(child_name);
        child_prefix.push('/');
        let span_end = idx
            + slice[idx..].partition_point(|entry| entry.path.starts_with(child_prefix.as_str()));
        let child_node = if span_end == idx + 1
            && slice[idx].mode.is_tree()
            && slice[idx].path.len() == child_prefix.len()
        {
            sparse_cache_tree_leaf(child_name, slice[idx].oid)
        } else {
            build_subtree(child_name, &child_prefix, &slice[idx..span_end])
        };
        match child_node.tree_oid {
            Some(oid) => tree_entries.push(GitTreeEntry::new(FileMode::Directory, child_name, oid)),
            None => any_invalid = true,
        }
        children.push(child_node);
        idx = span_end;
    }

    children.sort_unstable_by(|left, right| left.dir_name.cmp(&right.dir_name));
    let entry_count = if any_invalid {
        -1
    } else {
        i32::try_from(slice.len()).unwrap_or(-1)
    };
    let tree_oid = (entry_count >= 0).then(|| *GitTree::new(tree_entries).oid());
    CacheTreeNode {
        dir_name: dir_name.to_owned(),
        entry_count,
        tree_oid,
        children,
    }
}

fn sparse_cache_tree_leaf(dir_name: &str, oid: fg_core::models::Oid) -> CacheTreeNode {
    CacheTreeNode {
        dir_name: dir_name.to_owned(),
        entry_count: 1,
        tree_oid: Some(oid),
        children: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::build_cache_tree_from_stage_zero;
    use fg_core::models::{FileMode, IndexStage, Oid};
    use fg_index::IndexEntry;
    use fg_object::{GitTree, GitTreeEntry};

    fn mk_entry(path: &str, seed: u8) -> IndexEntry {
        IndexEntry {
            path: path.to_owned(),
            mode: FileMode::RegularFile,
            oid: Oid::from_bytes([seed; 20]),
            stage: IndexStage::Normal,
            size: 10,
            mtime_seconds: 100,
            mtime_nanos: 0,
            ctime_seconds: 0,
            ctime_nanos: 0,
            dev: 0,
            ino: 0,
            assume_valid: false,
            skip_worktree: false,
            intent_to_add: false,
        }
    }

    #[test]
    fn cache_tree_matches_git_tree_oid_with_hyphen_directory_ordering() {
        let mut owned = [
            mk_entry("a-b/file.txt", 1),
            mk_entry("a/inner.txt", 2),
            mk_entry("root.txt", 3),
        ];
        owned.sort_by(|left, right| left.path.cmp(&right.path));
        let refs: Vec<&IndexEntry> = owned.iter().collect();
        let root = build_cache_tree_from_stage_zero(&refs);
        let exp_ab = GitTree::new(vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "file.txt",
            Oid::from_bytes([1; 20]),
        )]);
        let exp_a = GitTree::new(vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "inner.txt",
            Oid::from_bytes([2; 20]),
        )]);
        let exp_root = GitTree::new(vec![
            GitTreeEntry::new(FileMode::Directory, "a-b", *exp_ab.oid()),
            GitTreeEntry::new(FileMode::Directory, "a", *exp_a.oid()),
            GitTreeEntry::new(FileMode::RegularFile, "root.txt", Oid::from_bytes([3; 20])),
        ]);
        assert_eq!(
            (root.tree_oid, root.entry_count),
            (Some(*exp_root.oid()), 3)
        );
        let mut wire = Vec::new();
        root.encode_into(&mut wire);
        assert_eq!(
            fg_index::CacheTreeNode::decode_from(&mut wire.as_slice()),
            Some(root)
        );
    }
}
