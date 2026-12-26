//! Additional N-API operator unit tests for `auto-refactor-core`.
//!
//! Covers `ops-pattern` (secrets, bumpy road, batch triggers, braces),
//! `ops-clone` (duplicates, clone blocks, MinHash, LSH, SimHash, trigram, temporal coupling),
//! and `ops-math` (Shannon entropy, Welford moments, Popoviciu dispersion).

use super::*;

#[test]
fn scan_secrets_native_detects_credentials_and_high_entropy_tokens() {
    let ghp = concat!("const t = \"", "ghp_", "1234567890abcdefghij1234\";\n");
    let aws = concat!("const k = \"", "AKIA", "IOSFODNN7EXAMPLE\";\n");
    let key_hdr = concat!("-----BEGIN ", "PRIVATE KEY-----\n");
    let combined = format!("{ghp}{aws}{key_hdr}");

    let default_findings = scan_secrets_native(combined, None);
    assert_eq!(default_findings.len(), 3);
    assert_eq!(default_findings[0].kind, "github-token");
    assert_eq!(default_findings[1].kind, "aws-access-key");
    assert_eq!(default_findings[2].kind, "private-key");

    let entropy_src = "const secret = \"4fA9zB8xK2qL1wP0mN7vR5tY3uI6o\";\n";
    let ent_findings = scan_secrets_native(
        entropy_src.to_string(),
        Some(NativeSecretScanOptions {
            scan_entropy: Some(true),
            min_entropy_len: Some(20),
            entropy_threshold: Some(4.0),
            max_findings: Some(1),
        }),
    );
    assert_eq!(ent_findings.len(), 1);
    assert_eq!(ent_findings[0].rule, "high-entropy-token");
    assert!(ent_findings[0].entropy >= 4.0);
}

#[test]
fn bumpy_road_distinguishes_spiky_flat_and_out_of_bounds_spans() {
    let mut spiky = Vec::new();
    for i in 0..25 {
        if i % 2 == 0 {
            spiky.push("    let x = 1;".to_string());
        } else {
            spiky.push("            let deeply = nested();".to_string());
        }
    }
    let res = evaluate_bumpy_road(spiky.clone(), 1, 25);
    assert!(res.is_bumpy);
    assert!(res.spikes_count >= 10);
    assert!(res.bumpy_score >= 12.0);

    let flat = vec!["    let steady = 1;".to_string(); 25];
    let flat_res = evaluate_bumpy_road(flat, 1, 25);
    assert!(!flat_res.is_bumpy);
    assert_eq!(flat_res.bumpy_score, 0.0);

    let invalid = evaluate_bumpy_road(spiky, 0, 25);
    assert!(!invalid.is_bumpy);
    assert_eq!(invalid.spikes_count, 0);
}

#[test]
fn batch_probe_triggers_handles_matches_empty_groups_and_empty_content() {
    let content = "const secret = 'xyz';\nfor (let i = 0; i < 10; i++) {}";
    let groups = vec![
        vec!["for".to_string()],
        vec!["secret".to_string()],
        vec!["class".to_string()],
        Vec::new(),
        vec![String::new()],
    ];
    assert_eq!(
        batch_probe_triggers(content.to_string(), groups),
        vec![true, true, false, true, true]
    );
    assert_eq!(
        batch_probe_triggers(String::new(), vec![Vec::new(), vec!["a".to_string()]]),
        vec![true, false]
    );
}

#[test]
fn brace_balance_counts_opens_closes_and_delta() {
    let balanced = count_braces_detailed("function test() { return {}; }".to_string());
    assert_eq!(balanced.opens, 2);
    assert_eq!(balanced.closes, 2);
    assert_eq!(balanced.delta, 0);

    let unclosed = count_braces_detailed("if (a) { { b }".to_string());
    assert_eq!(unclosed.opens, 2);
    assert_eq!(unclosed.closes, 1);
    assert_eq!(unclosed.delta, 1);

    let empty = count_braces_detailed("const x = 1;".to_string());
    assert_eq!(empty.opens, 0);
    assert_eq!(empty.closes, 0);
    assert_eq!(empty.delta, 0);
}

#[test]
fn duplicate_lines_and_clone_blocks_detect_repetitions() {
    assert_eq!(count_duplicate_lines(String::new()), 0);
    assert_eq!(count_duplicate_lines("   \n\t\n".to_string()), 0);
    assert_eq!(
        count_duplicate_lines("const a = 1;\r\nconst b = 2;\r\nconst a = 1;\r\n".to_string()),
        1
    );

    let mut lines = Vec::new();
    for i in 0..4 {
        lines.push(format!("    step_{i}();"));
    }
    lines.push("    // separator comment ignored".to_string());
    lines.push("    {".to_string());
    lines.push("    divider();".to_string());
    for i in 0..4 {
        lines.push(format!("    step_{i}();"));
    }
    let blocks = detect_clone_blocks(lines.join("\n"), 4);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].original_line, 1);
    assert_eq!(blocks[0].start_line, 8);
    assert_eq!(blocks[0].line_span, 4);

    assert!(detect_clone_blocks("a();\nb();".to_string(), 0).is_empty());
}

#[test]
fn minhash_and_clone_pairs_verify_signatures_and_thresholds() {
    let code_a = "fn alpha() {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n}\n";
    let code_b = "fn alpha() {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n}\n";
    let code_c = "fn beta() {\n    let msg = \"different\";\n    println!(\"{msg}\");\n}\n";

    let sig_a = compute_minhash(code_a.to_string(), None);
    let sig_b = compute_minhash(code_b.to_string(), Some(64));
    let sig_c = compute_minhash(code_c.to_string(), Some(64));
    assert_eq!(sig_a.len(), 64);
    assert_eq!(sig_a, sig_b);
    assert_eq!(compute_minhash(code_a.to_string(), Some(32)).len(), 32);

    let pairs = find_clone_pairs(vec![sig_a, sig_b, sig_c], 0.8);
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].file_a, 0);
    assert_eq!(pairs[0].file_b, 1);
    assert!((pairs[0].similarity - 1.0).abs() < 1e-6);

    assert!(find_clone_pairs(Vec::new(), 0.5).is_empty());
}

