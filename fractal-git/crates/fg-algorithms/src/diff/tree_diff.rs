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
use fg_core::models::{FileMode, Oid};
use fg_object::{GitTree, GitTreeEntry, GitTreeEntryRef, GitTreeIter, GitTreeRef};
use std::collections::BTreeMap;

/// Maximum directory nesting depth allowed during recursive canonical tree diffing.
pub use fg_core::constants::runtime::MAX_TREE_DEPTH;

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
    old_ancestors: Vec<Oid>,
    new_ancestors: Vec<Oid>,
    pub changes: Vec<DiffEntry>,
}

impl TreeDiffState {
    /// Creates a pre-allocated reusable diff state buffer.
    pub fn new() -> Self {
        Self {
            path_stack: String::with_capacity(256),
            old_ancestors: Vec::with_capacity(16),
            new_ancestors: Vec::with_capacity(16),
            changes: Vec::with_capacity(64),
        }
    }

    /// Resets internal scratch buffers for another tree diff traversal.
    pub fn clear(&mut self) {
        self.path_stack.clear();
        self.old_ancestors.clear();
        self.new_ancestors.clear();
        self.changes.clear();
    }

    /// Extracts accumulated diff entries, replacing the internal buffer with fresh capacity.
    pub fn take_changes(&mut self) -> Vec<DiffEntry> {
        self.path_stack.clear();
        self.old_ancestors.clear();
        self.new_ancestors.clear();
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
        let mut read = |id: &Oid| lookup_tree(id).map(TreeSource::Owned::<&[u8]>);
        let ot = old_tree.map(|t| (t.oid(), TreeCursor::Owned(t.entries(), 0)));
        let nt = new_tree.map(|t| (t.oid(), TreeCursor::Owned(t.entries(), 0)));
        DiffWalker::run(&mut read, state, ot, nt)
    }

    /// Zero-copy hierarchical canonical tree diff over borrowed [`GitTreeRef`] payloads,
    /// failing closed on malformed entries, cycles, or depth >= [`MAX_TREE_DEPTH`].
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] on malformed tree bytes, cyclic references, or
    /// nesting depth reaching [`MAX_TREE_DEPTH`].
    pub fn try_compare_canonical_tree_refs<F, P>(
        old_tree: Option<(&Oid, GitTreeRef<'_>)>,
        new_tree: Option<(&Oid, GitTreeRef<'_>)>,
        lookup_tree_bytes: &mut F,
        state: &mut TreeDiffState,
    ) -> FractalResult<()>
    where
        F: FnMut(&Oid) -> Option<P>,
        P: AsRef<[u8]>,
    {
        let mut read = |id: &Oid| lookup_tree_bytes(id).map(TreeSource::Raw);
        let ot = old_tree.map(|(o, t)| (o, TreeCursor::Ref(t.iter())));
        let nt = new_tree.map(|(o, t)| (o, TreeCursor::Ref(t.iter())));
        DiffWalker::run(&mut read, state, ot, nt)
    }
}

enum TreeSource<P> {
    Owned(GitTree),
    Raw(P),
}
impl<P: AsRef<[u8]>> TreeSource<P> {
    fn cursor(&self) -> TreeCursor<'_> {
        match self {
            Self::Owned(t) => TreeCursor::Owned(t.entries(), 0),
            Self::Raw(p) => TreeCursor::Ref(GitTreeRef::from_bytes(p.as_ref()).iter()),
        }
    }
}

struct DiffWalker<'a, F> {
    lookup: &'a mut F,
    state: &'a mut TreeDiffState,
}

