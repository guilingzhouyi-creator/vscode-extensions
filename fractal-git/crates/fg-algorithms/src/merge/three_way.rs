//! Module: fg-algorithms — Three-Way Merge Engine
//! File Path: crates/fg-algorithms/src/merge/three_way.rs
//! Architecture Role: Pure algorithmic three-way tree merge operator (Base, Ours, Theirs)
//!   with fast-forward detection, clean 3-way reconciliation, hierarchical
//!   subtree short-circuiting, and conflicting path isolation.
//! Dependencies & Triggers: Consumed by PreReceiveGuard, ConflictGuard, and Taxis engine
//!   merge commands.
//! Responsibilities: Evaluates 3-way differences and short-circuits unchanged subtrees
//!   in O(1) time.
//! Exit Semantics & Design Rationale:
//!   - evaluate_tree_fast_paths allows skipping massive unchanged directory trees in O(1)
//!     time without recursive descent.
//!   - Deterministic ConflictEntry reporting prevents silent data loss during divergent
//!     parallel edits.
//!
//! Domain Governance Rules: FGT-ALG-001 (three-way merge engine), FGT-COR-001, FGT-PRF-001.

use fg_core::error::FractalResult;
use fg_core::models::{compute_object_oid, FileMode, ObjectKind, Oid};
use fg_object::{GitTree, GitTreeEntry, GitTreeEntryRef, GitTreeIter, GitTreeRef};
use std::collections::BTreeMap;

#[path = "three_way_canonical.rs"]
mod canonical;
use canonical::CanonicalCtx;

/// Maximum directory nesting depth allowed during recursive canonical three-way tree merge.
pub use fg_core::constants::runtime::MAX_TREE_DEPTH;

/// Fast-path resolution for canonical tree OIDs during three-way merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastPathMerge {
    /// Both branches are identical to base; no modifications.
    BothUnchanged,
    /// Unchanged in ours, modified or added in theirs; take theirs directly.
    TakeTheirs,
    /// Unchanged in theirs, modified or added in ours, or identical in both; take ours directly.
    TakeOurs,
}

/// A conflicting entry identified during three-way merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictEntry {
    pub path: String,
    pub base_oid: Option<Oid>,
    pub ours_oid: Option<Oid>,
    pub theirs_oid: Option<Oid>,
}

/// Result of a three-way tree merge evaluation on flat string maps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreeWayMergeResult {
    /// Fast-forward merge: target tree can be directly pointed to source tree.
    FastForward,
    /// Clean merge: all changes reconciled without any conflicts.
    Clean { merged_tree: BTreeMap<String, Oid> },
    /// Conflicted merge: some paths merged cleanly, but conflicts require resolution.
    Conflicted {
        merged_tree: BTreeMap<String, Oid>,
        conflicts: Vec<ConflictEntry>,
    },
}

/// A conflicting entry identified during canonical hierarchical three-way tree merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalConflictEntry {
    pub path: String,
    pub mode_base: Option<FileMode>,
    pub oid_base: Option<Oid>,
    pub mode_ours: Option<FileMode>,
    pub oid_ours: Option<Oid>,
    pub mode_theirs: Option<FileMode>,
    pub oid_theirs: Option<Oid>,
}

/// Result of a canonical 3-way tree merge operation on hierarchical GitTree structures (merge-ort).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalMergeResult {
    /// Fast-forward merge: target tree can be pointed directly to the returned Oid.
    FastForward(Oid),
    /// Clean merge: a new GitTree was synthesized without any conflicts.
    Clean(GitTree),
    /// Conflicted merge: reconciled partial tree with conflicting path entries.
    Conflicted {
        partial_tree: Option<GitTree>,
        conflicts: Vec<CanonicalConflictEntry>,
    },
}

