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

    // 3. Shared-deep (`mid..@`, 1,000 commits) and multi-seed (`(mid | recent)..@`).
    let from_deep = shared_idx
        .index_of(&CountingDag::oid(1_000))
        .expect("mid id");
    let (base_deep_edges, base_deep_bm) = count_baseline_edges(&shared_idx, from_deep, to_shared);
    let (opt_deep_edges, opt_deep_bm) = count_pruned_edges(&shared_idx, from_deep, to_shared);
    assert_eq!(opt_deep_bm, base_deep_bm);
    assert_eq!(opt_deep_bm.len(), 1_000);
    assert!(opt_deep_edges < base_deep_edges);

    let mut multi_from = RoaringBitmap::new();
    multi_from.insert(from_deep);
    multi_from.insert(from_shared);
    let mut multi_to = RoaringBitmap::new();
    multi_to.insert(to_shared);
    multi_to.insert(
        shared_idx
            .index_of(&CountingDag::oid(1_998))
            .expect("1998 id"),
    );
    let multi_base =
        expand_ancestors(&shared_idx, &multi_to) - expand_ancestors(&shared_idx, &multi_from);
    let multi_opt = eval_half_open_range(&shared_idx, &multi_from, &multi_to);
    assert_eq!(multi_opt, multi_base);
    assert_eq!(multi_opt.len(), 5);

    let mut from_deep_bm = RoaringBitmap::new();
    from_deep_bm.insert(from_deep);
    let t_deep_base = Instant::now();
    for _ in 0..500 {
        let out =
            expand_ancestors(&shared_idx, &to_s_bm) - expand_ancestors(&shared_idx, &from_deep_bm);
        assert_eq!(out.len(), 1_000);
    }
    let d_deep_base = t_deep_base.elapsed();
    let t_deep_opt = Instant::now();
    for _ in 0..500 {
        let out = eval_half_open_range(&shared_idx, &from_deep_bm, &to_s_bm);
        assert_eq!(out.len(), 1_000);
    }
    let d_deep_opt = t_deep_opt.elapsed();

    let t_m_base = Instant::now();
    for _ in 0..500 {
        let out =
            expand_ancestors(&shared_idx, &multi_to) - expand_ancestors(&shared_idx, &multi_from);
        assert_eq!(out.len(), 5);
    }
    let d_m_base = t_m_base.elapsed();
    let t_m_opt = Instant::now();
    for _ in 0..500 {
        let out = eval_half_open_range(&shared_idx, &multi_from, &multi_to);
        assert_eq!(out.len(), 5);
    }
    let d_m_opt = t_m_opt.elapsed();

    eprintln!(
        "[half_open_probe] shared_short_edges=({base_shared_edges}->{opt_shared_edges}) \
         shared_short_500=(base={d_s_base:?}, opt={d_s_opt:?}) \
         shared_deep_edges=({base_deep_edges}->{opt_deep_edges}) \
         shared_deep_500=(base={d_deep_base:?}, opt={d_deep_opt:?}) \
         disjoint_edges=({base_disj_edges}->{opt_disj_edges}) \
         disjoint_500=(base={d_d_base:?}, opt={d_d_opt:?}) \
         multi_seed_500=(base={d_m_base:?}, opt={d_m_opt:?})"
    );
}

#[test]
fn non_dag_range_queries_skip_poset_timestamp_scan_and_match_oracle() {
    let dag = CountingDag::linear_with_branches(1_500);

    for (expr_str, expected_count) in [
        ("recent..@", 5usize),
        ("@..recent", 0usize),
        ("@..@", 0usize),
        ("mid..@", 750usize),
        ("all() ~ ancestors(mid)", 750usize),
    ] {
        dag.reset();
        let expr = RevsetExpr::parse(expr_str).expect("parse");
        let got: BTreeSet<Oid> = expr.evaluate(&dag).expect("eval").into_iter().collect();
        assert_eq!(got.len(), expected_count, "unexpected count for {expr_str}");
        assert_eq!(
            dag.timestamp_calls.load(Ordering::SeqCst),
            0,
            "non-DagRange `{expr_str}` must skip commit_timestamp scans"
        );
    }

    // Differential parity against brute-force ancestor set difference on cyclic edges.
    let mut parents = BTreeMap::new();
    let a = CountingDag::oid(1);
    let b = CountingDag::oid(2);
    let c = CountingDag::oid(3);
    let d = CountingDag::oid(4);
    let e = CountingDag::oid(5);
    parents.insert(a, vec![b]);
    parents.insert(b, vec![a]);
    parents.insert(c, vec![b]);
    parents.insert(d, vec![c]);
    parents.insert(e, vec![d, a]);
    let mut refs = BTreeMap::new();
    refs.insert("c".to_owned(), c);
    refs.insert("e".to_owned(), e);
    refs.insert("HEAD".to_owned(), e);
    let cyc_dag = CountingDag {
        parents,
        refs,
        timestamps: BTreeMap::new(),
        heads: vec![e],
        parent_calls: AtomicUsize::new(0),
        timestamp_calls: AtomicUsize::new(0),
    };
    let got: BTreeSet<Oid> = RevsetExpr::parse("c..e")
        .expect("parse c..e")
        .evaluate(&cyc_dag)
        .expect("eval c..e")
        .into_iter()
        .collect();
    let expected: BTreeSet<Oid> = oracle_ancestors(&cyc_dag, &[e])
        .difference(&oracle_ancestors(&cyc_dag, &[c]))
        .copied()
        .collect();
    assert_eq!(got, expected);
}

