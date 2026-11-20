//! Unit tests for the N-API exposure layer (`auto-refactor-core`).
//!
//! Verifies every exported N-API operator across the 5 retained native compute crates
//! (`ops-diff`, `ops-graph`, `ops-pattern`, `ops-clone`, `ops-math`), covering DTO
//! conversions, optional-parameter defaults, and operator edge cases.

use std::collections::HashMap;

use super::*;

#[test]
fn version_constant_matches_contract() {
    assert_eq!(VERSION, "0.4.0-rust-native");
}

#[test]
fn histogram_diff_of_identical_and_empty_content_is_empty() {
    assert!(compute_histogram_diff(String::new(), String::new()).is_empty());
    assert!(compute_histogram_diff("a\nb\n".to_string(), "a\nb\n".to_string()).is_empty());
}

#[test]
fn histogram_diff_reports_changed_inserted_and_deleted_lines() {
    let hunks = compute_histogram_diff("a\nb\nc\n".to_string(), "a\nB\nc\n".to_string());
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].old_start, 1);
    assert_eq!(hunks[0].new_start, 1);
    assert!(hunks[0].lines.iter().any(|l| l == "-b"));
    assert!(hunks[0].lines.iter().any(|l| l == "+B"));

    let ins = compute_histogram_diff(String::new(), "x\ny".to_string());
    assert_eq!(ins.len(), 1);
    assert_eq!(ins[0].new_lines, 2);

    let del = compute_histogram_diff("x\ny".to_string(), String::new());
    assert_eq!(del.len(), 1);
    assert_eq!(del[0].old_lines, 2);
}

#[test]
fn histogram_diff_separates_distant_hunks_and_handles_unicode() {
    let mut old_lines = vec!["HEAD_OLD".to_string()];
    let mut new_lines = vec!["HEAD_NEW".to_string()];
    for i in 0..10 {
        let filler = format!("line_{i}");
        old_lines.push(filler.clone());
        new_lines.push(filler);
    }
    old_lines.push("TAIL_旧".to_string());
    new_lines.push("TAIL_新".to_string());

    let hunks = compute_histogram_diff(old_lines.join("\r\n"), new_lines.join("\r\n"));
    assert_eq!(hunks.len(), 2);
    assert!(hunks[0].lines.iter().any(|l| l == "+HEAD_NEW"));
    assert!(hunks[1].lines.iter().any(|l| l == "+TAIL_新"));
}

#[test]
fn bit_parallel_distance_covers_empty_64_128_and_scalar_paths() {
    assert_eq!(
        compute_bit_parallel_distance(vec![].into(), vec![].into()),
        0
    );
    assert_eq!(
        compute_bit_parallel_distance(vec![1, 2, 3].into(), vec![].into()),
        3
    );
    assert_eq!(
        compute_bit_parallel_distance(vec![].into(), vec![1, 2, 3, 4].into()),
        4
    );

    let p4 = vec![10, 20, 30, 40];
    let t4 = vec![10, 20, 30, 40];
    assert_eq!(compute_bit_parallel_distance(p4.into(), t4.into()), 2);

    let p100: Vec<u32> = (0..100).collect();
    let mut t100 = p100.clone();
    t100[50] = 999;
    assert_eq!(compute_bit_parallel_distance(p100.into(), t100.into()), 3);

    let p140: Vec<u32> = (0..140).collect();
    let mut t140 = p140.clone();
    t140[70] = 999;
    assert_eq!(
        compute_bit_parallel_distance(p140.clone().into(), p140.clone().into()),
        0
    );
    assert_eq!(compute_bit_parallel_distance(p140.into(), t140.into()), 2);
}

#[test]
fn dependency_graph_detects_cycles_sccs_and_self_loops() {
    let empty = analyze_dependency_graph(Vec::new());
    assert!(empty.is_acyclic);
    assert!(empty.cycles.is_empty());
    assert!(empty.strongly_connected_components.is_empty());
    assert!(empty.topological_order.is_empty());

    let edges = vec![
        vec!["a".to_string(), "b".to_string()],
        vec!["b".to_string(), "a".to_string()],
        vec!["c".to_string(), "c".to_string()],
    ];
    let analysis = analyze_dependency_graph(edges);
    assert!(!analysis.is_acyclic);
    assert_eq!(analysis.cycles.len(), 2);
    assert_eq!(analysis.strongly_connected_components.len(), 2);
}

