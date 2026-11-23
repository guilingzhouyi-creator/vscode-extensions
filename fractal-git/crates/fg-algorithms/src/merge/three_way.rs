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

use fg_core::models::{FileMode, Oid};
use fg_object::{GitTree, GitTreeEntry};
use std::collections::BTreeMap;

/// Maximum directory nesting depth allowed during recursive canonical three-way tree merge.
pub const MAX_TREE_DEPTH: usize = 128;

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
    /// Operates directly on sorted GitTree slices with a 3-way zipper.
    /// - Fast-paths: skips identical subtrees in O(1) time without tree expansion.
    /// - Zero BTreeMap allocation: merges into a pre-allocated Vec<GitTreeEntry>.
    /// - Recursively descends into modified subdirectories, or records conflicts if mode differs.
    pub fn merge_canonical_trees<F>(
        base: Option<&GitTree>,
        ours: Option<&GitTree>,
        theirs: Option<&GitTree>,
        lookup_tree: &mut F,
    ) -> CanonicalMergeResult
    where
        F: FnMut(&Oid) -> Option<GitTree>,
    {
        let base_oid = base.map(|tree| *tree.oid()).unwrap_or(Oid::ZERO);
        let ours_oid = ours.map(|tree| *tree.oid()).unwrap_or(Oid::ZERO);
        let theirs_oid = theirs.map(|tree| *tree.oid()).unwrap_or(Oid::ZERO);

        // O(1) Fast-Path evaluation
        if let Some(fast_path) = Self::evaluate_tree_fast_paths(&base_oid, &ours_oid, &theirs_oid) {
            match fast_path {
                FastPathMerge::BothUnchanged | FastPathMerge::TakeOurs => {
                    return match ours {
                        Some(tree) => CanonicalMergeResult::Clean(tree.clone()),
                        None => CanonicalMergeResult::Clean(GitTree::new(Vec::new())),
                    };
                }
                FastPathMerge::TakeTheirs => {
                    return CanonicalMergeResult::FastForward(theirs_oid);
                }
            }
        }

        let mut merged_entries = Vec::new();
        let mut conflicts = Vec::new();
        let mut base_ancestors = Vec::with_capacity(16);
        let mut ours_ancestors = Vec::with_capacity(16);
        let mut theirs_ancestors = Vec::with_capacity(16);
        if let Some(tree) = base {
            base_ancestors.push(*tree.oid());
        }
        if let Some(tree) = ours {
            ours_ancestors.push(*tree.oid());
        }
        if let Some(tree) = theirs {
            theirs_ancestors.push(*tree.oid());
        }
        let mut context = CanonicalMergeContext {
            lookup_tree,
            out_conflicts: &mut conflicts,
            path_stack: String::with_capacity(256),
            base_ancestors,
            ours_ancestors,
            theirs_ancestors,
        };

        context.merge_canonical_recursive(0, base, ours, theirs, &mut merged_entries);

        if conflicts.is_empty() {
            CanonicalMergeResult::Clean(GitTree::new(merged_entries))
        } else {
            let partial = if merged_entries.is_empty() {
                None
            } else {
                Some(GitTree::new(merged_entries))
            };
            CanonicalMergeResult::Conflicted {
                partial_tree: partial,
                conflicts,
            }
        }
    }
}

/// Presents tree entries ordered by raw `entry.name`, borrowing zero-copy when canonical order
/// already matches raw name order (all entries except dirs coexisting with `<dir><byte < '/'>`).
enum RawOrderedEntries<'e> {
    Slice(&'e [GitTreeEntry]),
    Sorted(Vec<&'e GitTreeEntry>),
}

impl<'e> RawOrderedEntries<'e> {
    fn from_canonical(entries: &'e [GitTreeEntry]) -> Self {
        if entries.windows(2).all(|pair| pair[0].name <= pair[1].name) {
            Self::Slice(entries)
        } else {
            let mut sorted: Vec<&'e GitTreeEntry> = entries.iter().collect();
            sorted.sort_by(|left, right| left.name.cmp(&right.name));
            Self::Sorted(sorted)
        }
    }

    #[inline]
    fn get(&self, index: usize) -> Option<&'e GitTreeEntry> {
        match self {
            Self::Slice(entries) => entries.get(index),
            Self::Sorted(entries) => entries.get(index).copied(),
        }
    }
}

