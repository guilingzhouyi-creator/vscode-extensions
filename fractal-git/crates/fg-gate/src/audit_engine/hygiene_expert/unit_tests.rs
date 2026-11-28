//! Module: fg-gate — Hygiene Expert Unit Tests
//! File Path: crates/fg-gate/src/audit_engine/hygiene_expert/unit_tests.rs
//! Architecture Role: Verifies merge conflict, token leakage, fixture exemption, and EOL rules.

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn detects_conflict_marker_and_secret() {
        let mut findings = Vec::new();
        let src = concat!("const tok = 'sk_", "live_abc123456789xyz';\n<<<<<<< HEAD\n");
        let slice = SnapshotFileSlice {
            rel_path: "src/app.ts",
            content: src.as_bytes(),
        };
        let measurement =
            inspect_file_hygiene(&slice, SourceLanguage::TypeScript, &mut findings).expect("scan");
        assert_eq!(measurement.lines, 2);
        assert!(findings.iter().any(|entry| entry.rule_id == "HC-SECRET"));
        assert!(findings.iter().any(|entry| entry.rule_id == "FGT-GAT-001"));
    }

    #[test]
    fn skips_volume_and_path_checks_on_fixture_while_enforcing_eol() {
        let mut findings = Vec::new();
        let src = concat!("const p = \"/Us", "ers/demo/project\";\r\n");
        let slice = SnapshotFileSlice {
            rel_path: "fixtures/sample.rs",
            content: src.as_bytes(),
        };
        inspect_file_hygiene(&slice, SourceLanguage::Rust, &mut findings).expect("scan fixture");
        assert!(!findings.iter().any(|entry| entry.rule_id == "HC-ABS-PATH"));
        assert!(findings.iter().any(|entry| entry.rule_id == "HYG-EOL-001"));
    }

    #[test]
    fn detects_six_line_duplicate_block_and_skips_test_paths() {
        let block = concat!(
            "    let alpha = compute_step(input_a, 10);\n",
            "    let beta = transform_value(alpha, 20);\n",
            "    let gamma = combine_pair(alpha, beta);\n",
            "    if gamma > threshold_limit {\n",
            "        record_metric(gamma, 42);\n",
            "        emit_signal(alpha, beta, gamma);\n",
            "    }\n",
        );
        let src = format!("fn first() {{\n{block}}}\nfn second() {{\n{block}}}\n");
        let mut prod_findings = Vec::new();
        clones::detect_duplicate_blocks(
            "src/engine.rs",
            &src,
            SourceLanguage::Rust,
            &mut prod_findings,
        )
        .expect("clone scan");
        assert_eq!(prod_findings.len(), 1);
        assert_eq!(prod_findings[0].rule_id, "HYG-CLN-001");
        assert_eq!(prod_findings[0].severity, AuditSeverity::Warning);

        let mut test_findings = Vec::new();
        clones::detect_duplicate_blocks(
            "tests/engine_test.rs",
            &src,
            SourceLanguage::Rust,
            &mut test_findings,
        )
        .expect("test exempt");
        assert!(test_findings.is_empty());
    }

    #[test]
    fn skips_inline_cfg_test_module_clones_in_rust_production_file() {
        let block = concat!(
            "    let alpha = compute_step(input_a, 10);\n",
            "    let beta = transform_value(alpha, 20);\n",
            "    let gamma = combine_pair(alpha, beta);\n",
            "    if gamma > threshold_limit {\n",
            "        record_metric(gamma, 42);\n",
            "        emit_signal(alpha, beta, gamma);\n",
            "    }\n",
        );
        let src = format!(
            "pub fn prod_entry() {{\n{block}}}\n#[cfg(test)]\nmod tests {{\nfn case_a() {{\n{block}}}\nfn case_b() {{\n{block}}}\n}}\n"
        );
        let mut findings = Vec::new();
        clones::detect_duplicate_blocks(
            "src/prod_with_inline_tests.rs",
            &src,
            SourceLanguage::Rust,
            &mut findings,
        )
        .expect("inline test cutoff");
        assert!(
            findings.is_empty(),
            "inline #[cfg(test)] mod tests clones must be ignored, got: {findings:?}"
        );
    }

    #[test]
    fn skips_abs_path_on_lockfile_while_enforcing_secret_and_conflict() {
        let mut findings = Vec::new();
        let lock_src = concat!(
            "resolved = \"fi",
            "le:/",
            "//Us",
            "ers/builder/cache/pkg.tgz\"\n",
            "token = \"sk_",
            "live_abc123456789xyz\"\n",
            "<<<<<<< HEAD\n"
        );
        let slice = SnapshotFileSlice {
            rel_path: "Cargo.lock",
            content: lock_src.as_bytes(),
        };
        inspect_file_hygiene(&slice, SourceLanguage::Other, &mut findings).expect("scan lockfile");
        assert!(!findings.iter().any(|entry| entry.rule_id == "HC-ABS-PATH"));
        assert!(findings.iter().any(|entry| entry.rule_id == "HC-SECRET"));
        assert!(findings.iter().any(|entry| entry.rule_id == "FGT-GAT-001"));
    }
}
