//! Unit tests for revset fileset predicate pushdown and single-pass parent discovery.

#[path = "revset_edge_tests.rs"]
mod edge_tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use fg_core::error::FractalResult;
use fg_core::models::Oid;

use super::super::fileset::FilesetExpr;
use super::{RevsetExpr, RevsetGraph};

/// Instrumented DAG fixture counting `parents()` and `commit_touches_fileset()` calls.
pub(super) struct FixtureDag {
    pub(super) parents: BTreeMap<Oid, Vec<Oid>>,
    pub(super) refs: BTreeMap<String, Oid>,
    pub(super) touched: BTreeMap<Oid, Vec<String>>,
    pub(super) heads: Vec<Oid>,
    parent_calls: AtomicUsize,
    fileset_calls: AtomicUsize,
}

impl FixtureDag {
    /// Builds a deterministic test commit OID filled with `byte`.
    pub(super) fn oid(byte: u8) -> Oid {
        Oid::from_bytes([byte; 20])
    }

    /// Creates a new instrumented DAG fixture with zeroed call counters.
    pub(super) fn new(
        parents: BTreeMap<Oid, Vec<Oid>>,
        refs: BTreeMap<String, Oid>,
        touched: BTreeMap<Oid, Vec<String>>,
        heads: Vec<Oid>,
    ) -> Self {
        Self {
            parents,
            refs,
            touched,
            heads,
            parent_calls: AtomicUsize::new(0),
            fileset_calls: AtomicUsize::new(0),
        }
    }

    /// Resets call counters before a fresh evaluation.
    pub(super) fn reset_counts(&self) {
        self.parent_calls.store(0, Ordering::SeqCst);
        self.fileset_calls.store(0, Ordering::SeqCst);
    }

    /// Returns total `parents()` invocations recorded since creation or reset.
    pub(super) fn parent_calls(&self) -> usize {
        self.parent_calls.load(Ordering::SeqCst)
    }

    /// Returns total `commit_touches_fileset()` invocations recorded since creation or reset.
    pub(super) fn fileset_calls(&self) -> usize {
        self.fileset_calls.load(Ordering::SeqCst)
    }
}

impl RevsetGraph for FixtureDag {
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
        Ok(self.refs.get(symbol).copied())
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parent_calls.fetch_add(1, Ordering::SeqCst);
        self.parents.get(commit).cloned().unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        self.heads.clone()
    }

    fn commit_touches_fileset(&self, commit: &Oid, fileset: &FilesetExpr) -> FractalResult<bool> {
        self.fileset_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .touched
            .get(commit)
            .is_some_and(|paths| paths.iter().any(|path| fileset.matches(path))))
    }
}