/// Helper context holding state for hierarchical canonical merge traversal.
struct CanonicalMergeContext<'a, F> {
    lookup_tree: &'a mut F,
    out_conflicts: &'a mut Vec<CanonicalConflictEntry>,
    path_stack: String,
    base_ancestors: Vec<Oid>,
    ours_ancestors: Vec<Oid>,
    theirs_ancestors: Vec<Oid>,
}

impl<'a, F> CanonicalMergeContext<'a, F>
where
    F: FnMut(&Oid) -> Option<GitTree>,
{
    fn merge_canonical_recursive(
        &mut self,
        depth: usize,
        base: Option<&GitTree>,
        ours: Option<&GitTree>,
        theirs: Option<&GitTree>,
        out_entries: &mut Vec<GitTreeEntry>,
    ) {
        const EMPTY_ENTRIES: &[GitTreeEntry] = &[];
        let base_entries = RawOrderedEntries::from_canonical(
            base.map(|tree| tree.entries()).unwrap_or(EMPTY_ENTRIES),
        );
        let ours_entries = RawOrderedEntries::from_canonical(
            ours.map(|tree| tree.entries()).unwrap_or(EMPTY_ENTRIES),
        );
        let theirs_entries = RawOrderedEntries::from_canonical(
            theirs.map(|tree| tree.entries()).unwrap_or(EMPTY_ENTRIES),
        );

        let mut base_index = 0;
        let mut ours_index = 0;
        let mut theirs_index = 0;

        while let Some(min_name) = Self::next_min_name(
            &base_entries,
            base_index,
            &ours_entries,
            ours_index,
            &theirs_entries,
            theirs_index,
        ) {
            let base_entry = Self::advance_matching_entry(&base_entries, &mut base_index, min_name);
            let ours_entry = Self::advance_matching_entry(&ours_entries, &mut ours_index, min_name);
            let theirs_entry =
                Self::advance_matching_entry(&theirs_entries, &mut theirs_index, min_name);

            self.resolve_three_way_entry(
                depth,
                min_name,
                base_entry,
                ours_entry,
                theirs_entry,
                out_entries,
            );
        }

        out_entries.sort_by(GitTreeEntry::cmp_canonical);
    }

    fn next_min_name<'e>(
        base_entries: &RawOrderedEntries<'e>,
        base_index: usize,
        ours_entries: &RawOrderedEntries<'e>,
        ours_index: usize,
        theirs_entries: &RawOrderedEntries<'e>,
        theirs_index: usize,
    ) -> Option<&'e str> {
        [
            base_entries.get(base_index),
            ours_entries.get(ours_index),
            theirs_entries.get(theirs_index),
        ]
        .into_iter()
        .flatten()
        .map(|entry| entry.name.as_str())
        .min()
    }

    #[inline]
    fn advance_matching_entry<'e>(
        entries: &RawOrderedEntries<'e>,
        index: &mut usize,
        target_name: &str,
    ) -> Option<&'e GitTreeEntry> {
        let entry = entries.get(*index)?;
        if entry.name == target_name {
            *index += 1;
            Some(entry)
        } else {
            None
        }
    }

    fn resolve_three_way_entry(
        &mut self,
        depth: usize,
        min_name: &str,
        base_entry: Option<&GitTreeEntry>,
        ours_entry: Option<&GitTreeEntry>,
        theirs_entry: Option<&GitTreeEntry>,
        out_entries: &mut Vec<GitTreeEntry>,
    ) {
        // Fast path 1: identical modifications on both sides
        if let (Some(ours_item), Some(theirs_item)) = (ours_entry, theirs_entry) {
            if ours_item.oid == theirs_item.oid && ours_item.mode == theirs_item.mode {
                out_entries.push(ours_item.clone());
                return;
            }
        }

        // Fast path 2: ours matches base => accept theirs (modification or deletion)
        if Self::entries_match(ours_entry, base_entry) {
            if let Some(theirs_item) = theirs_entry {
                out_entries.push(theirs_item.clone());
            }
            return;
        }

        // Fast path 3: theirs matches base => accept ours (modification or deletion)
        if Self::entries_match(theirs_entry, base_entry) {
            if let Some(ours_item) = ours_entry {
                out_entries.push(ours_item.clone());
            }
            return;
        }

        // Fast path 4: both sides are directories => recursively merge subdirectory
        if let (Some(ours_item), Some(theirs_item)) = (ours_entry, theirs_entry) {
            if ours_item.mode == FileMode::Directory && theirs_item.mode == FileMode::Directory {
                self.merge_subdirectory_entry(
                    depth,
                    min_name,
                    base_entry,
                    ours_item,
                    theirs_item,
                    out_entries,
                );
                return;
            }
        }

        // Divergent modifications => conflict
        self.record_conflict(min_name, base_entry, ours_entry, theirs_entry);
    }

    fn record_conflict(
        &mut self,
        min_name: &str,
        base_entry: Option<&GitTreeEntry>,
        ours_entry: Option<&GitTreeEntry>,
        theirs_entry: Option<&GitTreeEntry>,
    ) {
        let conflict_path = if self.path_stack.is_empty() {
            min_name.to_string()
        } else {
            format!("{}/{}", self.path_stack, min_name)
        };
        self.out_conflicts.push(CanonicalConflictEntry {
            path: conflict_path,
            mode_base: base_entry.map(|entry| entry.mode),
            oid_base: base_entry.map(|entry| entry.oid),
            mode_ours: ours_entry.map(|entry| entry.mode),
            oid_ours: ours_entry.map(|entry| entry.oid),
            mode_theirs: theirs_entry.map(|entry| entry.mode),
            oid_theirs: theirs_entry.map(|entry| entry.oid),
        });
    }

    fn merge_subdirectory_entry(
        &mut self,
        depth: usize,
        name: &str,
        base_entry: Option<&GitTreeEntry>,
        ours_entry: &GitTreeEntry,
        theirs_entry: &GitTreeEntry,
        out_entries: &mut Vec<GitTreeEntry>,
    ) {
        let next_depth = depth + 1;
        let has_cycle = base_entry.is_some_and(|entry| self.base_ancestors.contains(&entry.oid))
            || self.ours_ancestors.contains(&ours_entry.oid)
            || self.theirs_ancestors.contains(&theirs_entry.oid);
        if next_depth >= MAX_TREE_DEPTH || has_cycle {
            self.record_conflict(name, base_entry, Some(ours_entry), Some(theirs_entry));
            return;
        }

        let prev_len = self.path_stack.len();
        if !self.path_stack.is_empty() {
            self.path_stack.push('/');
        }
        self.path_stack.push_str(name);
        let sub_base = base_entry.and_then(|base_elem| (self.lookup_tree)(&base_elem.oid));
        let sub_ours = (self.lookup_tree)(&ours_entry.oid);
        let sub_theirs = (self.lookup_tree)(&theirs_entry.oid);

        let pushed_base = base_entry.map(|entry| self.base_ancestors.push(entry.oid));
        self.ours_ancestors.push(ours_entry.oid);
        self.theirs_ancestors.push(theirs_entry.oid);

        let initial_cap = sub_ours
            .as_ref()
            .map_or(0, |tree| tree.entries().len())
            .max(sub_theirs.as_ref().map_or(0, |tree| tree.entries().len()));
        let mut sub_entries = Vec::with_capacity(initial_cap);
        self.merge_canonical_recursive(
            next_depth,
            sub_base.as_ref(),
            sub_ours.as_ref(),
            sub_theirs.as_ref(),
            &mut sub_entries,
        );

        self.theirs_ancestors.pop();
        self.ours_ancestors.pop();
        if pushed_base.is_some() {
            self.base_ancestors.pop();
        }
        self.path_stack.truncate(prev_len);

        if sub_entries.is_empty() {
            return;
        }

        let merged_sub_tree = GitTree::new(sub_entries);
        out_entries.push(GitTreeEntry::new(
            FileMode::Directory,
            name,
            *merged_sub_tree.oid(),
        ));
    }

    #[inline]
    fn entries_match(
        left_entry: Option<&GitTreeEntry>,
        right_entry: Option<&GitTreeEntry>,
    ) -> bool {
        match (left_entry, right_entry) {
            (None, None) => true,
            (Some(left), Some(right)) => left.oid == right.oid && left.mode == right.mode,
            _ => false,
        }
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
}