#[test]
fn dependency_graph_reports_acyclic_topological_order_and_sccs() {
    let edges = vec![
        vec!["a".to_string(), "b".to_string()],
        vec!["b".to_string(), "c".to_string()],
    ];
    let analysis = analyze_dependency_graph(edges);
    assert!(analysis.is_acyclic);
    assert!(analysis.cycles.is_empty());
    assert_eq!(analysis.strongly_connected_components.len(), 3);
    assert_eq!(
        analysis.topological_order,
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
}

#[test]
fn dominator_tree_resolves_diamond_loop_and_unreachable_nodes() {
    let nodes: Vec<String> = ["a", "b", "c", "d", "dead"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let edges = vec![
        vec!["a".to_string(), "b".to_string()],
        vec!["a".to_string(), "c".to_string()],
        vec!["b".to_string(), "d".to_string()],
        vec!["c".to_string(), "d".to_string()],
    ];
    let tree = compute_dominator_tree("a".to_string(), nodes, edges);
    assert_eq!(tree.entry, "a");
    assert_eq!(tree.idom.get("d").map(String::as_str), Some("a"));
    assert_eq!(
        tree.dominance_frontiers.get("b"),
        Some(&vec!["d".to_string()])
    );
    assert!(!tree.reachable_nodes.iter().any(|n| n == "dead"));

    let loop_edges = vec![
        vec!["entry".to_string(), "hdr".to_string()],
        vec!["hdr".to_string(), "body".to_string()],
        vec!["body".to_string(), "hdr".to_string()],
        vec!["body".to_string(), "exit".to_string()],
    ];
    let loop_tree = compute_dominator_tree("entry".to_string(), Vec::new(), loop_edges);
    assert_eq!(loop_tree.loop_headers, vec!["hdr".to_string()]);
    assert_eq!(
        loop_tree.back_edges,
        vec![vec!["body".to_string(), "hdr".to_string()]]
    );
}

#[test]
fn dataflow_solves_forward_gen_kill_and_backward_paths() {
    let nodes = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    let edges = vec![
        vec!["a".to_string(), "b".to_string()],
        vec!["b".to_string(), "c".to_string()],
    ];
    let mut gen = HashMap::new();
    gen.insert("a".to_string(), vec!["seed".to_string()]);
    gen.insert("b".to_string(), vec!["next".to_string()]);
    let mut kill = HashMap::new();
    kill.insert("b".to_string(), vec!["seed".to_string()]);

    let fwd = solve_dataflow(
        "a".to_string(),
        nodes.clone(),
        edges.clone(),
        None,
        Some(gen),
        Some(kill),
    );
    assert!(fwd.iterations >= 2);
    assert_eq!(fwd.in_sets.get("a"), Some(&Vec::new()));
    assert_eq!(fwd.out_sets.get("c"), Some(&vec!["next".to_string()]));

    let mut back_gen = HashMap::new();
    back_gen.insert("c".to_string(), vec!["live".to_string()]);
    let bwd = solve_dataflow(
        "a".to_string(),
        nodes,
        edges,
        Some(false),
        Some(back_gen),
        None,
    );
    assert_eq!(bwd.in_sets.get("a"), Some(&vec!["live".to_string()]));
}

#[test]
fn warshall_transitive_closure_computes_reachability_and_guards_bounds() {
    // 3x3 matrix: 0 -> 1, 1 -> 2 => 0 reaches 2
    let matrix = vec![
        1u8, 1, 0, //
        0, 1, 1, //
        0, 0, 1, //
    ];
    let closed = compute_warshall_transitive_closure(matrix.into(), 3);
    assert_eq!(closed.as_ref(), &[1, 1, 1, 0, 1, 1, 0, 0, 1]);

    // Undersized buffer and zero-size input must remain safe no-ops
    let short = vec![0u8, 1];
    let short_out = compute_warshall_transitive_closure(short.into(), 3);
    assert_eq!(short_out.as_ref(), &[0, 1]);

    let zero_out = compute_warshall_transitive_closure(vec![1u8].into(), 0);
    assert_eq!(zero_out.as_ref(), &[1]);
}

#[test]
fn fast_pattern_match_covers_single_multi_prefilter_and_dense_paths() {
    let source = "const alpha = 1;\nconst beta = alpha + 2;";
    let matches = fast_pattern_match(
        source.to_string(),
        vec!["alpha".to_string(), "beta".to_string()],
    );
    assert_eq!(matches.len(), 3);
    assert_eq!(matches[0].pattern, "alpha");
    assert_eq!(matches[0].line, 1);
    assert_eq!(matches[0].column, 7);
    assert_eq!(matches[1].pattern, "beta");
    assert_eq!(matches[1].line, 2);
    assert_eq!(matches[1].column, 7);
    assert_eq!(matches[2].pattern, "alpha");
    assert_eq!(matches[2].line, 2);
    assert_eq!(matches[2].column, 14);
    assert_eq!(matches[2].match_text, "alpha");

    // >= 512 bytes prefilter path with >1 pattern where only one hits
    let padded = format!("{}target_token{}", "x".repeat(300), "y".repeat(300));
    let prefiltered = fast_pattern_match(
        padded,
        vec!["target_token".to_string(), "absent_token".to_string()],
    );
    assert_eq!(prefiltered.len(), 1);
    assert_eq!(prefiltered[0].column, 301);

    // > 64 patterns dense path
    let dense_patterns: Vec<String> = (0..70).map(|i| format!("pat_{i:03}")).collect();
    let dense_hits = fast_pattern_match("let v = pat_000 + pat_069;".to_string(), dense_patterns);
    assert_eq!(dense_hits.len(), 2);
    assert_eq!(dense_hits[0].pattern, "pat_000");
    assert_eq!(dense_hits[1].pattern, "pat_069");
}

#[test]
fn has_any_pattern_agrees_with_record_scan_and_boundary_cases() {
    let source = "const alpha = 1;\nlet beta = 2;\n";
    for pattern in ["alpha", "beta", "const", "missing", "alpha = 1"] {
        let records = fast_pattern_match(source.to_string(), vec![pattern.to_string()]);
        let presence = has_any_pattern(source.to_string(), vec![pattern.to_string()]);
        assert_eq!(presence, !records.is_empty());
    }

    assert!(!has_any_pattern(String::new(), vec!["a".to_string()]));
    assert!(!has_any_pattern("abc".to_string(), Vec::new()));
    assert!(!has_any_pattern("abc".to_string(), vec![String::new()]));
    assert!(has_any_pattern(
        "aaaaab".to_string(),
        vec!["ab".to_string()]
    ));
    assert!(!has_any_pattern(
        "value = compute(x);".to_string(),
        vec!["zzz".to_string(), "yyy".to_string()]
    ));
}