#[test]
fn revset_files_pushdown_only_probes_candidate_commits() {
    let c1 = FixtureDag::oid(1);
    let c2 = FixtureDag::oid(2);
    let b1 = FixtureDag::oid(11);
    let b2 = FixtureDag::oid(12);
    let b3 = FixtureDag::oid(13);
    let b4 = FixtureDag::oid(14);

    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    parents.insert(c2, vec![c1]);
    parents.insert(b1, vec![]);
    parents.insert(b2, vec![b1]);
    parents.insert(b3, vec![b2]);
    parents.insert(b4, vec![b3]);

    let mut refs = BTreeMap::new();
    refs.insert("tip".to_owned(), c2);
    refs.insert("other".to_owned(), b4);
    refs.insert("HEAD".to_owned(), b4);

    let mut touched = BTreeMap::new();
    touched.insert(c1, vec!["README.md".to_owned()]);
    touched.insert(c2, vec!["crates/fg-core/src/lib.rs".to_owned()]);
    touched.insert(b1, vec!["crates/fg-core/src/a.rs".to_owned()]);
    touched.insert(b2, vec!["crates/fg-core/src/b.rs".to_owned()]);
    touched.insert(b3, vec!["crates/fg-core/src/c.rs".to_owned()]);
    touched.insert(b4, vec!["crates/fg-core/src/d.rs".to_owned()]);

    let dag = FixtureDag::new(parents, refs, touched, vec![c2, b4]);

    let rhs_expr =
        RevsetExpr::parse("ancestors(tip) & files(root:crates/fg-core)").expect("parse rhs");
    assert_eq!(rhs_expr.evaluate(&dag).expect("eval rhs"), vec![c2]);
    assert_eq!(
        dag.fileset_calls(),
        2,
        "And(ancestors(tip), Files) must only probe the 2 commits in ancestors(tip), not all 6"
    );

    dag.reset_counts();
    let lhs_expr =
        RevsetExpr::parse("files(root:crates/fg-core) & ancestors(tip)").expect("parse lhs");
    assert_eq!(lhs_expr.evaluate(&dag).expect("eval lhs"), vec![c2]);
    assert_eq!(
        dag.fileset_calls(),
        2,
        "And(Files, ancestors(tip)) must only probe the 2 commits in ancestors(tip), not all 6"
    );

    dag.reset_counts();
    let diff_expr =
        RevsetExpr::parse("ancestors(tip) ~ files(root:crates/fg-core)").expect("parse diff");
    assert_eq!(diff_expr.evaluate(&dag).expect("eval diff"), vec![c1]);
    assert_eq!(
        dag.fileset_calls(),
        2,
        "Diff(ancestors(tip), Files) must only probe the 2 commits in ancestors(tip), not all 6"
    );
}

#[test]
fn revset_graph_queries_call_parents_at_most_once_per_commit() {
    let c1 = FixtureDag::oid(1);
    let c2 = FixtureDag::oid(2);
    let c3 = FixtureDag::oid(3);
    let c4 = FixtureDag::oid(4);
    let c5 = FixtureDag::oid(5);

    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    parents.insert(c2, vec![c1]);
    parents.insert(c3, vec![c1]);
    parents.insert(c4, vec![c2, c3]);
    parents.insert(c5, vec![c4]);

    let mut refs = BTreeMap::new();
    refs.insert("HEAD".to_owned(), c5);
    refs.insert("@".to_owned(), c5);
    refs.insert("base".to_owned(), c1);

    let dag = FixtureDag::new(parents, refs, BTreeMap::new(), vec![c5]);

    let combined = RevsetExpr::parse(
        "(roots() | merges() | parents(@) | ancestors(@) | children(base) | descendants(base)) & (base::@ | base..@)",
    )
    .expect("parse combined");
    let out: BTreeSet<Oid> = combined
        .evaluate(&dag)
        .expect("eval combined")
        .into_iter()
        .collect();
    assert_eq!(out, [c1, c2, c3, c4, c5].into_iter().collect());
    assert_eq!(
        dag.parent_calls(),
        5,
        "GraphIndex must query graph.parents() at most once per discovered commit"
    );

    dag.reset_counts();
    assert_eq!(
        RevsetExpr::parse("roots()")
            .expect("parse")
            .evaluate(&dag)
            .expect("eval"),
        vec![c1]
    );
    assert_eq!(dag.parent_calls(), 5);

    dag.reset_counts();
    assert_eq!(
        RevsetExpr::parse("merges()")
            .expect("parse")
            .evaluate(&dag)
            .expect("eval"),
        vec![c4]
    );
    assert_eq!(dag.parent_calls(), 5);

    dag.reset_counts();
    assert_eq!(
        RevsetExpr::parse("heads()")
            .expect("parse")
            .evaluate(&dag)
            .expect("eval"),
        vec![c5]
    );
    assert_eq!(dag.parent_calls(), 5);

    dag.reset_counts();
    let merge_parents: BTreeSet<Oid> = RevsetExpr::parse("parents(merges())")
        .expect("parse")
        .evaluate(&dag)
        .expect("eval")
        .into_iter()
        .collect();
    assert_eq!(merge_parents, [c2, c3].into_iter().collect());
    assert_eq!(dag.parent_calls(), 5);
}