/// Result of a zero-copy canonical 3-way tree merge over borrowed [`GitTreeRef`] slices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BorrowedMergeResult {
    /// Fast-forward merge: target tree can point directly to the returned Oid.
    FastForward(Oid),
    /// Clean merge: root tree OID produced without owned `GitTree` allocations.
    Clean(Oid),
    /// Conflicted merge: optional partial root tree OID and conflict entries.
    Conflicted {
        partial_tree_oid: Option<Oid>,
        conflicts: Vec<CanonicalConflictEntry>,
    },
}

/// Three-way merge algorithm operator.
pub struct ThreeWayMerge;

impl ThreeWayMerge {
    /// Evaluates O(1) subtree fast-paths across Base, Ours, and Theirs OIDs.
    /// If a fast path applies, callers can skip recursively inspecting any
    /// child entries in the subtree.
    pub fn evaluate_tree_fast_paths(
        base_oid: &Oid,
        ours_oid: &Oid,
        theirs_oid: &Oid,
    ) -> Option<FastPathMerge> {
        if ours_oid == base_oid && theirs_oid == base_oid {
            return Some(FastPathMerge::BothUnchanged);
        }
        if ours_oid == base_oid {
            return Some(FastPathMerge::TakeTheirs);
        }
        if theirs_oid == base_oid || ours_oid == theirs_oid {
            return Some(FastPathMerge::TakeOurs);
        }
        None
    }

    /// Evaluates a 3-way tree merge between Base, Ours, and Theirs maps.
    pub fn merge(
        base: &BTreeMap<String, Oid>,
        ours: &BTreeMap<String, Oid>,
        theirs: &BTreeMap<String, Oid>,
    ) -> ThreeWayMergeResult {
        // Fast-forward check: if ours is identical to base, fast-forward to theirs
        if ours == base {
            return ThreeWayMergeResult::FastForward;
        }
        if theirs == base || ours == theirs {
            return ThreeWayMergeResult::Clean {
                merged_tree: ours.clone(),
            };
        }

        let mut merged = BTreeMap::new();
        let mut conflicts = Vec::new();

        // High-performance 3-way zipper: zero BTreeSet intermediate allocation, O(N) single pass
        let mut base_iter = base.iter().peekable();
        let mut ours_iter = ours.iter().peekable();
        let mut theirs_iter = theirs.iter().peekable();

        while base_iter.peek().is_some()
            || ours_iter.peek().is_some()
            || theirs_iter.peek().is_some()
        {
            let next_path: &String = match [
                base_iter.peek().map(|(path_key, _)| *path_key),
                ours_iter.peek().map(|(path_key, _)| *path_key),
                theirs_iter.peek().map(|(path_key, _)| *path_key),
            ]
            .into_iter()
            .flatten()
            .min()
            {
                Some(active_path) => active_path,
                None => break,
            };

            let base_oid = if base_iter.peek().map(|(path_key, _)| *path_key) == Some(next_path) {
                base_iter.next().map(|(_, entry_oid)| entry_oid)
            } else {
                None
            };

            let ours_oid = if ours_iter.peek().map(|(path_key, _)| *path_key) == Some(next_path) {
                ours_iter.next().map(|(_, entry_oid)| entry_oid)
            } else {
                None
            };

            let theirs_oid = if theirs_iter.peek().map(|(path_key, _)| *path_key) == Some(next_path)
            {
                theirs_iter.next().map(|(_, entry_oid)| entry_oid)
            } else {
                None
            };

            match (base_oid, ours_oid, theirs_oid) {
                // Case 1: Identical in both branches
                (_, Some(&o_oid), Some(&t_oid)) if o_oid == t_oid => {
                    merged.insert(next_path.clone(), o_oid);
                }
                // Case 2: Unchanged in ours, changed or added in theirs
                (base_val, ours_val, Some(&t_oid)) if ours_val == base_val => {
                    merged.insert(next_path.clone(), t_oid);
                }
                // Case 3: Unchanged in theirs, changed or added in ours
                (base_val, Some(&o_oid), theirs_val) if theirs_val == base_val => {
                    merged.insert(next_path.clone(), o_oid);
                }
                // Case 4: Deleted in theirs, unchanged in ours
                (Some(_), Some(_), None) if ours_oid == base_oid => {
                    // Cleanly deleted
                }
                // Case 5: Deleted in ours, unchanged in theirs
                (Some(_), None, Some(_)) if theirs_oid == base_oid => {
                    // Cleanly deleted
                }
                // Case 6: Concurrent conflicting change or delete-modify conflict
                _ => {
                    conflicts.push(ConflictEntry {
                        path: next_path.clone(),
                        base_oid: base_oid.copied(),
                        ours_oid: ours_oid.copied(),
                        theirs_oid: theirs_oid.copied(),
                    });
                }
            }
        }

        if conflicts.is_empty() {
            ThreeWayMergeResult::Clean {
                merged_tree: merged,
            }
        } else {
            ThreeWayMergeResult::Conflicted {
                merged_tree: merged,
                conflicts,
            }
        }
    }

