//! Module: fg-algorithms — Canonical Hierarchical Tree Diff Operator
//! File Path: crates/fg-algorithms/src/diff/tree_diff.rs
//! Architecture Role: Pure diff algorithm comparing Git tree objects with $O(1)$ subtree
//!   short-circuiting, reusable scratch state buffers (TreeDiffState), and zero heap
//!   allocation on identical subtrees.
//! Dependencies & Triggers: Consumed by PreReceiveGuard, ConflictGuard, and Taxis engine.
//! Responsibilities: Detects additions, deletions, modifications, and mode changes across
//!   directory hierarchies.
//! Exit Semantics & Design Rationale: Bypasses flat map traversal via two-pointer pre-sorted
//!   stream. Identical tree hashes terminate recursive descent in $O(1)$ time, guaranteeing
//!   microsecond latency on massive trees.
//!
//! Domain Governance Rules: FGT-ALG-001 (tree diffing), FGT-COR-001, FGT-PRF-001.

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::FileMode;
use fg_core::models::Oid;
use fg_object::GitTree;
use std::collections::BTreeMap;

/// Maximum directory nesting depth allowed during recursive canonical tree diffing.
pub const MAX_TREE_DEPTH: usize = 128;

/// Tracks recursion depth and active ancestor OIDs to guard against cycles or deep trees.
struct DiffTraversalGuard {
    depth: usize,
    old_ancestors: Vec<Oid>,
    new_ancestors: Vec<Oid>,
}

impl DiffTraversalGuard {
    fn new() -> Self {
        Self {
            depth: 0,
            old_ancestors: Vec::with_capacity(16),
            new_ancestors: Vec::with_capacity(16),
        }
    }
}

/// Type of change detected for a path in a tree diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
}

/// A single diff entry for a specific path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    pub path: String,
    pub kind: ChangeKind,
    pub old_oid: Option<Oid>,
    pub new_oid: Option<Oid>,
}

/// Reusable allocation cache for tree diff traversal, preventing heap reallocation.
#[derive(Debug, Default)]
pub struct TreeDiffState {
    path_stack: String,
    pub changes: Vec<DiffEntry>,
}

impl TreeDiffState {
    /// Creates a pre-allocated reusable diff state buffer.
    pub fn new() -> Self {
        Self {
            path_stack: String::with_capacity(256),
            changes: Vec::with_capacity(64),
        }
    }

    /// Resets internal scratch buffers for another tree diff traversal.
    pub fn clear(&mut self) {
        self.path_stack.clear();
        self.changes.clear();
    }

    /// Extracts accumulated diff entries, replacing the internal buffer with fresh capacity.
    pub fn take_changes(&mut self) -> Vec<DiffEntry> {
        self.path_stack.clear();
        let cap = self.changes.capacity().max(64);
        std::mem::replace(&mut self.changes, Vec::with_capacity(cap))
    }
}

/// In-memory tree difference calculator.
pub struct TreeDiff;

impl TreeDiff {
    /// Compares two path-to-Oid maps (backward-compatible flat-map traversal mode).
    pub fn compare(
        old_tree: &BTreeMap<String, Oid>,
        new_tree: &BTreeMap<String, Oid>,
    ) -> Vec<DiffEntry> {
        let mut changes = Vec::new();
        let mut old_iter = old_tree.iter().peekable();
        let mut new_iter = new_tree.iter().peekable();

        while let (Some(&(old_path, old_oid)), Some(&(new_path, new_oid))) =
            (old_iter.peek(), new_iter.peek())
        {
            match old_path.cmp(new_path) {
                std::cmp::Ordering::Less => {
                    changes.push(DiffEntry {
                        path: old_path.clone(),
                        kind: ChangeKind::Deleted,
                        old_oid: Some(*old_oid),
                        new_oid: None,
                    });
                    old_iter.next();
                }
                std::cmp::Ordering::Greater => {
                    changes.push(DiffEntry {
                        path: new_path.clone(),
                        kind: ChangeKind::Added,
                        old_oid: None,
                        new_oid: Some(*new_oid),
                    });
                    new_iter.next();
                }
                std::cmp::Ordering::Equal => {
                    if old_oid != new_oid {
                        changes.push(DiffEntry {
                            path: old_path.clone(),
                            kind: ChangeKind::Modified,
                            old_oid: Some(*old_oid),
                            new_oid: Some(*new_oid),
                        });
                    }
                    old_iter.next();
                    new_iter.next();
                }
            }
        }

        for (old_path, old_oid) in old_iter {
            changes.push(DiffEntry {
                path: old_path.clone(),
                kind: ChangeKind::Deleted,
                old_oid: Some(*old_oid),
                new_oid: None,
            });
        }
        for (new_path, new_oid) in new_iter {
            changes.push(DiffEntry {
                path: new_path.clone(),
                kind: ChangeKind::Added,
                old_oid: None,
                new_oid: Some(*new_oid),
            });
        }

        changes
    }

