use super::{IncrementalQueryGraph, QueryEvalKind, QueryKey};

#[test]
fn unchanged_input_skips_revision_bump_and_hits_cache() {
    let mut graph = IncrementalQueryGraph::new();
    let d1 = [0x11u8; 32];
    assert!(graph.set_input_digest(QueryKey::IndexTreeDigest, d1));
    let rev_after_first = graph.current_revision();
    assert!(!graph.set_input_digest(QueryKey::IndexTreeDigest, d1));
    assert_eq!(graph.current_revision(), rev_after_first);

    let mut calls = 0usize;
    let first = graph.verify_or_compute(
        QueryKey::RepoStatusSnapshot,
        &[QueryKey::IndexTreeDigest],
        || {
            calls += 1;
            [0xAAu8; 32]
        },
    );
    assert_eq!(first.kind, QueryEvalKind::Recomputed);
    assert!(first.changed);
    assert_eq!(calls, 1);

    let second = graph.verify_or_compute(
        QueryKey::RepoStatusSnapshot,
        &[QueryKey::IndexTreeDigest],
        || {
            calls += 1;
            [0xAAu8; 32]
        },
    );
    assert_eq!(second.kind, QueryEvalKind::Hit);
    assert!(!second.changed);
    assert_eq!(calls, 1);
    assert_eq!(graph.stats().hits, 1);
}

#[test]
fn upstream_input_change_triggers_early_cutoff_for_downstream_when_derived_digest_invariant() {
    let mut graph = IncrementalQueryGraph::new();
    graph.set_input_digest(QueryKey::IndexTreeDigest, [0x01; 32]);
    graph.set_input_digest(QueryKey::HeadRefState, [0x02; 32]);

    let mut mid_calls = 0usize;
    let mut down_calls = 0usize;
    let mid_key = QueryKey::WorktreeFingerprint(7);
    let down_key = QueryKey::RevsetResult(99);

    let _ = graph.verify_or_compute(mid_key, &[QueryKey::IndexTreeDigest], || {
        mid_calls += 1;
        [0x55; 32]
    });
    let _ = graph.verify_or_compute(down_key, &[mid_key], || {
        down_calls += 1;
        [0x77; 32]
    });
    assert_eq!((mid_calls, down_calls), (1, 1));

    // Mutate HeadRefState only (IndexTreeDigest unchanged) -> mid_key gets EarlyCutoff without recompute!
    assert!(graph.set_input_digest(QueryKey::HeadRefState, [0x03; 32]));
    let mid_cut = graph.verify_or_compute(mid_key, &[QueryKey::IndexTreeDigest], || {
        mid_calls += 1;
        [0x55; 32]
    });
    assert_eq!(mid_cut.kind, QueryEvalKind::EarlyCutoff);
    assert_eq!(mid_calls, 1);

    // Mutate IndexTreeDigest -> mid recomputes, STILL returns [0x55; 32], so downstream gets EarlyCutoff!
    assert!(graph.set_input_digest(QueryKey::IndexTreeDigest, [0x09; 32]));
    let mid_re = graph.verify_or_compute(mid_key, &[QueryKey::IndexTreeDigest], || {
        mid_calls += 1;
        [0x55; 32]
    });
    assert_eq!(mid_re.kind, QueryEvalKind::Recomputed);
    assert!(!mid_re.changed);
    assert_eq!(mid_calls, 2);

    let down_cut = graph.verify_or_compute(down_key, &[mid_key], || {
        down_calls += 1;
        [0x77; 32]
    });
    assert_eq!(down_cut.kind, QueryEvalKind::EarlyCutoff);
    assert_eq!(down_calls, 1);
    assert!(graph.stats().early_cutoffs >= 2);
}

#[test]
fn bounded_capacity_evicts_oldest_verified_non_input_entries() {
    let mut graph = IncrementalQueryGraph::with_capacity(8);
    graph.set_input_digest(QueryKey::IndexTreeDigest, [0x42; 32]);
    for id in 0..20u64 {
        let _ = graph.verify_or_compute(
            QueryKey::RevsetResult(id),
            &[QueryKey::IndexTreeDigest],
            || [id as u8; 32],
        );
    }
    let stats = graph.stats();
    assert!(stats.cached_nodes <= 8);
    assert!(stats.evictions >= 12);
}