    /// Evaluates a 3-way tree merge incorporating similarity-based rename detection.
    ///
    /// Detects file renames between `base` and `ours`, as well as between `base` and `theirs`.
    /// When a file is renamed on one branch and edited on the other, the modifications are
    /// reconciled onto the renamed target path, avoiding false delete-modify conflicts.
    pub fn merge_with_renames<F>(
        base: &BTreeMap<String, Oid>,
        ours: &BTreeMap<String, Oid>,
        theirs: &BTreeMap<String, Oid>,
        get_payload: F,
    ) -> ThreeWayMergeResult
    where
        F: FnMut(&Oid) -> Option<Vec<u8>>,
    {
        super::rename_merge::RenameMergeEngine::merge_with_renames(base, ours, theirs, get_payload)
    }

    /// Synthesizes an in-memory virtual merge base tree from multiple common ancestors.
    /// In criss-cross branch histories where two branches diverge from multiple common ancestors,
    /// this merges ancestor trees in memory (following Git's merge-ort virtual base strategy).
    /// If an optional root base (`ancestor_base`) is provided, clean 3-way reconciliation occurs;
    /// otherwise, disjoint and non-conflicting entries are consolidated.
    pub fn synthesize_virtual_base(
        ancestor_base: Option<&BTreeMap<String, Oid>>,
        bases: &[&BTreeMap<String, Oid>],
    ) -> BTreeMap<String, Oid> {
        super::virtual_base::VirtualMergeBaseSynthesizer::synthesize_virtual_base(
            ancestor_base,
            bases,
        )
    }

    /// Evaluates a 3-way tree merge with multiple common ancestors, synthesizing
    /// an in-memory virtual base tree.
    pub fn merge_with_virtual_bases(
        ancestor_base: Option<&BTreeMap<String, Oid>>,
        bases: &[&BTreeMap<String, Oid>],
        ours: &BTreeMap<String, Oid>,
        theirs: &BTreeMap<String, Oid>,
    ) -> ThreeWayMergeResult {
        super::virtual_base::VirtualMergeBaseSynthesizer::merge_with_virtual_bases(
            ancestor_base,
            bases,
            ours,
            theirs,
        )
    }