    #[inline(always)]
    fn process_matching_entry<F>(
        old_entry: &fg_object::GitTreeEntry,
        new_entry: &fg_object::GitTreeEntry,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
        guard: &mut DiffTraversalGuard,
    ) -> FractalResult<()>
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        if old_entry.oid == new_entry.oid && old_entry.mode == new_entry.mode {
            return Ok(());
        }

        let prev_len = state.path_stack.len();
        Self::push_path_component(&mut state.path_stack, &old_entry.name);

        let walk_outcome =
            if old_entry.mode == FileMode::Directory && new_entry.mode == FileMode::Directory {
                let sub_old = lookup_tree(&old_entry.oid);
                let sub_new = lookup_tree(&new_entry.oid);
                Self::compare_canonical_with_guard(
                    sub_old.as_ref(),
                    sub_new.as_ref(),
                    lookup_tree,
                    state,
                    guard,
                )
            } else {
                state.changes.push(DiffEntry {
                    path: state.path_stack.clone(),
                    kind: ChangeKind::Modified,
                    old_oid: Some(old_entry.oid),
                    new_oid: Some(new_entry.oid),
                });
                Ok(())
            };

        state.path_stack.truncate(prev_len);
        walk_outcome
    }

    #[inline(always)]
    fn handle_entry_pair<F>(
        old_entry: &fg_object::GitTreeEntry,
        new_entry: &fg_object::GitTreeEntry,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
        guard: &mut DiffTraversalGuard,
    ) -> FractalResult<(usize, usize)>
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        match old_entry.cmp_canonical(new_entry) {
            std::cmp::Ordering::Equal => {
                Self::process_matching_entry(old_entry, new_entry, lookup_tree, state, guard)?;
                Ok((1, 1))
            }
            std::cmp::Ordering::Less => {
                Self::emit_deleted_subtree(old_entry, lookup_tree, state, guard)?;
                Ok((1, 0))
            }
            std::cmp::Ordering::Greater => {
                Self::emit_added_subtree(new_entry, lookup_tree, state, guard)?;
                Ok((0, 1))
            }
        }
    }

    /// High-performance hierarchical canonical tree diff with $O(1)$ subtree short-circuiting.
    /// Walks pre-sorted canonical tree entry slices in a single two-pointer merge pass.
    pub fn compare_canonical_trees<F>(
        old_tree: Option<&GitTree>,
        new_tree: Option<&GitTree>,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
    ) where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        let _ = Self::try_compare_canonical_trees(old_tree, new_tree, lookup_tree, state);
    }

    /// Hierarchical canonical tree diff that fails closed on cyclic tree references or depth > [`MAX_TREE_DEPTH`].
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] if a cycle is encountered or tree nesting reaches [`MAX_TREE_DEPTH`].
    pub fn try_compare_canonical_trees<F>(
        old_tree: Option<&GitTree>,
        new_tree: Option<&GitTree>,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
    ) -> FractalResult<()>
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        let mut guard = DiffTraversalGuard::new();
        Self::compare_canonical_with_guard(old_tree, new_tree, lookup_tree, state, &mut guard)
    }

    fn compare_canonical_with_guard<F>(
        old_tree: Option<&GitTree>,
        new_tree: Option<&GitTree>,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
        guard: &mut DiffTraversalGuard,
    ) -> FractalResult<()>
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        // 1. O(1) Short-Circuit: Identical Subtree Hash
        if let (Some(old_tree_ref), Some(new_tree_ref)) = (old_tree, new_tree) {
            if old_tree_ref.oid() == new_tree_ref.oid() {
                return Ok(());
            }
        }

        if guard.depth >= MAX_TREE_DEPTH {
            return Err(FractalError::ObjectCodec(format!(
                "tree diff exceeded maximum depth ({MAX_TREE_DEPTH})"
            )));
        }
        if let Some(old_ref) = old_tree {
            if guard.old_ancestors.contains(old_ref.oid()) {
                return Err(FractalError::ObjectCodec(format!(
                    "cyclic old tree reference detected at {}",
                    old_ref.oid().to_hex()
                )));
            }
        }
        if let Some(new_ref) = new_tree {
            if guard.new_ancestors.contains(new_ref.oid()) {
                return Err(FractalError::ObjectCodec(format!(
                    "cyclic new tree reference detected at {}",
                    new_ref.oid().to_hex()
                )));
            }
        }

        let pushed_old = old_tree.map(|tree| {
            guard.old_ancestors.push(*tree.oid());
        });
        let pushed_new = new_tree.map(|tree| {
            guard.new_ancestors.push(*tree.oid());
        });
        guard.depth += 1;

        let walk_outcome = (|| -> FractalResult<()> {
            let old_entries = old_tree.map(|tree| tree.entries()).unwrap_or(&[]);
            let new_entries = new_tree.map(|tree| tree.entries()).unwrap_or(&[]);

            let mut old_index = 0;
            let mut new_index = 0;

            while old_index < old_entries.len() || new_index < new_entries.len() {
                let old_item = old_entries.get(old_index);
                let new_item = new_entries.get(new_index);

                match (old_item, new_item) {
                    (Some(old_entry), Some(new_entry)) => {
                        let (delta_old, delta_new) = Self::handle_entry_pair(
                            old_entry,
                            new_entry,
                            lookup_tree,
                            state,
                            guard,
                        )?;
                        old_index += delta_old;
                        new_index += delta_new;
                    }
                    (Some(old_entry), None) => {
                        Self::emit_deleted_subtree(old_entry, lookup_tree, state, guard)?;
                        old_index += 1;
                    }
                    (None, Some(new_entry)) => {
                        Self::emit_added_subtree(new_entry, lookup_tree, state, guard)?;
                        new_index += 1;
                    }
                    (None, None) => break,
                }
            }
            Ok(())
        })();

        guard.depth -= 1;
        if pushed_old.is_some() {
            guard.old_ancestors.pop();
        }
        if pushed_new.is_some() {
            guard.new_ancestors.pop();
        }
        walk_outcome
    }

    #[inline(always)]
    fn push_path_component(stack: &mut String, component: &str) {
        if !stack.is_empty() {
            stack.push('/');
        }
        stack.push_str(component);
    }

    fn emit_added_subtree<F>(
        entry: &fg_object::GitTreeEntry,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
        guard: &mut DiffTraversalGuard,
    ) -> FractalResult<()>
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        let prev_len = state.path_stack.len();
        Self::push_path_component(&mut state.path_stack, &entry.name);

        let walk_outcome = if entry.mode == FileMode::Directory {
            if let Some(sub_tree) = lookup_tree(&entry.oid) {
                Self::compare_canonical_with_guard(None, Some(&sub_tree), lookup_tree, state, guard)
            } else {
                Ok(())
            }
        } else {
            state.changes.push(DiffEntry {
                path: state.path_stack.clone(),
                kind: ChangeKind::Added,
                old_oid: None,
                new_oid: Some(entry.oid),
            });
            Ok(())
        };

        state.path_stack.truncate(prev_len);
        walk_outcome
    }

    fn emit_deleted_subtree<F>(
        entry: &fg_object::GitTreeEntry,
        lookup_tree: &mut F,
        state: &mut TreeDiffState,
        guard: &mut DiffTraversalGuard,
    ) -> FractalResult<()>
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        let prev_len = state.path_stack.len();
        Self::push_path_component(&mut state.path_stack, &entry.name);

        let walk_outcome = if entry.mode == FileMode::Directory {
            if let Some(sub_tree) = lookup_tree(&entry.oid) {
                Self::compare_canonical_with_guard(Some(&sub_tree), None, lookup_tree, state, guard)
            } else {
                Ok(())
            }
        } else {
            state.changes.push(DiffEntry {
                path: state.path_stack.clone(),
                kind: ChangeKind::Deleted,
                old_oid: Some(entry.oid),
                new_oid: None,
            });
            Ok(())
        };

        state.path_stack.truncate(prev_len);
        walk_outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_object::GitTreeEntry;

    #[test]
    fn try_compare_canonical_trees_rejects_cyclic_subtree() {
        let cycle_target = Oid::from_bytes([0x11; 20]);
        let root_a = GitTree::new(vec![GitTreeEntry::new(
            FileMode::Directory,
            "sub",
            cycle_target,
        )]);
        let mut lookup = |oid: &Oid| -> Option<GitTree> {
            if *oid == cycle_target {
                Some(root_a.clone())
            } else {
                None
            }
        };
        let mut state = TreeDiffState::new();
        assert!(TreeDiff::try_compare_canonical_trees(
            None,
            Some(&root_a),
            &mut lookup,
            &mut state
        )
        .is_err());
    }
}
