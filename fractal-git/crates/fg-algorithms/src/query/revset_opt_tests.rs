//! Differential and work-counter tests for `DagRange`-gated poset metadata
//! and dense-bitset `HalfOpenRange` pruning across both shared-history and
//! disjoint-history graphs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use fg_core::error::FractalResult;
use fg_core::models::Oid;
use roaring::RoaringBitmap;

use super::super::fileset::FilesetExpr;
use super::graph_ops::{eval_half_open_range, expand_ancestors, GraphIndex};
use super::{RevsetExpr, RevsetGraph};

struct CountingDag {
    parents: BTreeMap<Oid, Vec<Oid>>,
    refs: BTreeMap<String, Oid>,
    timestamps: BTreeMap<Oid, u64>,
    heads: Vec<Oid>,
    parent_calls: AtomicUsize,
    timestamp_calls: AtomicUsize,
}

impl CountingDag {
    fn oid(n: u32) -> Oid {
        let mut raw = [0u8; 20];
        raw[0..4].copy_from_slice(&n.to_be_bytes());
        raw[4] = 0x5A;
        Oid::from_bytes(raw)
    }

    fn linear_with_branches(len: u32) -> Self {
        let mut parents = BTreeMap::new();
        let mut timestamps = BTreeMap::new();
        let mut refs = BTreeMap::new();
        for i in 1..=len {
            let id = Self::oid(i);
            let p = if i == 1 {
                Vec::new()
            } else if i % 17 == 0 && i > 17 {
                vec![Self::oid(i - 1), Self::oid(i - 8)]
            } else {
                vec![Self::oid(i - 1)]
            };
            parents.insert(id, p);
            timestamps.insert(id, 1_700_000_000 + u64::from(i) * 10);
        }
        let head = Self::oid(len);
        refs.insert("HEAD".to_owned(), head);
        refs.insert("@".to_owned(), head);
        refs.insert("recent".to_owned(), Self::oid(len.saturating_sub(5)));
        refs.insert("mid".to_owned(), Self::oid(len / 2));
        refs.insert("base".to_owned(), Self::oid(1));
        Self {
            parents,
            refs,
            timestamps,
            heads: vec![head],
            parent_calls: AtomicUsize::new(0),
            timestamp_calls: AtomicUsize::new(0),
        }
    }

    fn disjoint_branches(branch_len: u32) -> Self {
        let mut parents = BTreeMap::new();
        let mut timestamps = BTreeMap::new();
        let mut refs = BTreeMap::new();
        for i in 1..=branch_len {
            let a_id = Self::oid(i);
            let a_parent = if i == 1 {
                vec![]
            } else {
                vec![Self::oid(i - 1)]
            };
            parents.insert(a_id, a_parent);
            timestamps.insert(a_id, 1_700_000_000 + u64::from(i) * 10);

            let b_offset = 100_000 + i;
            let b_id = Self::oid(b_offset);
            let b_parent = if i == 1 {
                vec![]
            } else {
                vec![Self::oid(b_offset - 1)]
            };
            parents.insert(b_id, b_parent);
            timestamps.insert(b_id, 1_700_000_000 + u64::from(i) * 10);
        }
        let tip_a = Self::oid(branch_len);
        let tip_b = Self::oid(100_000 + branch_len);
        refs.insert("branch_a".to_owned(), tip_a);
        refs.insert("branch_b".to_owned(), tip_b);
        refs.insert("HEAD".to_owned(), tip_b);
        Self {
            parents,
            refs,
            timestamps,
            heads: vec![tip_a, tip_b],
            parent_calls: AtomicUsize::new(0),
            timestamp_calls: AtomicUsize::new(0),
        }
    }

    fn reset(&self) {
        self.parent_calls.store(0, Ordering::SeqCst);
        self.timestamp_calls.store(0, Ordering::SeqCst);
    }
}

impl RevsetGraph for CountingDag {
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

    fn commit_touches_fileset(&self, _commit: &Oid, _fileset: &FilesetExpr) -> FractalResult<bool> {
        Ok(false)
    }

    fn commit_timestamp(&self, commit: &Oid) -> Option<u64> {
        self.timestamp_calls.fetch_add(1, Ordering::SeqCst);
        self.timestamps.get(commit).copied()
    }
}

fn oracle_ancestors(dag: &CountingDag, seeds: &[Oid]) -> BTreeSet<Oid> {
    let mut visited = BTreeSet::new();
    let mut stack = seeds.to_vec();
    while let Some(oid) = stack.pop() {
        if visited.insert(oid) {
            for p in dag.parents.get(&oid).into_iter().flatten() {
                if !visited.contains(p) {
                    stack.push(*p);
                }
            }
        }
    }
    visited
}

