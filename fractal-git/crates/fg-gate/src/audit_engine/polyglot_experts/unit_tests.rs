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

    #[test]
    fn go_python_and_gdscript_experts_detect_rules_and_trampoline_chains() {
        let go_code = concat!(
            "package svc\n",
            "import \"io/ioutil\"\n",
            "func stepA(x int) int {\n  return stepB(x)\n}\n",
            "func stepB(x int) int {\n  return realWork(x)\n}\n",
            "func realWork(x int) int {\n",
            "  var _ interface{} = ioutil.Discard\n",
            "  _ = context.TODO()\n",
            "  _ = doWork(x)\n",
            "  return x\n",
            "}\n",
        );
        let go_slice = SnapshotFileSlice {
            rel_path: "pkg/svc/handler.go",
            content: go_code.as_bytes(),
        };
        let go_res = analyze_polyglot_slice(&go_slice, SourceLanguage::Go).expect("go audit");
        assert!(go_res.findings.iter().any(|f| f.rule_id == "GOM-ERR-001"));
        assert!(go_res.findings.iter().any(|f| f.rule_id == "GOM-CTX-001"));
        assert!(go_res.findings.iter().any(|f| f.rule_id == "GOM-STYLE-001"));
        assert!(go_res.findings.iter().any(|f| f.rule_id == "HYG-WRAP-002"));
        assert_eq!(go_res.max_trampoline_chain_depth, 2);
        assert_eq!(go_res.trampoline_lines, 6);

        let py_chain = concat!(
            "from .dep import helper\n",
            "def first(x):\n    return second(x)\n",
            "def second(x):\n    return helper(x)\n",
        );
        let py_slice = SnapshotFileSlice {
            rel_path: "pkg/chain.py",
            content: py_chain.as_bytes(),
        };
        let py_res = analyze_polyglot_slice(&py_slice, SourceLanguage::Python).expect("py chain");
        assert_eq!(py_res.internal_imports, vec![".dep"]);
        assert_eq!(py_res.max_trampoline_chain_depth, 2);
        assert!(py_res.findings.iter().any(|f| f.rule_id == "HYG-WRAP-002"));

        let gd_chain = concat!(
            "func a(x) -> int:\n    return b(x)\n",
            "func b(x) -> int:\n    return c(x)\n",
        );
        let gd_slice = SnapshotFileSlice {
            rel_path: "scripts/player.gd",
            content: gd_chain.as_bytes(),
        };
        let gd_res = analyze_polyglot_slice(&gd_slice, SourceLanguage::GdScript).expect("gd chain");
        assert_eq!(gd_res.max_trampoline_chain_depth, 2);
        assert!(gd_res.findings.iter().any(|f| f.rule_id == "HYG-WRAP-002"));
    }

    #[cfg(feature = "ast-gate")]
    #[test]
    fn rust_exempts_trait_impl_and_single_hop_pub_facade_while_catching_chains() {
        let facade = concat!(
            "/// Trait\n",
            "pub trait Worker {\n    fn run(&self, x: i32) -> i32;\n}\n",
            "/// Holder\n",
            "pub struct Facade { inner: Inner }\n",
            "struct Inner;\n",
            "impl Inner { fn run(&self, x: i32) -> i32 { if x > 0 { x } else { 0 } } }\n",
            "impl Worker for Facade {\n    fn run(&self, x: i32) -> i32 { self.inner.run(x) }\n}\n",
            "impl Facade {\n",
            "    /// Delegates cleanly\n",
            "    pub fn execute(&self, x: i32) -> i32 { self.inner.run(x) }\n",
            "}\n",
        );
        let facade_slice = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/facade.rs",
            content: facade.as_bytes(),
        };
        let facade_res =
            analyze_polyglot_slice(&facade_slice, SourceLanguage::Rust).expect("facade audit");
        assert_eq!(facade_res.trivial_forwarders, 0);
        assert_eq!(facade_res.trampoline_lines, 0);
        assert!(!facade_res
            .findings
            .iter()
            .any(|f| f.rule_id.starts_with("HYG-WRAP")));

        let value_method_code = concat!(
            "/// Adds safely.\n",
            "pub fn safe_add(left: i64, right: i64) -> i64 {\n    left.saturating_add(right)\n}\n",
            "/// Wraps option.\n",
            "pub fn wrap_opt(val: i32) -> Option<i32> {\n    Some(val)\n}\n",
            "/// Role.\npub enum Role { Agent(i32) }\n",
            "impl Role {\n",
            "    /// Variant ctor.\n",
            "    pub fn agent(ctx: i32) -> Self {\n        Self::Agent(ctx)\n    }\n",
            "    /// Length.\n",
            "    pub const fn digest_length(&self) -> usize { 32 }\n",
            "    /// Alias.\n",
            "    pub const fn digest_len(&self) -> usize { self.digest_length() }\n",
            "    /// From bytes.\n",
            "    pub const fn from_bytes(raw: i32) -> Self { Self::Agent(raw) }\n",
            "    /// Alias ctor.\n",
            "    pub const fn from_sha1(raw: i32) -> Self { Self::from_bytes(raw) }\n",
            "}\n",
        );
        let value_slice = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/math.rs",
            content: value_method_code.as_bytes(),
        };
        let value_res =
            analyze_polyglot_slice(&value_slice, SourceLanguage::Rust).expect("value method audit");
        assert_eq!(value_res.trivial_forwarders, 0);
        assert_eq!(value_res.trampoline_lines, 0);
        assert!(!value_res
            .findings
            .iter()
            .any(|f| f.rule_id.starts_with("HYG-WRAP")));

        let chain = concat!(
            "/// Entry\n",
            "pub fn a(x: i32) -> i32 {\n    b(x)\n}\n",
            "fn b(x: i32) -> i32 {\n    real(x)\n}\n",
            "fn real(x: i32) -> i32 {\n    if x > 0 { x + 1 } else { 0 }\n}\n",
        );
        let chain_slice = SnapshotFileSlice {
            rel_path: "crates/fg-demo/src/chain.rs",
            content: chain.as_bytes(),
        };
        let chain_res =
            analyze_polyglot_slice(&chain_slice, SourceLanguage::Rust).expect("chain audit");
        assert_eq!(chain_res.max_trampoline_chain_depth, 2);
        assert_eq!(chain_res.trampoline_lines, 6);
        assert!(chain_res
            .findings
            .iter()
            .any(|f| f.rule_id == "HYG-WRAP-002"));
        assert!(chain_res
            .findings
            .iter()
            .any(|f| f.rule_id == "GOV-GAM-001"));
    }
}
