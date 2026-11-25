//! Unit tests for composable revset evaluation over a DAG fixture.

use std::collections::{BTreeMap, BTreeSet};

use fg_core::error::FractalResult;
use fg_core::models::Oid;

use super::super::fileset::FilesetExpr;
use super::{RevsetExpr, RevsetGraph};

struct ToyDag {
    parents: BTreeMap<Oid, Vec<Oid>>,
    refs: BTreeMap<String, Oid>,
    touched: BTreeMap<Oid, Vec<String>>,
}

impl ToyDag {
    fn oid(byte: u8) -> Oid {
        Oid::from_bytes([byte; 20])
    }
}

impl RevsetGraph for ToyDag {
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
        Ok(self.refs.get(symbol).copied())
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parents.get(commit).cloned().unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        self.refs.values().copied().collect()
    }

    fn commit_touches_fileset(&self, commit: &Oid, fileset: &FilesetExpr) -> FractalResult<bool> {
        Ok(self
            .touched
            .get(commit)
            .is_some_and(|paths| paths.iter().any(|path| fileset.matches(path))))
    }
}

#[test]
fn revset_evaluates_ranges_merges_and_files_predicates() {
    let c1 = ToyDag::oid(1);
    let c2 = ToyDag::oid(2);
    let c3 = ToyDag::oid(3);
    let c4 = ToyDag::oid(4);

    let mut parents = BTreeMap::new();
    parents.insert(c1, vec![]);
    parents.insert(c2, vec![c1]);
    parents.insert(c3, vec![c1]);
    parents.insert(c4, vec![c2, c3]);

    let mut refs = BTreeMap::new();
    refs.insert("HEAD".to_owned(), c4);
    refs.insert("@".to_owned(), c4);
    refs.insert("base".to_owned(), c1);

    let mut touched = BTreeMap::new();
    touched.insert(c1, vec!["README.md".to_owned()]);
    touched.insert(c2, vec!["crates/fg-core/src/lib.rs".to_owned()]);
    touched.insert(c3, vec!["docs/guide.md".to_owned()]);
    touched.insert(c4, vec!["crates/fg-core/src/lib.rs".to_owned()]);

    let dag = ToyDag {
        parents,
        refs,
        touched,
    };

    let range = RevsetExpr::parse("base..@").expect("parse range");
    let range_out: BTreeSet<Oid> = range
        .evaluate(&dag)
        .expect("eval range")
        .into_iter()
        .collect();
    assert_eq!(range_out, [c2, c3, c4].into_iter().collect());

    let scoped_non_merge =
        RevsetExpr::parse("files(root:crates/fg-core) ~ merges()").expect("parse files ~ merges");
    let out = scoped_non_merge.evaluate(&dag).expect("eval");
    assert_eq!(out, vec![c2]);

    let roots = RevsetExpr::parse("roots()").expect("parse roots");
    assert_eq!(roots.evaluate(&dag).expect("eval roots"), vec![c1]);
}
