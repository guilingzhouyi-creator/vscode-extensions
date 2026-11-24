//! Module: fg-gate — Polyglot Experts Unit Tests
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/unit_tests.rs
//! Architecture Role: Verifies Rust `syn`, Python, and test-path exemption parity.
//! Dependencies & Triggers: Exercises [`analyze_polyglot_slice`] across multiple languages.
//! Responsibilities: Catch unwrap/panic/safety/eval/open issues and verify `tests/` exemption.
//! Exit Semantics & Design Rationale: Uses `concat!` for sensitive literals to avoid self-scan hits.

#[cfg(test)]
mod tests {
    use crate::audit_engine::rule_registry::SnapshotFileSlice;

    use super::super::*;

    #[cfg(feature = "ast-gate")]
    #[test]
    fn rust_syn_detects_unwrap_panic_and_missing_safety() {
        let unsafe_kw = concat!("un", "safe");
        let unwrap_call = concat!("un", "wrap()");
        let code = format!(
            "pub fn bad(flag: bool) -> i32 {{\n    if flag {{\n        let val = Some(1).{unwrap_call};\n        return val;\n    }}\n    {unsafe_kw} {{\n        let ptr = &1 as *const i32;\n        *ptr\n    }}\n}}\n"
        );
        let slice = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/lib.rs",
            content: code.as_bytes(),
        };
        let report = analyze_polyglot_slice(&slice, SourceLanguage::Rust).expect("rust audit");
        assert_eq!(report.exported_symbols, 1);
        assert!(report
            .findings
            .iter()
            .any(|f| f.rule_id == "RSM-UNWRAP-001"));
        assert!(report.findings.iter().any(|f| f.rule_id == "RSM-SAF-001"));
        assert!(report.findings.iter().any(|f| f.rule_id == "CMT-DOC-001"));
    }

    #[test]
    fn python_and_shell_rules_catch_critical_defects() {
        let py_code = concat!(
            "ev",
            "al('1')\ntry:\n    open('x.txt')\nexcept:\n    pass\n"
        );
        let py_slice = SnapshotFileSlice {
            rel_path: "scripts/bad.py",
            content: py_code.as_bytes(),
        };
        let py = analyze_polyglot_slice(&py_slice, SourceLanguage::Python).expect("py");
        assert!(py.findings.iter().any(|f| f.rule_id == "SEC-VUL-001"));
        assert!(py.findings.iter().any(|f| f.rule_id == "ERR-FLT-001"));
        assert!(py.findings.iter().any(|f| f.rule_id == "PYM-OPEN-001"));
    }

    #[cfg(feature = "ast-gate")]
    #[test]
    fn rust_syn_exempts_top_level_tests_dir_from_unwrap_panic_and_doc_noise() {
        let unwrap_call = concat!("un", "wrap()");
        let panic_macro = concat!("pan", "ic!");
        let code = format!(
            "pub fn sample_helper() -> i32 {{\n    let num = Some(7).{unwrap_call};\n    if num < 0 {{\n        {panic_macro}(\"unexpected\");\n    }}\n    num\n}}\n"
        );
        let slice = SnapshotFileSlice {
            rel_path: "tests/rust/sample_test.rs",
            content: code.as_bytes(),
        };
        let report = analyze_polyglot_slice(&slice, SourceLanguage::Rust).expect("rust test path");
        assert!(!report
            .findings
            .iter()
            .any(|f| f.rule_id == "RSM-UNWRAP-001"));
        assert!(!report.findings.iter().any(|f| f.rule_id == "RSM-PNC-001"));
        assert!(!report.findings.iter().any(|f| f.rule_id == "CMT-DOC-001"));
    }

    #[cfg(not(feature = "ast-gate"))]
    #[test]
    fn slim_build_fails_closed_on_rust_ast_audit() {
        let slice = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/lib.rs",
            content: b"pub fn ok() -> i32 { 1 }\n",
        };
        let err = analyze_polyglot_slice(&slice, SourceLanguage::Rust)
            .expect_err("must fail closed without ast-gate");
        assert!(err.to_string().contains("ast-gate"));
    }

    #[cfg(feature = "ast-gate")]
    #[test]
    fn rust_syn_audits_impl_methods_tracks_second_unsafe_and_fails_closed_on_parse_err() {
        let unsafe_kw = concat!("un", "safe");
        let code = format!(
            "/// Demo\npub struct Demo;\nimpl Demo {{\n    /// Ok\n    pub fn first(&self, a: i32, b: i32, c: i32, d: i32, e: i32) -> i32 {{\n        // SAFETY: guarded\n        let x = {unsafe_kw} {{ a + b + c + d + e }};\n        let y = {unsafe_kw} {{ x + 1 }};\n        y\n    }}\n}}\n"
        );
        let slice = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/demo.rs",
            content: code.as_bytes(),
        };
        let report = analyze_polyglot_slice(&slice, SourceLanguage::Rust).expect("impl audit");
        assert!(report.findings.iter().any(|f| f.rule_id == "SIM-ARGS-001"));
        let unsafe_hits: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule_id == "RSM-SAF-001")
            .collect();
        assert_eq!(
            unsafe_hits.len(),
            1,
            "second unsafe must trigger independently"
        );
        assert!(
            unsafe_hits[0].line > 7,
            "line must match second unsafe block"
        );

        let broken = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/broken.rs",
            content: b"pub fn broken( { \n",
        };
        let broken_report =
            analyze_polyglot_slice(&broken, SourceLanguage::Rust).expect("broken returns finding");
        assert!(broken_report
            .findings
            .iter()
            .any(|f| f.rule_id == "FGT-VRF-001"));
    }
}
