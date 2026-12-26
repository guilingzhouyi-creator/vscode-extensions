//! Unit tests for revset unreachable-symbol isolation, `~files()` pushdown, and edge cases.

use std::collections::{BTreeMap, BTreeSet};

use fg_core::error::FractalResult;
use fg_core::models::Oid;

use super::super::super::fileset::FilesetExpr;
use super::super::{RevsetExpr, RevsetGraph};
use super::FixtureDag;

#[test]
fn revset_preserves_resolved_symbol_outside_all_heads() {
    let c1 = FixtureDag::oid(1);
    let c2 = FixtureDag::oid(2);
    let orphan = FixtureDag::oid(99);

    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    parents.insert(c2, vec![c1]);
    parents.insert(orphan, vec![c1]);

    let mut refs = BTreeMap::new();
    refs.insert("HEAD".to_owned(), c2);
    refs.insert("base".to_owned(), c1);
    refs.insert("orphan".to_owned(), orphan);

    let dag = FixtureDag::new(parents, refs, BTreeMap::new(), vec![c2]);

    assert_eq!(
        RevsetExpr::parse("orphan")
            .expect("parse orphan")
            .evaluate(&dag)
            .expect("eval orphan"),
        vec![orphan]
    );

    let anc: BTreeSet<Oid> = RevsetExpr::parse("ancestors(orphan)")
        .expect("parse anc")
        .evaluate(&dag)
        .expect("eval anc")
        .into_iter()
        .collect();
    assert_eq!(anc, [c1, orphan].into_iter().collect());

    let range = RevsetExpr::parse("base..orphan").expect("parse range");
    assert_eq!(range.evaluate(&dag).expect("eval range"), vec![orphan]);
}

#[test]
fn revset_unreachable_symbols_do_not_pollute_universe_operators() {
    let c1 = FixtureDag::oid(1);
    let c2 = FixtureDag::oid(2);
    let orphan_on_head = FixtureDag::oid(98);
    let orphan_root = FixtureDag::oid(99);
    let orphan_merge = FixtureDag::oid(100);

    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    parents.insert(c2, vec![c1]);
    parents.insert(orphan_on_head, vec![c2]);
    parents.insert(orphan_root, vec![]);
    parents.insert(orphan_merge, vec![c2, orphan_root]);

    let mut refs = BTreeMap::new();
    refs.insert("HEAD".to_owned(), c2);
    refs.insert("base".to_owned(), c1);
    refs.insert("orphan".to_owned(), orphan_on_head);
    refs.insert("orphan_root".to_owned(), orphan_root);
    refs.insert("orphan_merge".to_owned(), orphan_merge);

    let dag = FixtureDag::new(parents, refs, BTreeMap::new(), vec![c2]);

    assert_eq!(
        RevsetExpr::parse("heads() ~ orphan")
            .expect("parse")
            .evaluate(&dag)
            .expect("eval"),
        vec![c2]
    );

    let not_orphan: BTreeSet<Oid> = RevsetExpr::parse("~orphan")
        .expect("parse")
        .evaluate(&dag)
        .expect("eval")
        .into_iter()
        .collect();
    assert_eq!(not_orphan, [c1, c2].into_iter().collect());

    let all_with_dead_orphan: BTreeSet<Oid> = RevsetExpr::parse("all() | (orphan & none())")
        .expect("parse")
        .evaluate(&dag)
        .expect("eval")
        .into_iter()
        .collect();
    assert_eq!(all_with_dead_orphan, [c1, c2].into_iter().collect());

    assert_eq!(
        RevsetExpr::parse("roots() ~ orphan_root")
            .expect("parse")
            .evaluate(&dag)
            .expect("eval"),
        vec![c1]
    );

    assert!(RevsetExpr::parse("merges() ~ orphan_merge")
        .expect("parse")
        .evaluate(&dag)
        .expect("eval")
        .is_empty());

    let dag_range: BTreeSet<Oid> = RevsetExpr::parse("base::orphan")
        .expect("parse")
        .evaluate(&dag)
        .expect("eval")
        .into_iter()
        .collect();
    assert_eq!(dag_range, [c1, c2, orphan_on_head].into_iter().collect());
}

