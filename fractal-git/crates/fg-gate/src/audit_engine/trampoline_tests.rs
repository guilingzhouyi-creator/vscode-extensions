use super::*;

fn make_cand(
    fn_name: &str,
    callee_name: &str,
    line: usize,
    line_span: usize,
    is_public: bool,
    is_trait_or_adapter: bool,
) -> TrampolineCandidate {
    TrampolineCandidate {
        fn_name: fn_name.to_owned(),
        callee_name: callee_name.to_owned(),
        line,
        line_span,
        is_public,
        is_trait_or_adapter,
    }
}

#[test]
fn exempts_rust_trait_impls_and_single_hop_pub_facade_delegates() {
    let candidates = [
        make_cand("fmt", "self.inner.fmt", 10, 3, false, true),
        make_cand("default", "Self::new", 14, 3, false, true),
        make_cand("execute", "crate::engine::execute", 18, 3, true, true),
        make_cand("parse", "self.inner.parse", 22, 3, true, true),
    ];
    let mut findings = Vec::new();
    let summary = analyze_trampolines(
        "crates/fg-gate/src/facade.rs",
        &candidates,
        80,
        &mut findings,
    )
    .expect("trampoline analysis");
    assert_eq!(summary.trampoline_count, 0);
    assert_eq!(summary.trampoline_lines, 0);
    assert_eq!(summary.max_chain_depth, 0);
    assert!(findings.is_empty());
}

#[test]
fn detects_multi_hop_chain_and_emits_hyg_wrap_002_and_gov_gam_001() {
    let candidates = [
        make_cand("entry", "hop_one", 1, 3, true, false),
        make_cand("hop_one", "self.inner.real_work", 5, 3, false, false),
    ];
    let mut findings = Vec::new();
    let summary = analyze_trampolines(
        "crates/fg-demo/src/chain.rs",
        &candidates,
        40,
        &mut findings,
    )
    .expect("chain analysis");
    assert_eq!(summary.max_chain_depth, 2);
    assert_eq!(summary.trampoline_count, 2);
    assert_eq!(summary.trampoline_lines, 6);
    assert!(findings
        .iter()
        .any(|f| f.rule_id == "HYG-WRAP-002" && f.severity == AuditSeverity::Error));
    assert!(findings
        .iter()
        .any(|f| f.rule_id == "GOV-GAM-001" && f.severity == AuditSeverity::Error));
}

#[test]
fn escalates_isolated_wrappers_by_count_or_density_ratio() {
    let two_dense = [
        make_cand("w1", "real_a", 1, 3, false, false),
        make_cand("w2", "real_b", 5, 3, false, false),
    ];
    let mut dense_findings = Vec::new();
    let dense = analyze_trampolines("src/dense.rs", &two_dense, 20, &mut dense_findings)
        .expect("dense wrappers");
    assert_eq!(dense.trampoline_count, 2);
    assert_eq!(dense.trampoline_lines, 6);
    assert!(dense_findings
        .iter()
        .all(|f| f.severity == AuditSeverity::Error));
    assert!(dense_findings.iter().any(|f| f.rule_id == "GOV-GAM-001"));

    let one_sparse = [make_cand("w1", "real_a", 1, 3, false, false)];
    let mut sparse_findings = Vec::new();
    let sparse = analyze_trampolines("src/sparse.rs", &one_sparse, 100, &mut sparse_findings)
        .expect("sparse wrapper");
    assert_eq!(sparse.trampoline_count, 1);
    assert_eq!(sparse_findings.len(), 1);
    assert_eq!(sparse_findings[0].rule_id, "HYG-WRAP-001");
    assert_eq!(sparse_findings[0].severity, AuditSeverity::Warning);
}
