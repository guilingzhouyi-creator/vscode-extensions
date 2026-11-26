//! Module: fg-algorithms::traverse::projection_diff — O(Delta_scoped) Tree-OID Pruned Diff
//! File Path: crates/fg-algorithms/src/traverse/projection_diff.rs
//! Architecture Role: Performs lockstep sorted Git tree traversal with OID-equality subtree skip
//!   and scope/fileset directory pruning, short-circuiting on the first admitted difference.
//! Dependencies & Triggers: Consumed by `log_projection`, `log --fileset`, and `taxis view commits`.
//! Responsibilities: Define `ScopeMatcher`, `tree_diff_touches_scope`, and `tree_diff_touches_fileset`.
//!
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

use std::cmp::Ordering;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{Oid, ProjectionScope};
use fg_object::{GitTreeEntryRef, GitTreeRef};

use self::walk::{cmp_tree_entries, diff_shared_entry, diff_unpaired_entry, next_tree_entry};
use crate::query::FilesetExpr;

/// Maximum directory nesting depth allowed during tree-diff traversal.
const MAX_TREE_DEPTH: usize = 128;

/// Shared mutable traversal context for recursive scoped tree diffs.
pub(super) struct DiffWalkCtx<'a, M, F> {
    pub(super) path_buf: String,
    pub(super) left_ancestors: Vec<Oid>,
    pub(super) right_ancestors: Vec<Oid>,
    pub(super) matcher: &'a M,
    pub(super) read_payload: &'a F,
}

impl<'a, M, F> DiffWalkCtx<'a, M, F> {
    fn new(matcher: &'a M, read_payload: &'a F) -> Self {
        Self {
            path_buf: String::with_capacity(128),
            left_ancestors: Vec::with_capacity(16),
            right_ancestors: Vec::with_capacity(16),
            matcher,
            read_payload,
        }
    }
}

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
    let mut ctx = DiffWalkCtx::new(scope, read_payload);
    diff_tree_pair((left_tree, Some(right_tree)), &mut ctx)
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
    let mut ctx = DiffWalkCtx::new(fileset, read_payload);
    diff_tree_pair((left_tree, Some(right_tree)), &mut ctx)
}

pub(super) fn diff_tree_pair<M, F, P>(
    trees: (Option<&Oid>, Option<&Oid>),
    ctx: &mut DiffWalkCtx<'_, M, F>,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    let (left_tree, right_tree) = trees;
    match (left_tree, right_tree) {
        (Some(l_oid), Some(r_oid)) if l_oid == r_oid => return Ok(false),
        (None, None) => return Ok(false),
        _ => {}
    }

    let current_depth = ctx.left_ancestors.len().max(ctx.right_ancestors.len());
    if current_depth >= MAX_TREE_DEPTH {
        return Err(tree_depth_exceeded_err(current_depth));
    }
    if let Some(l_oid) = left_tree {
        if ctx.left_ancestors.contains(l_oid) {
            return Err(tree_cycle_err(l_oid));
        }
    }
    if let Some(r_oid) = right_tree {
        if ctx.right_ancestors.contains(r_oid) {
            return Err(tree_cycle_err(r_oid));
        }
    }

    if let Some(l_oid) = left_tree {
        ctx.left_ancestors.push(*l_oid);
    }
    if let Some(r_oid) = right_tree {
        ctx.right_ancestors.push(*r_oid);
    }

    let outcome = diff_tree_pair_streams(trees, ctx);

    if left_tree.is_some() {
        ctx.left_ancestors.pop();
    }
    if right_tree.is_some() {
        ctx.right_ancestors.pop();
    }
    outcome
}

fn diff_tree_pair_streams<M, F, P>(
    trees: (Option<&Oid>, Option<&Oid>),
    ctx: &mut DiffWalkCtx<'_, M, F>,
) -> FractalResult<bool>
where
    M: ScopeMatcher,
    F: Fn(&Oid) -> FractalResult<P>,
    P: AsRef<[u8]>,
{
    let (left_tree, right_tree) = trees;
    let left_payload = match left_tree {
        Some(oid) => Some((ctx.read_payload)(oid)?),
        None => None,
    };
    let right_payload = match right_tree {
        Some(oid) => Some((ctx.read_payload)(oid)?),
        None => None,
    };

    let mut left_iter = left_payload
        .as_ref()
        .map(|payload| GitTreeRef::from_bytes(payload.as_ref()).iter());
    let mut right_iter = right_payload
        .as_ref()
        .map(|payload| GitTreeRef::from_bytes(payload.as_ref()).iter());

    let mut left_cur: Option<GitTreeEntryRef<'_>> = next_tree_entry(&mut left_iter)?;
    let mut right_cur: Option<GitTreeEntryRef<'_>> = next_tree_entry(&mut right_iter)?;

    loop {
        match (left_cur, right_cur) {
            (Some(left_entry), Some(right_entry)) => {
                match cmp_tree_entries(&left_entry, &right_entry) {
                    Ordering::Equal => {
                        if diff_shared_entry(&left_entry, &right_entry, ctx)? {
                            return Ok(true);
                        }
                        left_cur = next_tree_entry(&mut left_iter)?;
                        right_cur = next_tree_entry(&mut right_iter)?;
                    }
                    Ordering::Less => {
                        if diff_unpaired_entry(&left_entry, true, ctx)? {
                            return Ok(true);
                        }
                        left_cur = next_tree_entry(&mut left_iter)?;
                    }
                    Ordering::Greater => {
                        if diff_unpaired_entry(&right_entry, false, ctx)? {
                            return Ok(true);
                        }
                        right_cur = next_tree_entry(&mut right_iter)?;
                    }
                }
            }
            (Some(left_entry), None) => {
                if diff_unpaired_entry(&left_entry, true, ctx)? {
                    return Ok(true);
                }
                left_cur = next_tree_entry(&mut left_iter)?;
            }
            (None, Some(right_entry)) => {
                if diff_unpaired_entry(&right_entry, false, ctx)? {
                    return Ok(true);
                }
                right_cur = next_tree_entry(&mut right_iter)?;
            }
            (None, None) => break,
        }
    }

    Ok(false)
}

#[cold]
fn tree_depth_exceeded_err(depth: usize) -> FractalError {
    FractalError::CorruptStore(format!(
        "tree diff recursion exceeded maximum depth {MAX_TREE_DEPTH} (depth {depth})"
    ))
}

#[cold]
fn tree_cycle_err(oid: &Oid) -> FractalError {
    FractalError::CorruptStore(format!(
        "cyclic tree reference detected at {}",
        oid.to_hex()
    ))
}

#[path = "projection_diff_walk.rs"]
mod walk;

#[cfg(test)]
#[path = "projection_diff_tests.rs"]
mod projection_diff_tests;
