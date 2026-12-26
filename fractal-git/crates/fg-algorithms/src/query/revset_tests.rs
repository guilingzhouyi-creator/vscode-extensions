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

struct TimestampedDag {
    parents: BTreeMap<Oid, Vec<Oid>>,
    refs: BTreeMap<String, Oid>,
    timestamps: BTreeMap<Oid, u64>,
}

impl RevsetGraph for TimestampedDag {
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
        Ok(self.refs.get(symbol).copied())
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parents.get(commit).cloned().unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        self.refs.values().copied().collect()
    }

    fn commit_touches_fileset(&self, _commit: &Oid, _fileset: &FilesetExpr) -> FractalResult<bool> {
        Ok(false)
    }

    fn commit_timestamp(&self, commit: &Oid) -> Option<u64> {
        self.timestamps.get(commit).copied()
    }
}

fn brute_force_dag_range<G: RevsetGraph>(graph: &G, from: &[Oid], to: &[Oid]) -> BTreeSet<Oid> {
    let mut ancestors = BTreeSet::new();
    let mut stack: Vec<Oid> = to.to_vec();
    while let Some(oid) = stack.pop() {
        if ancestors.insert(oid) {
            for p in graph.parents(&oid) {
                if !ancestors.contains(&p) {
                    stack.push(p);
                }
            }
        }
    }

    let mut all_nodes = BTreeSet::new();
    let mut all_stack = graph.all_heads();
    all_stack.extend_from_slice(from);
    all_stack.extend_from_slice(to);
    while let Some(oid) = all_stack.pop() {
        if all_nodes.insert(oid) {
            for p in graph.parents(&oid) {
                if !all_nodes.contains(&p) {
                    all_stack.push(p);
                }
            }
        }
    }

    let mut children: BTreeMap<Oid, Vec<Oid>> = BTreeMap::new();
    for &node in &all_nodes {
        for p in graph.parents(&node) {
            children.entry(p).or_default().push(node);
        }
    }

    let mut descendants = BTreeSet::new();
    let mut desc_stack: Vec<Oid> = from.to_vec();
    while let Some(oid) = desc_stack.pop() {
        if descendants.insert(oid) {
            if let Some(ch) = children.get(&oid) {
                for &c in ch {
                    if !descendants.contains(&c) {
                        desc_stack.push(c);
                    }
                }
            }
        }
    }

    ancestors.intersection(&descendants).copied().collect()
}

fn mk_oid(n: u32) -> Oid {
    let mut bytes = [0u8; 20];
    bytes[0..4].copy_from_slice(&n.to_be_bytes());
    Oid::from_bytes(bytes)
}

#[test]
fn dag_range_matches_bruteforce_on_diamonds_chains_disjoint_and_multiseed() {
    let mut parents = BTreeMap::new();
    let mut timestamps = BTreeMap::new();
    let mut refs = BTreeMap::new();

    // Deep chain c1..c30 + diamond branch off c10..c20 + disjoint branch d1..d10
    for i in 1..=30u32 {
        let oid = mk_oid(i);
        parents.insert(oid, if i == 1 { vec![] } else { vec![mk_oid(i - 1)] });
        // Include intentional clock skew on c15 to exercise CCD monotonicity
        let ts = if i == 15 {
            50
        } else {
            1_000 + u64::from(i) * 10
        };
        timestamps.insert(oid, ts);
        refs.insert(format!("c{i}"), oid);
    }
    let b1 = mk_oid(101);
    let b2 = mk_oid(102);
    parents.insert(b1, vec![mk_oid(10)]);
    timestamps.insert(b1, 900); // skewed timestamp lower than parent
    parents.insert(b2, vec![b1, mk_oid(15)]);
    timestamps.insert(b2, 1_500);
    parents.insert(mk_oid(20), vec![mk_oid(19), b2]);
    refs.insert("b1".to_owned(), b1);
    refs.insert("b2".to_owned(), b2);

    for i in 1..=10u32 {
        let oid = mk_oid(200 + i);
        parents.insert(
            oid,
            if i == 1 {
                vec![]
            } else {
                vec![mk_oid(200 + i - 1)]
            },
        );
        timestamps.insert(oid, 2_000 + u64::from(i) * 10);
        refs.insert(format!("d{i}"), oid);
    }
    refs.insert("HEAD".to_owned(), mk_oid(30));

    let dag = TimestampedDag {
        parents,
        refs,
        timestamps,
    };

    let cases = [
        ("c10::c25", vec![mk_oid(10)], vec![mk_oid(25)]),
        ("c10::b2", vec![mk_oid(10)], vec![b2]),
        ("c25::c10", vec![mk_oid(25)], vec![mk_oid(10)]),
        ("c5::d5", vec![mk_oid(5)], vec![mk_oid(205)]),
        (
            "(c5 | d2)::(c20 | d8)",
            vec![mk_oid(5), mk_oid(202)],
            vec![mk_oid(20), mk_oid(208)],
        ),
        (
            "(c18 | c25)::(c12 | c22)",
            vec![mk_oid(18), mk_oid(25)],
            vec![mk_oid(12), mk_oid(22)],
        ),
        ("c30::c30", vec![mk_oid(30)], vec![mk_oid(30)]),
    ];

    for (expr_str, from, to) in cases {
        let expr = RevsetExpr::parse(expr_str).expect("parse dag range");
        let got: BTreeSet<Oid> = expr
            .evaluate(&dag)
            .expect("eval dag range")
            .into_iter()
            .collect();
        let expected = brute_force_dag_range(&dag, &from, &to);
        assert_eq!(got, expected, "mismatch for {expr_str}");
    }
}

#[test]
fn dag_range_falls_back_soundly_on_synthetic_cycle() {
    let a = mk_oid(1);
    let b = mk_oid(2);
    let c = mk_oid(3);
    let d = mk_oid(4);

    let mut parents = BTreeMap::new();
    parents.insert(a, vec![c]); // cycle a -> c -> b -> a
    parents.insert(b, vec![a]);
    parents.insert(c, vec![b]);
    parents.insert(d, vec![c]);

    let mut refs = BTreeMap::new();
    refs.insert("a".to_owned(), a);
    refs.insert("b".to_owned(), b);
    refs.insert("c".to_owned(), c);
    refs.insert("d".to_owned(), d);
    refs.insert("HEAD".to_owned(), d);

    let mut timestamps = BTreeMap::new();
    timestamps.insert(a, 100);
    timestamps.insert(b, 101);
    timestamps.insert(c, 102);
    timestamps.insert(d, 103);

    let dag = TimestampedDag {
        parents,
        refs,
        timestamps,
    };

    let got: BTreeSet<Oid> = RevsetExpr::parse("a::d")
        .expect("parse cyclic range")
        .evaluate(&dag)
        .expect("eval cyclic range")
        .into_iter()
        .collect();
    let expected = brute_force_dag_range(&dag, &[a], &[d]);
    assert_eq!(got, expected);
    assert_eq!(got, [a, b, c, d].into_iter().collect());
}