#[test]
fn csr_retained_space_drops_unused_reverse_counts_poset_and_oid_map() {
    const N: u32 = 10_000;
    let dag = CountingDag::linear_with_branches(N);

    // 1. Range query (`recent..@`): retains `oid_to_idx` for O(1) symbol lookup and forward CSR,
    //    while skipping reverse CSR, parent_counts, and poset vectors.
    let range_expr = RevsetExpr::parse("recent..@").expect("parse recent..@");
    let range_idx = GraphIndex::collect_for_expr(&dag, &range_expr);
    let range_mem = range_idx.memory_breakdown();
    assert_eq!(range_mem.reverse_csr_bytes, 0);
    assert_eq!(range_mem.parent_counts_bytes, 0);
    assert_eq!(range_mem.poset_bytes, 0);
    assert!(range_mem.oid_to_idx_bytes > 0);
    assert!(range_mem.oids_bytes > 0 && range_mem.forward_csr_bytes > 0);
    assert_eq!(
        range_mem.retained_bytes,
        range_mem.oids_bytes + range_mem.oid_to_idx_bytes + range_mem.forward_csr_bytes
    );
    assert_eq!(range_expr.evaluate(&dag).expect("eval recent..@").len(), 5);

    // 2. `all()` query (symbol-free): skips forward CSR, reverse CSR, parent_counts, poset,
    //    `oid_to_idx`, and peak `raw_parent_oids` scratch (`peak_scratch_bytes == 0`).
    let all_expr = RevsetExpr::parse("all()").expect("parse all()");
    let all_idx = GraphIndex::collect_for_expr(&dag, &all_expr);
    let all_mem = all_idx.memory_breakdown();
    assert_eq!(all_mem.forward_csr_bytes, 0);
    assert_eq!(all_mem.reverse_csr_bytes, 0);
    assert_eq!(all_mem.parent_counts_bytes, 0);
    assert_eq!(all_mem.poset_bytes, 0);
    assert_eq!(all_mem.oid_to_idx_bytes, 0);
    assert_eq!(all_mem.peak_scratch_bytes, 0);
    assert_eq!(all_mem.retained_bytes, all_mem.oids_bytes);
    assert!(all_idx.index_of(&CountingDag::oid(1)).is_none());
    assert_eq!(
        all_expr.evaluate(&dag).expect("eval all()").len(),
        N as usize
    );

    // 3. `heads()` (symbol-free): needs reverse CSR (in-place without child_counts), skips
    //    parent_counts, poset, and drops `oid_to_idx` before reverse CSR build.
    let heads_expr = RevsetExpr::parse("heads()").expect("parse heads()");
    let heads_idx = GraphIndex::collect_for_expr(&dag, &heads_expr);
    let heads_mem = heads_idx.memory_breakdown();
    assert!(heads_mem.reverse_csr_bytes > 0);
    assert_eq!(heads_mem.parent_counts_bytes, 0);
    assert_eq!(heads_mem.poset_bytes, 0);
    assert_eq!(heads_mem.oid_to_idx_bytes, 0);
    assert_eq!(
        heads_expr.evaluate(&dag).expect("eval heads()"),
        vec![CountingDag::oid(N)]
    );

    // 4. `roots() | merges()` (symbol-free): needs parent_counts, skips forward/reverse CSR,
    //    poset, `oid_to_idx`, and peak `raw_parent_oids` (`peak_scratch_bytes == 0`).
    let rm_expr = RevsetExpr::parse("roots() | merges()").expect("parse roots | merges");
    let rm_idx = GraphIndex::collect_for_expr(&dag, &rm_expr);
    let rm_mem = rm_idx.memory_breakdown();
    assert_eq!(rm_mem.forward_csr_bytes, 0);
    assert_eq!(rm_mem.reverse_csr_bytes, 0);
    assert!(rm_mem.parent_counts_bytes > 0);
    assert_eq!(rm_mem.poset_bytes, 0);
    assert_eq!(rm_mem.oid_to_idx_bytes, 0);
    assert_eq!(rm_mem.peak_scratch_bytes, 0);

    // 5. `DagRange` (`mid::@`): needs full poset + reverse CSR + `oid_to_idx` for O(1) symbols;
    //    without timestamps `ccds` is freed (0 B) instead of retaining 80,000 B capacity.
    let dag_range_expr = RevsetExpr::parse("mid::@").expect("parse mid::@");
    let dag_range_idx = GraphIndex::collect_for_expr(&dag, &dag_range_expr);
    let dag_range_mem = dag_range_idx.memory_breakdown();
    assert!(dag_range_mem.reverse_csr_bytes > 0);
    assert!(dag_range_mem.parent_counts_bytes > 0);
    assert!(dag_range_mem.poset_bytes > 0);
    assert!(dag_range_mem.oid_to_idx_bytes > 0);
    assert!(
        range_mem.retained_bytes < dag_range_mem.retained_bytes,
        "range retained bytes ({}) should be strictly less than full DagRange retained bytes ({})",
        range_mem.retained_bytes,
        dag_range_mem.retained_bytes
    );
    assert!(
        all_mem.retained_bytes < dag_range_mem.retained_bytes / 2,
        "symbol-free `all()` retained bytes ({}) should be < 50% of full DagRange retained bytes ({})",
        all_mem.retained_bytes,
        dag_range_mem.retained_bytes
    );

    let no_ts_dag = CountingDag {
        parents: dag.parents.clone(),
        refs: dag.refs.clone(),
        timestamps: BTreeMap::new(),
        heads: dag.heads.clone(),
        parent_calls: AtomicUsize::new(0),
        timestamp_calls: AtomicUsize::new(0),
    };
    let no_ts_idx = GraphIndex::collect_for_expr(&no_ts_dag, &dag_range_expr);
    let no_ts_mem = no_ts_idx.memory_breakdown();
    assert!(
        no_ts_mem.poset_bytes < dag_range_mem.poset_bytes,
        "missing-timestamp DagRange must not retain ccds capacity: {:?} vs {:?}",
        no_ts_mem.poset_bytes,
        dag_range_mem.poset_bytes
    );

    // 6. Single-symbol query (`@`) retains `oid_to_idx` for O(1) lookup without forward/reverse CSR.
    let sym_expr = RevsetExpr::parse("@").expect("parse @");
    let sym_idx = GraphIndex::collect_for_expr(&dag, &sym_expr);
    let sym_mem = sym_idx.memory_breakdown();
    assert!(sym_mem.oid_to_idx_bytes > 0);
    assert_eq!(sym_mem.forward_csr_bytes, 0);
    assert_eq!(sym_mem.reverse_csr_bytes, 0);
    assert_eq!(sym_mem.peak_scratch_bytes, 0);
    assert_eq!(
        sym_expr.evaluate(&dag).expect("eval @"),
        vec![CountingDag::oid(N)]
    );

    // 7. Measure single cold+eval latency on 10,000-node DAG across `all()`, `roots()|merges()`, `@`, and `recent..@`.
    let t_all = Instant::now();
    assert_eq!(all_expr.evaluate(&dag).expect("eval").len(), N as usize);
    let d_all = t_all.elapsed();
    let t_rm = Instant::now();
    assert!(!rm_expr.evaluate(&dag).expect("eval").is_empty());
    let d_rm = t_rm.elapsed();
    let t_sym = Instant::now();
    assert_eq!(sym_expr.evaluate(&dag).expect("eval").len(), 1);
    let d_sym = t_sym.elapsed();
    let t_range = Instant::now();
    assert_eq!(range_expr.evaluate(&dag).expect("eval").len(), 5);
    let d_range = t_range.elapsed();

    eprintln!(
        "[csr_space_10k] all_mem={:?} rm_mem={:?} sym_mem={:?} heads_mem={:?} range_mem={:?} dag_range_mem={:?} no_ts_poset_bytes={} eval1=(all={d_all:?}, rm={d_rm:?}, sym={d_sym:?}, range={d_range:?})",
        all_mem,
        rm_mem,
        sym_mem,
        heads_mem,
        range_mem,
        dag_range_mem,
        no_ts_mem.poset_bytes,
    );
}
