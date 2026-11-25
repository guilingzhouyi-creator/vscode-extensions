//! Module: fg-algorithms::traverse::projection_diff — O(Delta_scoped) Tree-OID Pruned Diff
//! File Path: crates/fg-algorithms/src/traverse/projection_diff.rs
//! Architecture Role: Performs lockstep sorted Git tree traversal with OID-equality subtree skip
//!   and scope/fileset directory pruning, short-circuiting on the first admitted difference.
//! Dependencies & Triggers: Consumed by `log_projection`, `log --fileset`, and `taxis view commits`.
//! Responsibilities: Define `ScopeMatcher`, `tree_diff_touches_scope`, and `tree_diff_touches_fileset`.
//!
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

use std::cmp::Ordering;

use fg_core::error::FractalResult;
use fg_core::models::{Oid, ProjectionScope};

use self::walk::{
    cmp_tree_entries, collect_sorted_entries, diff_shared_entry, diff_unpaired_entry,
};
use crate::query::FilesetExpr;

/// Abstract matcher bridging `ProjectionScope` and `FilesetExpr` for O(Delta_scoped) tree diffs.
pub trait ScopeMatcher {
    /// Returns `false` only when no descendant inside directory `dir` can match.
    fn may_contain_dir(&self, dir: &str) -> bool;
    /// Returns `true` when candidate file path `path` is admitted by this matcher.
    fn admits_path(&self, path: &str) -> bool;
}

impl ScopeMatcher for ProjectionScope {
    fn may_contain_dir(&self, dir: &str) -> bool {
        self.may_contain(dir)
    }

    fn admits_path(&self, path: &str) -> bool {
        self.admits(path)
    }
}

impl ScopeMatcher for FilesetExpr {
    fn may_contain_dir(&self, dir: &str) -> bool {
        FilesetExpr::may_contain_dir(self, dir)
    }

    fn admits_path(&self, path: &str) -> bool {
        self.matches(path)
    }
}

/// Reports whether the diff between `left_tree` (`None` = empty root tree) and `right_tree`
/// touches at least one path admitted by `scope`, skipping identical subtree OIDs and out-of-scope
/// directories without reading their tree payloads (`O(Delta_scoped)`).
///
/// # Errors
///
/// Propagates tree-read or malformed-tree errors encountered inside reachable candidate subtrees.
pub fn tree_diff_touches_scope<F, P>(
    left_tree: Option<&Oid>,
    right_tree: &Oid,
    scope: &ProjectionScope,
    read_payload: &F,
) -> FractalResult<bool>
where
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    if left_tree == Some(right_tree) {
        return Ok(false);
    }
    if scope.is_whole() {
        return Ok(true);
    }
    let mut path_buf = String::with_capacity(128);
    diff_tree_pair(
        left_tree,
        Some(right_tree),
        &mut path_buf,
        scope,
        read_payload,
    )
}

/// Reports whether the diff between `left_tree` (`None` = empty root tree) and `right_tree`
/// touches at least one path matched by `fileset`, pruning identical subtree OIDs and unreached
/// directories without opening their tree payloads.
///
/// # Errors
///
/// Propagates tree-read or malformed-tree errors encountered inside reachable candidate subtrees.
pub fn tree_diff_touches_fileset<F, P>(
    left_tree: Option<&Oid>,
    right_tree: &Oid,
    fileset: &FilesetExpr,
    read_payload: &F,
) -> FractalResult<bool>
where
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    if left_tree == Some(right_tree) || matches!(fileset, FilesetExpr::None) {
        return Ok(false);
    }
    if matches!(fileset, FilesetExpr::All) {
        return Ok(true);
    }
    let mut path_buf = String::with_capacity(128);
    diff_tree_pair(
        left_tree,
        Some(right_tree),
        &mut path_buf,
        fileset,
        read_payload,
    )
}

pub(super) fn diff_tree_pair<M, F, P>(
    left_tree: Option<&Oid>,
    right_tree: Option<&Oid>,
    path_buf: &mut String,
    matcher: &M,
    read_payload: &F,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    match (left_tree, right_tree) {
        (Some(l_oid), Some(r_oid)) if l_oid == r_oid => return Ok(false),
        (None, None) => return Ok(false),
        _ => {}
    }

    let left_payload = match left_tree {
        Some(oid) => Some(read_payload(oid)?),
        None => None,
    };
    let right_payload = match right_tree {
        Some(oid) => Some(read_payload(oid)?),
        None => None,
    };

    let left_entries = match left_payload.as_ref() {
        Some(payload) => collect_sorted_entries(payload.as_ref())?,
        None => Vec::new(),
    };
    let right_entries = match right_payload.as_ref() {
        Some(payload) => collect_sorted_entries(payload.as_ref())?,
        None => Vec::new(),
    };

    let mut left_idx = 0usize;
    let mut right_idx = 0usize;
    while left_idx < left_entries.len() || right_idx < right_entries.len() {
        match (left_entries.get(left_idx), right_entries.get(right_idx)) {
            (Some(left_entry), Some(right_entry)) => {
                match cmp_tree_entries(left_entry, right_entry) {
                    Ordering::Equal => {
                        if diff_shared_entry(
                            left_entry,
                            right_entry,
                            path_buf,
                            matcher,
                            read_payload,
                        )? {
                            return Ok(true);
                        }
                        left_idx += 1;
                        right_idx += 1;
                    }
                    Ordering::Less => {
                        if diff_unpaired_entry(left_entry, true, path_buf, matcher, read_payload)? {
                            return Ok(true);
                        }
                        left_idx += 1;
                    }
                    Ordering::Greater => {
                        if diff_unpaired_entry(right_entry, false, path_buf, matcher, read_payload)?
                        {
                            return Ok(true);
                        }
                        right_idx += 1;
                    }
                }
            }
            (Some(left_entry), None) => {
                if diff_unpaired_entry(left_entry, true, path_buf, matcher, read_payload)? {
                    return Ok(true);
                }
                left_idx += 1;
            }
            (None, Some(right_entry)) => {
                if diff_unpaired_entry(right_entry, false, path_buf, matcher, read_payload)? {
                    return Ok(true);
                }
                right_idx += 1;
            }
            (None, None) => break,
        }
    }

    Ok(false)
}

#[path = "projection_diff_walk.rs"]
mod walk;

#[cfg(test)]
#[path = "projection_diff_tests.rs"]
mod projection_diff_tests;