impl<F, P> DiffWalker<'_, F>
where
    F: FnMut(&Oid) -> Option<TreeSource<P>>,
    P: AsRef<[u8]>,
{
    fn run(
        lookup: &mut F,
        state: &mut TreeDiffState,
        ot: Option<(&Oid, TreeCursor<'_>)>,
        nt: Option<(&Oid, TreeCursor<'_>)>,
    ) -> FractalResult<()> {
        state.old_ancestors.clear();
        state.new_ancestors.clear();
        DiffWalker { lookup, state }.walk(ot, nt, 0)
    }
    fn walk(
        &mut self,
        old_tree: Option<(&Oid, TreeCursor<'_>)>,
        new_tree: Option<(&Oid, TreeCursor<'_>)>,
        depth: usize,
    ) -> FractalResult<()> {
        if let (Some((oo, _)), Some((no, _))) = (&old_tree, &new_tree) {
            if oo == no {
                return Ok(());
            }
        }
        if depth >= MAX_TREE_DEPTH {
            return Err(FractalError::ObjectCodec(format!(
                "tree diff exceeded depth ({MAX_TREE_DEPTH})"
            )));
        }
        if old_tree
            .as_ref()
            .is_some_and(|(o, _)| self.state.old_ancestors.contains(o))
            || new_tree
                .as_ref()
                .is_some_and(|(o, _)| self.state.new_ancestors.contains(o))
        {
            return Err(FractalError::ObjectCodec(
                "cyclic tree reference detected".into(),
            ));
        }
        let (ho, hn) = (old_tree.is_some(), new_tree.is_some());
        if let Some((o, _)) = &old_tree {
            self.state.old_ancestors.push(**o);
        }
        if let Some((o, _)) = &new_tree {
            self.state.new_ancestors.push(**o);
        }
        let (mut oc, mut nc) = (
            old_tree.map_or(TreeCursor::Owned(&[], 0), |(_, c)| c),
            new_tree.map_or(TreeCursor::Owned(&[], 0), |(_, c)| c),
        );
        let out = self.walk_cursors(&mut oc, &mut nc, depth + 1);
        if ho {
            self.state.old_ancestors.pop();
        }
        if hn {
            self.state.new_ancestors.pop();
        }
        out
    }
    fn walk_cursors(
        &mut self,
        oc: &mut TreeCursor<'_>,
        nc: &mut TreeCursor<'_>,
        depth: usize,
    ) -> FractalResult<()> {
        let (mut old_c, mut new_c) = (oc.next_entry()?, nc.next_entry()?);
        while old_c.is_some() || new_c.is_some() {
            match (old_c, new_c) {
                (Some(o), Some(n)) => match cmp_canonical_parts(o.mode, o.name, n.mode, n.name) {
                    std::cmp::Ordering::Equal => {
                        self.match_entry(o, n, depth)?;
                        old_c = oc.next_entry()?;
                        new_c = nc.next_entry()?;
                    }
                    std::cmp::Ordering::Less => {
                        self.emit_entry(o, ChangeKind::Deleted, depth)?;
                        old_c = oc.next_entry()?;
                    }
                    std::cmp::Ordering::Greater => {
                        self.emit_entry(n, ChangeKind::Added, depth)?;
                        new_c = nc.next_entry()?;
                    }
                },
                (Some(o), None) => {
                    self.emit_entry(o, ChangeKind::Deleted, depth)?;
                    old_c = oc.next_entry()?;
                }
                (None, Some(n)) => {
                    self.emit_entry(n, ChangeKind::Added, depth)?;
                    new_c = nc.next_entry()?;
                }
                (None, None) => break,
            }
        }
        Ok(())
    }
    fn with_path<R>(&mut self, name: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev = self.state.path_stack.len();
        if prev > 0 {
            self.state.path_stack.push('/');
        }
        self.state.path_stack.push_str(name);
        let r = f(self);
        self.state.path_stack.truncate(prev);
        r
    }
    fn match_entry(
        &mut self,
        o: GitTreeEntryRef<'_>,
        n: GitTreeEntryRef<'_>,
        depth: usize,
    ) -> FractalResult<()> {
        if o.oid == n.oid && o.mode == n.mode {
            return Ok(());
        }
        self.with_path(o.name, |w| {
            if o.mode == FileMode::Directory && n.mode == FileMode::Directory {
                let (so, sn) = ((w.lookup)(&o.oid), (w.lookup)(&n.oid));
                w.walk(
                    so.as_ref().map(|t| (&o.oid, t.cursor())),
                    sn.as_ref().map(|t| (&n.oid, t.cursor())),
                    depth,
                )
            } else {
                w.state.changes.push(DiffEntry {
                    path: w.state.path_stack.clone(),
                    kind: ChangeKind::Modified,
                    old_oid: Some(o.oid),
                    new_oid: Some(n.oid),
                });
                Ok(())
            }
        })
    }
    fn emit_entry(
        &mut self,
        e: GitTreeEntryRef<'_>,
        kind: ChangeKind,
        depth: usize,
    ) -> FractalResult<()> {
        self.with_path(e.name, |w| {
            if e.mode == FileMode::Directory {
                if let Some(sub) = (w.lookup)(&e.oid) {
                    let t = Some((&e.oid, sub.cursor()));
                    if kind == ChangeKind::Added {
                        return w.walk(None, t, depth);
                    }
                    if kind == ChangeKind::Deleted {
                        return w.walk(t, None, depth);
                    }
                }
                Ok(())
            } else {
                let (oo, no) = (
                    (kind != ChangeKind::Added).then_some(e.oid),
                    (kind != ChangeKind::Deleted).then_some(e.oid),
                );
                w.state.changes.push(DiffEntry {
                    path: w.state.path_stack.clone(),
                    kind,
                    old_oid: oo,
                    new_oid: no,
                });
                Ok(())
            }
        })
    }
}

enum TreeCursor<'a> {
    Owned(&'a [GitTreeEntry], usize),
    Ref(GitTreeIter<'a>),
}
impl<'a> TreeCursor<'a> {
    fn next_entry(&mut self) -> FractalResult<Option<GitTreeEntryRef<'a>>> {
        match self {
            Self::Owned(e, p) => {
                let next = e.get(*p).map(|r| GitTreeEntryRef {
                    mode: r.mode,
                    name: &r.name,
                    oid: r.oid,
                });
                if next.is_some() {
                    *p += 1;
                }
                Ok(next)
            }
            Self::Ref(iter) => iter.next().transpose(),
        }
    }
}

#[inline]
pub(crate) fn cmp_canonical_parts(
    lm: FileMode,
    ln: &str,
    rm: FileMode,
    rn: &str,
) -> std::cmp::Ordering {
    let (lb, rb) = (ln.as_bytes(), rn.as_bytes());
    let n = lb.len().min(rb.len());
    lb[..n].cmp(&rb[..n]).then_with(|| {
        let lc = lb.get(n).copied().or_else(|| lm.is_tree().then_some(b'/'));
        let rc = rb.get(n).copied().or_else(|| rm.is_tree().then_some(b'/'));
        lc.cmp(&rc).then_with(|| lm.is_tree().cmp(&rm.is_tree()))
    })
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
        let mut lookup = |oid: &Oid| (*oid == cycle_target).then(|| root_a.clone());
        let mut state = TreeDiffState::new();
        assert!(TreeDiff::try_compare_canonical_trees(
            None,
            Some(&root_a),
            &mut lookup,
            &mut state
        )
        .is_err());
    }

    #[test]
    fn zero_copy_tree_ref_diff_matches_owned_canonical_diff() {
        let reg = FileMode::RegularFile;
        let e = |m, n, b| GitTreeEntry::new(m, n, Oid::from_bytes([b; 20]));
        let d = |n, t: &GitTree| GitTreeEntry::new(FileMode::Directory, n, *t.oid());
        let same = GitTree::new(vec![e(reg, "k.rs", 1)]);
        let old_s = GitTree::new(vec![e(reg, "a.txt", 2)]);
        let new_s = GitTree::new(vec![e(reg, "a.txt", 3), e(FileMode::Symlink, "l", 4)]);
        let emp = GitTree::new(vec![]);
        let subs = [&same, &old_s, &new_s, &emp];
        let o = vec![
            e(reg, "foo-bar", 10),
            d("foo", &old_s),
            d("s", &same),
            e(reg, "m", 11),
            d("e", &emp),
        ];
        let n = vec![
            e(reg, "foo-bar", 10),
            d("foo", &new_s),
            d("s", &same),
            e(FileMode::ExecutableFile, "m", 11),
        ];
        let (old_r, new_r) = (GitTree::new(o), GitTree::new(n));
        let raws: Vec<_> = subs.iter().map(|t| t.to_payload()).collect();
        let (mut s1, mut s2) = (TreeDiffState::new(), TreeDiffState::new());
        let mut ol = |id: &Oid| subs.iter().find(|t| t.oid() == id).map(|t| (*t).clone());
        let mut rl = |id: &Oid| {
            subs.iter()
                .position(|t| t.oid() == id)
                .map(|i| raws[i].as_slice())
        };
        TreeDiff::try_compare_canonical_trees(Some(&old_r), Some(&new_r), &mut ol, &mut s1)
            .expect("o");
        let (op, np) = (old_r.to_payload(), new_r.to_payload());
        let (ot, nt) = (
            Some((old_r.oid(), GitTreeRef::from_bytes(&op))),
            Some((new_r.oid(), GitTreeRef::from_bytes(&np))),
        );
        TreeDiff::try_compare_canonical_tree_refs(ot, nt, &mut rl, &mut s2).expect("ref");
        assert_eq!((&s1.changes, s2.changes.len()), (&s2.changes, 3));
        assert_eq!(
            (s2.changes[1].path.as_str(), s2.changes[1].kind),
            ("foo/l", ChangeKind::Added)
        );
    }
}