#[test]
fn simhash64_hamming_and_trigram_cosine_match_contract() {
    assert_eq!(compute_simhash_64(Vec::new()), "0000000000000000");

    let tokens_a: Vec<String> = [
        "function", "add", "(", "a", ")", "{", "return", "a", ";", "}",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let tokens_b: Vec<String> = [
        "function", "sum", "(", "a", ")", "{", "return", "a", ";", "}",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let ha = compute_simhash_64(tokens_a.clone());
    let hb = compute_simhash_64(tokens_b.clone());
    assert_eq!(ha.len(), 16);
    assert_eq!(
        calculate_simhash_hamming_similarity(ha.clone(), ha.clone()),
        1.0
    );
    let sim = calculate_simhash_hamming_similarity(ha, hb);
    assert!((0.8..=1.0).contains(&sim));

    assert_eq!(
        calculate_trigram_cosine_similarity(tokens_a.clone(), tokens_a.clone()),
        1.0
    );
    let cos = calculate_trigram_cosine_similarity(tokens_a, tokens_b);
    assert!(cos > 0.0 && cos < 1.0);
    assert_eq!(
        calculate_trigram_cosine_similarity(vec!["a".to_string()], vec!["a".to_string()]),
        0.0
    );
}

#[test]
fn temporal_coupling_deduplicates_changesets_and_filters_by_thresholds() {
    assert!(compute_temporal_coupling(Vec::new(), 1, 0.0).is_empty());

    let changesets = vec![vec![10, 10, 20], vec![10, 20, 30], vec![20, 30], vec![40]];
    let pairs = compute_temporal_coupling(changesets, 2, 0.5);
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0].file_a, 10);
    assert_eq!(pairs[0].file_b, 20);
    assert_eq!(pairs[0].shared_commits, 2);
    assert_eq!(pairs[0].commits_a, 2);
    assert_eq!(pairs[0].commits_b, 3);
    assert!((pairs[0].jaccard_similarity - 0.6667).abs() < 1e-4);

    assert_eq!(pairs[1].file_a, 20);
    assert_eq!(pairs[1].file_b, 30);
    assert_eq!(pairs[1].shared_commits, 2);
}

#[test]
fn shannon_entropy_statistical_moments_and_popoviciu_penalty_match_contract() {
    assert_eq!(compute_shannon_entropy(String::new()), 0.0);
    assert_eq!(compute_shannon_entropy("aaaaaaaa".to_string()), 0.0);
    assert_eq!(compute_shannon_entropy("abcdefgh".to_string()), 3.0);
    assert_eq!(compute_shannon_entropy("你好你好".to_string()), 1.0);

    let empty_moments = compute_statistical_moments(Vec::new());
    assert_eq!(empty_moments.count, 0);
    assert_eq!(empty_moments.mean, 0.0);

    let res = compute_statistical_moments(vec![10.0, 20.0, f64::NAN, 30.0, 40.0, 50.0]);
    assert_eq!(res.count, 5);
    assert_eq!(res.mean, 30.0);
    assert_eq!(res.variance, 200.0);
    assert!((res.standard_deviation - 14.1421).abs() < 1e-3);

    assert_eq!(calculate_popoviciu_dispersion_penalty(0.0, None, None), 1.0);
    assert_eq!(
        calculate_popoviciu_dispersion_penalty(25.0, None, None),
        0.75
    );
    assert_eq!(
        calculate_popoviciu_dispersion_penalty(50.0, None, None),
        0.5
    );
    assert_eq!(
        calculate_popoviciu_dispersion_penalty(20.0, Some(10.0), Some(1.0)),
        0.0
    );
    assert_eq!(
        calculate_popoviciu_dispersion_penalty(10.0, Some(0.0), None),
        1.0
    );
}

#[test]
fn scan_builtin_preflight_fuses_line_stats_and_trigger_bits() {
    let empty = scan_builtin_preflight(String::new());
    assert_eq!(empty.lines, 1);
    assert_eq!(empty.non_blank_lines, 0);
    assert_eq!(empty.trigger_bits, 0);

    let sample = concat!(
        "// token check\r\n",
        "   \r\n",
        "async function run(db) {\r\n",
        "  if (FEATURE_FLAGS.beta) {\r\n",
        "    vscode.window.showInformationMessage('hi');\r\n",
        "    return JSON.parse('<div/>');\r\n",
        "  }\r\n",
        "}\r\n",
    );
    let summary = scan_builtin_preflight(sample.to_string());
    assert_eq!(summary.lines, 9);
    assert_eq!(summary.non_blank_lines, 7);
    let expected_bits = ops_pattern::PREFLIGHT_BIT_SECRETS
        | ops_pattern::PREFLIGHT_BIT_COMMENTS
        | ops_pattern::PREFLIGHT_BIT_COMPLEXITY
        | ops_pattern::PREFLIGHT_BIT_CONCURRENCY
        | ops_pattern::PREFLIGHT_BIT_FRONTEND
        | ops_pattern::PREFLIGHT_BIT_VSCODE
        | ops_pattern::PREFLIGHT_BIT_CLIENT_EXPOSURE
        | ops_pattern::PREFLIGHT_BIT_DATA_ARCHITECTURE;
    assert_eq!(summary.trigger_bits, expected_bits);
}