#[test]
fn revset_not_files_and_combined_files_pushdown_and_edge_cases() {
    let c1 = FixtureDag::oid(1);
    let c2 = FixtureDag::oid(2);
    let b1 = FixtureDag::oid(11);
    let b2 = FixtureDag::oid(12);
    let b3 = FixtureDag::oid(13);

    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    parents.insert(c2, vec![c1, c1]);
    parents.insert(b1, vec![]);
    parents.insert(b2, vec![b1]);
    parents.insert(b3, vec![b2]);

    let mut refs = BTreeMap::new();
    refs.insert("tip".to_owned(), c2);
    refs.insert("base".to_owned(), c1);
    refs.insert("HEAD".to_owned(), b3);

    let mut touched = BTreeMap::new();
    touched.insert(c1, vec!["README.md".to_owned()]);
    touched.insert(
        c2,
        vec![
            "crates/fg-core/src/lib.rs".to_owned(),
            "crates/fg-core/README.md".to_owned(),
        ],
    );
    touched.insert(b1, vec!["crates/fg-core/src/a.rs".to_owned()]);
    touched.insert(b2, vec!["docs/b.md".to_owned()]);
    touched.insert(b3, vec!["crates/fg-core/src/c.rs".to_owned()]);

    let dag = FixtureDag::new(parents, refs, touched, vec![c2, b3]);

    let rhs_not = RevsetExpr::parse("ancestors(tip) & ~files(ext:rs)").expect("parse");
    assert_eq!(rhs_not.evaluate(&dag).expect("eval"), vec![c1]);
    assert_eq!(dag.fileset_calls(), 2);

    dag.reset_counts();
    let lhs_not = RevsetExpr::parse("~files(ext:rs) & ancestors(tip)").expect("parse");
    assert_eq!(lhs_not.evaluate(&dag).expect("eval"), vec![c1]);
    assert_eq!(dag.fileset_calls(), 2);

    dag.reset_counts();
    let not_rs: BTreeSet<Oid> = RevsetExpr::parse("~files(ext:rs)")
        .expect("parse")
        .evaluate(&dag)
        .expect("eval")
        .into_iter()
        .collect();
    assert_eq!(not_rs, [c1, b2].into_iter().collect());
    assert_eq!(dag.fileset_calls(), 5);

    dag.reset_counts();
    let files_minus_head = RevsetExpr::parse("files(ext:rs) ~ ancestors(HEAD)").expect("parse");
    assert_eq!(files_minus_head.evaluate(&dag).expect("eval"), vec![c2]);
    assert_eq!(dag.fileset_calls(), 2);

    dag.reset_counts();
    let both_files = RevsetExpr::parse("files(ext:rs) & files(ext:md)").expect("parse");
    assert_eq!(both_files.evaluate(&dag).expect("eval"), vec![c2]);
    assert_eq!(dag.fileset_calls(), 5 + 3);

    assert_eq!(
        RevsetExpr::parse("children(base)")
            .expect("parse")
            .evaluate(&dag)
            .expect("eval"),
        vec![c2]
    );
}

#[test]
fn revset_empty_graph_and_fileset_error_propagation() {
    struct FailingFilesetDag(FixtureDag);

    impl RevsetGraph for FailingFilesetDag {
        fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
            self.0.resolve_symbol(symbol)
        }

        fn parents(&self, commit: &Oid) -> Vec<Oid> {
            self.0.parents(commit)
        }

        fn all_heads(&self) -> Vec<Oid> {
            self.0.all_heads()
        }

        fn commit_touches_fileset(
            &self,
            _commit: &Oid,
            _fileset: &FilesetExpr,
        ) -> FractalResult<bool> {
            Err(fg_core::error::FractalError::ObjectCodec(
                "simulated tree read failure".to_owned(),
            ))
        }
    }

    let empty = FixtureDag::new(BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), vec![]);
    for query in [
        "all()", "none()", "heads()", "roots()", "merges()", "~all()",
    ] {
        assert!(
            RevsetExpr::parse(query)
                .expect("parse")
                .evaluate(&empty)
                .expect("eval")
                .is_empty(),
            "empty graph query `{query}` must return empty"
        );
    }

    let c1 = FixtureDag::oid(1);
    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    let mut refs = BTreeMap::new();
    refs.insert("HEAD".to_owned(), c1);
    let failing = FailingFilesetDag(FixtureDag::new(parents, refs, BTreeMap::new(), vec![c1]));

    for query in [
        "files(ext:rs)",
        "all() & files(ext:rs)",
        "all() & ~files(ext:rs)",
        "~files(ext:rs)",
    ] {
        assert!(
            RevsetExpr::parse(query)
                .expect("parse")
                .evaluate(&failing)
                .is_err(),
            "query `{query}` must propagate commit_touches_fileset error"
        );
    }
}