    /// Canonical 3-way hierarchical tree merge conforming to Git's merge-ort architecture.
    ///
    /// Walks pre-sorted entries with zero-copy cursors and a reusable scratch arena,
    /// short-circuiting identical subtrees in O(1) time.
    pub fn merge_canonical_trees<F>(
        base: Option<&GitTree>,
        ours: Option<&GitTree>,
        theirs: Option<&GitTree>,
        lookup_tree: &mut F,
    ) -> CanonicalMergeResult
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        let (bo, oo, to) = (
            base.map_or(Oid::ZERO, |t| *t.oid()),
            ours.map_or(Oid::ZERO, |t| *t.oid()),
            theirs.map_or(Oid::ZERO, |t| *t.oid()),
        );
        if let Some(fast) = Self::evaluate_tree_fast_paths(&bo, &oo, &to) {
            return match fast {
                FastPathMerge::TakeTheirs => CanonicalMergeResult::FastForward(to),
                _ => CanonicalMergeResult::Clean(
                    ours.cloned().unwrap_or_else(|| GitTree::new(Vec::new())),
                ),
            };
        }
        let mut conflicts = Vec::new();
        let mut read = |id: &Oid| lookup_tree(id).map(MergeSrc::Owned::<&[u8]>);
        let mut write_oid = |p: &[u8]| Ok(compute_object_oid(ObjectKind::Tree, p));
        let mut ctx = CanonicalCtx::with_roots(
            &mut read,
            &mut write_oid,
            &mut conflicts,
            [
                base.map(GitTree::oid),
                ours.map(GitTree::oid),
                theirs.map(GitTree::oid),
            ],
        );
        let c = [base, ours, theirs]
            .map(|t| t.map_or_else(RawCursor::empty, |g| RawCursor::from_slice(g.entries())));
        let _ = ctx.merge_cursors(0, c);
        ctx.sort_slice(0);
        let root: Vec<_> = ctx
            .s
            .slots
            .iter()
            .map(|s| GitTreeEntry::new(s.0, &ctx.s.arena[s.1..s.1 + s.2], s.3))
            .collect();
        drop(ctx);
        if conflicts.is_empty() {
            CanonicalMergeResult::Clean(GitTree::new(root))
        } else {
            CanonicalMergeResult::Conflicted {
                partial_tree: (!root.is_empty()).then(|| GitTree::new(root)),
                conflicts,
            }
        }
    }

    /// Zero-copy canonical 3-way hierarchical tree merge over borrowed [`GitTreeRef`] slices.
    ///
    /// # Errors
    ///
    /// Propagates tree entry parse errors or `write_tree` persistence failures.
    pub fn merge_canonical_tree_refs<F, P, W>(
        base: Option<(&Oid, GitTreeRef<'_>)>,
        ours: Option<(&Oid, GitTreeRef<'_>)>,
        theirs: Option<(&Oid, GitTreeRef<'_>)>,
        lookup_tree_bytes: &mut F,
        write_tree: &mut W,
    ) -> FractalResult<BorrowedMergeResult>
    where
        F: FnMut(&Oid) -> Option<P>,
        P: AsRef<[u8]>,
        W: FnMut(&[u8]) -> FractalResult<Oid>,
    {
        let (bo, oo, to) = (
            base.map_or(Oid::ZERO, |(o, _)| *o),
            ours.map_or(Oid::ZERO, |(o, _)| *o),
            theirs.map_or(Oid::ZERO, |(o, _)| *o),
        );
        if let Some(fast) = Self::evaluate_tree_fast_paths(&bo, &oo, &to) {
            return Ok(match fast {
                FastPathMerge::TakeTheirs => BorrowedMergeResult::FastForward(to),
                _ => BorrowedMergeResult::Clean(if ours.is_some() { oo } else { write_tree(&[])? }),
            });
        }
        let mut conflicts = Vec::new();
        let mut read = |id: &Oid| lookup_tree_bytes(id).map(MergeSrc::Raw);
        let mut ctx = CanonicalCtx::with_roots(
            &mut read,
            write_tree,
            &mut conflicts,
            [base.map(|x| x.0), ours.map(|x| x.0), theirs.map(|x| x.0)],
        );
        ctx.merge_cursors(
            0,
            [
                base.map(|(_, t)| RawCursor::from_ref(t))
                    .transpose()?
                    .unwrap_or_else(RawCursor::empty),
                ours.map(|(_, t)| RawCursor::from_ref(t))
                    .transpose()?
                    .unwrap_or_else(RawCursor::empty),
                theirs
                    .map(|(_, t)| RawCursor::from_ref(t))
                    .transpose()?
                    .unwrap_or_else(RawCursor::empty),
            ],
        )?;
        let clean = ctx.conflicts.is_empty();
        let root_oid = if ctx.s.slots.is_empty() && !clean {
            None
        } else {
            ctx.serialize_slice(0);
            Some((ctx.write)(&ctx.s.buf)?)
        };
        drop(ctx);
        Ok(if clean {
            BorrowedMergeResult::Clean(root_oid.unwrap_or(Oid::ZERO))
        } else {
            BorrowedMergeResult::Conflicted {
                partial_tree_oid: root_oid,
                conflicts,
            }
        })
    }
}

enum MergeSrc<P> {
    Owned(GitTree),
    Raw(P),
}

fn src_cur<P: AsRef<[u8]>>(s: &Option<MergeSrc<P>>) -> FractalResult<RawCursor<'_>> {
    match s {
        Some(MergeSrc::Owned(t)) => Ok(RawCursor::from_slice(t.entries())),
        Some(MergeSrc::Raw(p)) => RawCursor::from_ref(GitTreeRef::from_bytes(p.as_ref())),
        None => Ok(RawCursor::empty()),
    }
}

enum RawCursor<'e> {
    Slice(&'e [GitTreeEntry], usize),
    Stream(GitTreeIter<'e>, Option<GitTreeEntryRef<'e>>),
    Sorted(Vec<GitTreeEntryRef<'e>>, usize),
}

impl<'e> RawCursor<'e> {
    const fn empty() -> Self {
        Self::Slice(&[], 0)
    }
    fn from_slice(entries: &'e [GitTreeEntry]) -> Self {
        if entries.windows(2).all(|p| p[0].name <= p[1].name) {
            return Self::Slice(entries, 0);
        }
        let mut sorted: Vec<_> = entries
            .iter()
            .map(|e| GitTreeEntryRef {
                mode: e.mode,
                name: &e.name,
                oid: e.oid,
            })
            .collect();
        sorted.sort_by(|a, b| a.name.cmp(b.name));
        Self::Sorted(sorted, 0)
    }
    fn from_ref(tree: GitTreeRef<'e>) -> FractalResult<Self> {
        let mut iter = tree.iter();
        let Some(first) = iter.next().transpose()? else {
            return Ok(Self::empty());
        };
        let (mut prev, mut unordered) = (first.name, false);
        for next_entry in iter {
            let next = next_entry?;
            if prev > next.name {
                unordered = true;
                break;
            }
            prev = next.name;
        }
        if unordered {
            let mut entries: Vec<_> = tree.iter().collect::<FractalResult<_>>()?;
            entries.sort_by(|a, b| a.name.cmp(b.name));
            return Ok(Self::Sorted(entries, 0));
        }
        let mut stream = tree.iter();
        let cur = stream.next().transpose()?;
        Ok(Self::Stream(stream, cur))
    }
    fn peek(&self) -> Option<GitTreeEntryRef<'e>> {
        match self {
            Self::Slice(e, i) => e.get(*i).map(|x| GitTreeEntryRef {
                mode: x.mode,
                name: &x.name,
                oid: x.oid,
            }),
            Self::Stream(_, cur) => *cur,
            Self::Sorted(e, i) => e.get(*i).copied(),
        }
    }
    fn advance(&mut self, name: &str) -> FractalResult<Option<GitTreeEntryRef<'e>>> {
        let Some(entry) = self.peek().filter(|e| e.name == name) else {
            return Ok(None);
        };
        match self {
            Self::Slice(_, i) | Self::Sorted(_, i) => *i += 1,
            Self::Stream(it, cur) => *cur = it.next().transpose()?,
        }
        Ok(Some(entry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_tree_merge_clean_disjoint() {
        let base_entries = vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "common.rs",
            Oid::from_bytes([1u8; 20]),
        )];
        let ours_entries = vec![
            GitTreeEntry::new(
                FileMode::RegularFile,
                "common.rs",
                Oid::from_bytes([1u8; 20]),
            ),
            GitTreeEntry::new(FileMode::RegularFile, "ours.rs", Oid::from_bytes([2u8; 20])),
        ];
        let theirs_entries = vec![
            GitTreeEntry::new(
                FileMode::RegularFile,
                "common.rs",
                Oid::from_bytes([1u8; 20]),
            ),
            GitTreeEntry::new(
                FileMode::RegularFile,
                "theirs.rs",
                Oid::from_bytes([3u8; 20]),
            ),
        ];

        let base_tree = GitTree::new(base_entries);
        let ours_tree = GitTree::new(ours_entries);
        let theirs_tree = GitTree::new(theirs_entries);

        let mut lookup = |_oid: &Oid| -> Option<GitTree> { None };

        let result = ThreeWayMerge::merge_canonical_trees(
            Some(&base_tree),
            Some(&ours_tree),
            Some(&theirs_tree),
            &mut lookup,
        );

        if let CanonicalMergeResult::Clean(merged) = result {
            assert_eq!(merged.entries().len(), 3);
            assert_eq!(merged.entries()[0].name, "common.rs");
            assert_eq!(merged.entries()[1].name, "ours.rs");
            assert_eq!(merged.entries()[2].name, "theirs.rs");
        } else {
            panic!("Expected clean canonical merge");
        }
    }

    #[test]
    fn test_canonical_tree_merge_conflict() {
        let base_entries = vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "target.rs",
            Oid::from_bytes([1u8; 20]),
        )];
        let ours_entries = vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "target.rs",
            Oid::from_bytes([2u8; 20]),
        )];
        let theirs_entries = vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "target.rs",
            Oid::from_bytes([3u8; 20]),
        )];

        let base_tree = GitTree::new(base_entries);
        let ours_tree = GitTree::new(ours_entries);
        let theirs_tree = GitTree::new(theirs_entries);

        let mut lookup = |_oid: &Oid| -> Option<GitTree> { None };

        let result = ThreeWayMerge::merge_canonical_trees(
            Some(&base_tree),
            Some(&ours_tree),
            Some(&theirs_tree),
            &mut lookup,
        );

        if let CanonicalMergeResult::Conflicted { conflicts, .. } = result {
            assert_eq!(conflicts.len(), 1);
            assert_eq!(conflicts[0].path, "target.rs");
            assert_eq!(conflicts[0].oid_ours, Some(Oid::from_bytes([2u8; 20])));
            assert_eq!(conflicts[0].oid_theirs, Some(Oid::from_bytes([3u8; 20])));
        } else {
            panic!("Expected conflicted canonical merge");
        }
    }

    #[test]
    fn test_canonical_tree_merge_dir_vs_blob_sort_and_empty_name() {
        let file_oid = Oid::from_bytes([0x20; 20]);
        let empty_name_oid = Oid::from_bytes([0x30; 20]);

        let sub_a = GitTree::new(vec![GitTreeEntry::new(
            FileMode::RegularFile,
            "a.txt",
            Oid::from_bytes([0x41; 20]),
        )]);
        let sub_b = GitTree::new(vec![
            GitTreeEntry::new(FileMode::RegularFile, "a.txt", Oid::from_bytes([0x41; 20])),
            GitTreeEntry::new(FileMode::RegularFile, "b.txt", Oid::from_bytes([0x42; 20])),
        ]);

        // In Git canonical sort: "" < "foo-bar" (blob, '-'=45) < "foo/" (dir, '/'=47).
        let base_tree = GitTree::new(vec![
            GitTreeEntry::new(FileMode::RegularFile, "", empty_name_oid),
            GitTreeEntry::new(FileMode::Directory, "foo", *sub_a.oid()),
        ]);
        let ours_tree = GitTree::new(vec![
            GitTreeEntry::new(FileMode::RegularFile, "", empty_name_oid),
            GitTreeEntry::new(FileMode::Directory, "foo", *sub_a.oid()),
            GitTreeEntry::new(FileMode::RegularFile, "foo-bar", file_oid),
        ]);
        let theirs_tree = GitTree::new(vec![
            GitTreeEntry::new(FileMode::RegularFile, "", empty_name_oid),
            GitTreeEntry::new(FileMode::Directory, "foo", *sub_b.oid()),
        ]);

        let mut lookup = |oid: &Oid| -> Option<GitTree> {
            if *oid == *sub_a.oid() {
                Some(sub_a.clone())
            } else if *oid == *sub_b.oid() {
                Some(sub_b.clone())
            } else {
                None
            }
        };

        let result = ThreeWayMerge::merge_canonical_trees(
            Some(&base_tree),
            Some(&ours_tree),
            Some(&theirs_tree),
            &mut lookup,
        );
        match result {
            CanonicalMergeResult::Clean(merged) => {
                let names: Vec<&str> = merged.entries().iter().map(|e| e.name.as_str()).collect();
                assert_eq!(names, vec!["", "foo-bar", "foo"]);
            }
            other => panic!("Expected clean merge preserving canonical order, got {other:?}"),
        }
    }

    #[test]
    fn test_canonical_tree_merge_rejects_cyclic_subtrees() {
        let ours_target = Oid::from_bytes([0xaa; 20]);
        let theirs_target = Oid::from_bytes([0xbb; 20]);
        let ours_self = GitTree::new(vec![GitTreeEntry::new(
            FileMode::Directory,
            "loop",
            ours_target,
        )]);
        let theirs_self = GitTree::new(vec![GitTreeEntry::new(
            FileMode::Directory,
            "loop",
            theirs_target,
        )]);

        let mut lookup = |oid: &Oid| -> Option<GitTree> {
            if *oid == ours_target {
                Some(ours_self.clone())
            } else if *oid == theirs_target {
                Some(theirs_self.clone())
            } else {
                None
            }
        };

        let result = ThreeWayMerge::merge_canonical_trees(
            None,
            Some(&ours_self),
            Some(&theirs_self),
            &mut lookup,
        );
        assert!(matches!(result, CanonicalMergeResult::Conflicted { .. }));
    }

    #[test]
    fn test_canonical_tree_merge_file_vs_dir_across_hyphen_entry_conflicts() {
        let oid = |b| Oid::from_bytes([b; 20]);
        let f = |n, b| GitTreeEntry::new(FileMode::RegularFile, n, oid(b));
        let sub = GitTree::new(vec![f("inner.txt", 0x33)]);
        let d = |n, t: &GitTree| GitTreeEntry::new(FileMode::Directory, n, *t.oid());

        let base = GitTree::new(vec![f("foo-bar", 0x11)]);
        let ours = GitTree::new(vec![f("foo-bar", 0x11), d("foo", &sub)]);
        let theirs = GitTree::new(vec![f("foo", 0x22), f("foo-bar", 0x11)]);
        let mut lookup = |x: &Oid| (*x == *sub.oid()).then(|| sub.clone());

        match ThreeWayMerge::merge_canonical_trees(
            Some(&base),
            Some(&ours),
            Some(&theirs),
            &mut lookup,
        ) {
            CanonicalMergeResult::Conflicted {
                partial_tree,
                conflicts,
            } => {
                assert_eq!(conflicts.len(), 1);
                assert_eq!(conflicts[0].path, "foo");
                assert_eq!(conflicts[0].mode_base, None);
                assert_eq!(conflicts[0].mode_ours, Some(FileMode::Directory));
                assert_eq!(conflicts[0].mode_theirs, Some(FileMode::RegularFile));
                let partial = partial_tree.expect("foo-bar should survive in partial tree");
                let names: Vec<&str> = partial.entries().iter().map(|e| e.name.as_str()).collect();
                assert_eq!(names, vec!["foo-bar"]);
            }
            other => panic!("Expected file-vs-directory conflict on 'foo', got {other:?}"),
        }
    }

    #[test]
    fn test_canonical_tree_merge_omits_emptied_subdirectory() {
        let f = |n, b| GitTreeEntry::new(FileMode::RegularFile, n, Oid::from_bytes([b; 20]));
        let d = |n, t: &GitTree| GitTreeEntry::new(FileMode::Directory, n, *t.oid());
        let sub_base = GitTree::new(vec![f("a.txt", 0x0a), f("b.txt", 0x0b)]);
        let sub_ours = GitTree::new(vec![f("b.txt", 0x0b)]);
        let sub_theirs = GitTree::new(vec![f("a.txt", 0x0a)]);

        let base = GitTree::new(vec![f("keep.txt", 1), d("sub", &sub_base)]);
        let ours = GitTree::new(vec![f("keep.txt", 1), d("sub", &sub_ours)]);
        let theirs = GitTree::new(vec![f("keep.txt", 1), d("sub", &sub_theirs)]);
        let subs = [&sub_base, &sub_ours, &sub_theirs];
        let mut lookup = |x: &Oid| subs.iter().find(|t| *t.oid() == *x).map(|&t| t.clone());

        match ThreeWayMerge::merge_canonical_trees(
            Some(&base),
            Some(&ours),
            Some(&theirs),
            &mut lookup,
        ) {
            CanonicalMergeResult::Clean(merged) => {
                let names: Vec<&str> = merged.entries().iter().map(|e| e.name.as_str()).collect();
                assert_eq!(names, vec!["keep.txt"]);
            }
            other => panic!("Expected clean merge omitting empty subdir, got {other:?}"),
        }
    }

    #[test]
    fn test_zero_copy_tree_ref_merge_matches_owned_canonical_merge() {
        let f = |n, b| GitTreeEntry::new(FileMode::RegularFile, n, Oid::from_bytes([b; 20]));
        let d = |n, t: &GitTree| GitTreeEntry::new(FileMode::Directory, n, *t.oid());
        let subs = [
            GitTree::new(vec![f("a.txt", 1), f("k.txt", 2)]),
            GitTree::new(vec![f("a.txt", 3), f("k.txt", 2)]),
            GitTree::new(vec![f("a.txt", 1), f("k.txt", 2), f("x.txt", 4)]),
        ];
        let base = GitTree::new(vec![f("foo-bar", 9), d("foo", &subs[0])]);
        let ours = GitTree::new(vec![f("foo-bar", 9), d("foo", &subs[1])]);
        let theirs = GitTree::new(vec![f("foo-bar", 9), d("foo", &subs[2])]);
        let raws: Vec<_> = subs.iter().map(GitTree::to_payload).collect();
        let mut ol = |id: &Oid| subs.iter().find(|t| t.oid() == id).cloned();
        let owned = match ThreeWayMerge::merge_canonical_trees(
            Some(&base),
            Some(&ours),
            Some(&theirs),
            &mut ol,
        ) {
            CanonicalMergeResult::Clean(t) => t,
            other => panic!("owned {other:?}"),
        };
        let (bp, op, tp) = (base.to_payload(), ours.to_payload(), theirs.to_payload());
        let mut rl = |id: &Oid| {
            subs.iter()
                .position(|t| t.oid() == id)
                .map(|i| raws[i].as_slice())
        };
        let mut wt = |b: &[u8]| Ok(compute_object_oid(ObjectKind::Tree, b));
        let got = ThreeWayMerge::merge_canonical_tree_refs(
            Some((base.oid(), GitTreeRef::from_bytes(&bp))),
            Some((ours.oid(), GitTreeRef::from_bytes(&op))),
            Some((theirs.oid(), GitTreeRef::from_bytes(&tp))),
            &mut rl,
            &mut wt,
        )
        .expect("ref");
        assert_eq!(got, BorrowedMergeResult::Clean(*owned.oid()));
    }
}