fn count_baseline_edges(index: &GraphIndex, from_id: u32, to_id: u32) -> (usize, RoaringBitmap) {
    let mut from_bm = RoaringBitmap::new();
    from_bm.insert(from_id);
    let mut to_bm = RoaringBitmap::new();
    to_bm.insert(to_id);
    let anc_from = expand_ancestors(index, &from_bm);
    let anc_to = expand_ancestors(index, &to_bm);
    let mut edges = 0usize;
    for id in anc_from.iter().chain(anc_to.iter()) {
        edges += index.parents_of(id).len();
    }
    (edges, anc_to - anc_from)
}

fn count_pruned_edges(index: &GraphIndex, from_id: u32, to_id: u32) -> (usize, RoaringBitmap) {
    let mut from_bm = RoaringBitmap::new();
    from_bm.insert(from_id);
    let mut to_bm = RoaringBitmap::new();
    to_bm.insert(to_id);
    let anc_from = expand_ancestors(index, &from_bm);
    let out = eval_half_open_range(index, &from_bm, &to_bm);
    let mut edges = 0usize;
    for id in anc_from.iter().chain(out.iter()) {
        edges += index.parents_of(id).len();
    }
    (edges, out)
}

#[test]
fn half_open_range_shared_and_disjoint_parity_and_counters() {
    // 1. Shared history: 2,000-node DAG with `recent..@` (5-commit tail).
    let shared_dag = CountingDag::linear_with_branches(2_000);
    let shared_expr = RevsetExpr::parse("recent..@").expect("parse shared");
    let shared_idx = GraphIndex::collect_for_expr(&shared_dag, &shared_expr);
    let from_shared = shared_idx
        .index_of(&CountingDag::oid(1_995))
        .expect("recent id");
    let to_shared = shared_idx.index_of(&CountingDag::oid(2_000)).expect("@ id");
    let (base_shared_edges, base_shared_bm) =
        count_baseline_edges(&shared_idx, from_shared, to_shared);
    let (opt_shared_edges, opt_shared_bm) = count_pruned_edges(&shared_idx, from_shared, to_shared);
    assert_eq!(opt_shared_bm, base_shared_bm);
    assert_eq!(opt_shared_bm.len(), 5);
    assert!(
        opt_shared_edges < base_shared_edges / 2 + 20,
        "shared history edge visits must drop nearly 2x: opt={opt_shared_edges}, base={base_shared_edges}"
    );

    // 2. Disjoint history: two independent 1,000-commit chains `branch_a..branch_b`.
    let disj_dag = CountingDag::disjoint_branches(1_000);
    let disj_expr = RevsetExpr::parse("branch_a..branch_b").expect("parse disjoint");
    let disj_idx = GraphIndex::collect_for_expr(&disj_dag, &disj_expr);
    let from_disj = disj_idx
        .index_of(&CountingDag::oid(1_000))
        .expect("branch_a id");
    let to_disj = disj_idx
        .index_of(&CountingDag::oid(101_000))
        .expect("branch_b id");
    let (base_disj_edges, base_disj_bm) = count_baseline_edges(&disj_idx, from_disj, to_disj);
    let (opt_disj_edges, opt_disj_bm) = count_pruned_edges(&disj_idx, from_disj, to_disj);
    assert_eq!(opt_disj_bm, base_disj_bm);
    assert_eq!(opt_disj_bm.len(), 1_000);
    assert_eq!(opt_disj_edges, base_disj_edges);

    // Measure isolated GraphIndex evaluation latency across 1,000 iterations for both shapes.
    let mut from_s_bm = RoaringBitmap::new();
    from_s_bm.insert(from_shared);
    let mut to_s_bm = RoaringBitmap::new();
    to_s_bm.insert(to_shared);

    let t_s_base = Instant::now();
    for _ in 0..500 {
        let out =
            expand_ancestors(&shared_idx, &to_s_bm) - expand_ancestors(&shared_idx, &from_s_bm);
        assert_eq!(out.len(), 5);
    }
    let d_s_base = t_s_base.elapsed();

    let t_s_opt = Instant::now();
    for _ in 0..500 {
        let out = eval_half_open_range(&shared_idx, &from_s_bm, &to_s_bm);
        assert_eq!(out.len(), 5);
    }
    let d_s_opt = t_s_opt.elapsed();

    let mut from_d_bm = RoaringBitmap::new();
    from_d_bm.insert(from_disj);
    let mut to_d_bm = RoaringBitmap::new();
    to_d_bm.insert(to_disj);

    let t_d_base = Instant::now();
    for _ in 0..500 {
        let out = expand_ancestors(&disj_idx, &to_d_bm) - expand_ancestors(&disj_idx, &from_d_bm);
        assert_eq!(out.len(), 1_000);
    }
    let d_d_base = t_d_base.elapsed();

    let t_d_opt = Instant::now();
    for _ in 0..500 {
        let out = eval_half_open_range(&disj_idx, &from_d_bm, &to_d_bm);
        assert_eq!(out.len(), 1_000);
    }
    let d_d_opt = t_d_opt.elapsed();

}
