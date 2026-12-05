use std::collections::{BTreeSet, HashMap};

use fg_core::error::FractalResult;
use fg_core::models::Oid;

use super::{IdDag, IdSpanSet};
use crate::query::{FilesetExpr, RevsetExpr, RevsetGraph};

struct MockGraph {
    parents: HashMap<Oid, Vec<Oid>>,
    heads: Vec<Oid>,
    symbols: HashMap<String, Oid>,
    cached_dag: Option<IdDag>,
}

impl RevsetGraph for MockGraph {
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
        Ok(self.symbols.get(symbol).copied())
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parents.get(commit).cloned().unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        self.heads.clone()
    }

    fn commit_touches_fileset(&self, _commit: &Oid, _fileset: &FilesetExpr) -> FractalResult<bool> {
        Ok(false)
    }

    fn persistent_id_dag(&self) -> Option<&IdDag> {
        self.cached_dag.as_ref()
    }
}

fn oid(v: u32) -> Oid {
    let mut raw = [0u8; 20];
    raw[..4].copy_from_slice(&v.to_le_bytes());
    Oid::from_bytes(raw)
}

#[test]
fn segmented_id_dag_compresses_chains_and_matches_bfs_queries() {
    // Chain 1..=50 -> branch 51..=70 -> merge 71 (parents 50, 70) -> chain 72..=100
    let mut parents = HashMap::new();
    parents.insert(oid(1), vec![]);
    for i in 2..=50u32 {
        parents.insert(oid(i), vec![oid(i - 1)]);
    }
    parents.insert(oid(51), vec![oid(25)]);
    for i in 52..=70u32 {
        parents.insert(oid(i), vec![oid(i - 1)]);
    }
    parents.insert(oid(71), vec![oid(50), oid(70)]);
    for i in 72..=100u32 {
        parents.insert(oid(i), vec![oid(i - 1)]);
    }

    let graph = MockGraph {
        parents,
        heads: vec![oid(100)],
        symbols: HashMap::new(),
        cached_dag: None,
    };
    let dag = IdDag::build_from_graph(&graph, &graph.heads);
    assert_eq!(dag.len(), 100);
    assert!(
        dag.segment_count() <= 6,
        "100 commits should compress into <= 6 segments, got {}",
        dag.segment_count()
    );

    let v50 = IdSpanSet::singleton(dag.vertex_of(&oid(50)).expect("50"));
    let v70 = IdSpanSet::singleton(dag.vertex_of(&oid(70)).expect("70"));
    let gca = dag.gca(&v50, &v70);
    let gca_oids: BTreeSet<Oid> = gca
        .to_descending_vec()
        .into_iter()
        .filter_map(|v| dag.oid_of(v).copied())
        .collect();
    assert_eq!(gca_oids, BTreeSet::from([oid(25)]));

    let rng_set = dag.range(&v50, &v70);
    let rng_oids: BTreeSet<Oid> = rng_set
        .to_descending_vec()
        .into_iter()
        .filter_map(|v| dag.oid_of(v).copied())
        .collect();
    let expected_51_70: BTreeSet<Oid> = (51..=70u32).map(oid).collect();
    assert_eq!(rng_oids, expected_51_70);

    // Binary round-trip preserves exact topology and segments.
    let encoded = dag.to_bytes();
    let decoded = IdDag::from_bytes(&encoded).expect("decode TXDG");
    assert_eq!(decoded.len(), dag.len());
    assert_eq!(decoded.segment_count(), dag.segment_count());
    assert_eq!(decoded.range(&v50, &v70), rng_set);
}

#[test]
fn revset_id_dag_fast_path_matches_csr_across_multi_branch_dag() {
    // Root 1 + independent root 200; branches, merges, symbols.
    let mut parents = HashMap::new();
    parents.insert(oid(1), vec![]);
    for i in 2..=30u32 {
        parents.insert(oid(i), vec![oid(i - 1)]);
    }
    parents.insert(oid(31), vec![oid(10)]);
    for i in 32..=45u32 {
        parents.insert(oid(i), vec![oid(i - 1)]);
    }
    parents.insert(oid(46), vec![oid(30), oid(45)]);
    parents.insert(oid(47), vec![oid(46)]);

    // Second disconnected root chain.
    parents.insert(oid(200), vec![]);
    for i in 201..=210u32 {
        parents.insert(oid(i), vec![oid(i - 1)]);
    }

    let mut symbols = HashMap::new();
    symbols.insert("main".to_owned(), oid(47));
    symbols.insert("feat".to_owned(), oid(45));
    symbols.insert("base".to_owned(), oid(10));
    symbols.insert("side".to_owned(), oid(210));

    let csr_graph = MockGraph {
        parents: parents.clone(),
        heads: vec![oid(47), oid(210)],
        symbols: symbols.clone(),
        cached_dag: None,
    };
    let dag = IdDag::build_from_graph(&csr_graph, &csr_graph.heads);
    let dag_graph = MockGraph {
        parents,
        heads: vec![oid(47), oid(210)],
        symbols,
        cached_dag: Some(dag),
    };

    for expr_text in [
        "all()",
        "heads()",
        "roots()",
        "merges()",
        "ancestors(feat)",
        "descendants(base)",
        "base..main",
        "base::main",
        "ancestors(main) ~ ancestors(feat)",
        "(ancestors(main) & ancestors(feat)) | side",
    ] {
        let expr = RevsetExpr::parse(expr_text).expect("parse expr");
        let csr_set: BTreeSet<Oid> = expr
            .evaluate(&csr_graph)
            .expect("csr")
            .into_iter()
            .collect();
        let dag_set: BTreeSet<Oid> = expr
            .evaluate(&dag_graph)
            .expect("dag")
            .into_iter()
            .collect();
        assert_eq!(dag_set, csr_set, "mismatch on revset `{expr_text}`");
    }
}

#[test]
fn id_dag_codec_round_trips_multi_hash_32_byte_oids() {
    let root_sha256 = Oid::from_sha256([0x11; 32]);
    let child_sm3 = Oid::from_sm3([0x22; 32]);
    let tip_blake3 = Oid::from_blake3([0x33; 32]);

    let mut parents = HashMap::new();
    parents.insert(root_sha256, vec![]);
    parents.insert(child_sm3, vec![root_sha256]);
    parents.insert(tip_blake3, vec![child_sm3]);

    let graph = MockGraph {
        parents,
        heads: vec![tip_blake3],
        symbols: HashMap::new(),
        cached_dag: None,
    };
    let dag = IdDag::build_from_graph(&graph, &graph.heads);
    let encoded = dag.to_bytes();
    let decoded = IdDag::from_bytes(&encoded).expect("decode multi-hash IdDag");
    assert_eq!(decoded.vertex_of(&root_sha256), dag.vertex_of(&root_sha256));
    assert_eq!(decoded.vertex_of(&child_sm3), dag.vertex_of(&child_sm3));
    assert_eq!(decoded.vertex_of(&tip_blake3), dag.vertex_of(&tip_blake3));
}
