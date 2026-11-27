//! Module: fg-gate — Oxc TS/JS Expert Unit Tests
//! File Path: crates/fg-gate/src/audit_engine/oxc_ts_experts/unit_tests.rs
//! Architecture Role: Validates TS/JS security, complexity, nesting, modern syntax, and top-level
//!   test directory exemption rules over Oxc AST snapshots.

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn oxc_detects_eval_var_any_and_empty_catch() {
        let ev = concat!("ev", "al(\"1+1\")");
        let code = format!(
            "export function runUnsafe(x: any) {{\n  var y = {ev};\n  try {{\n    return y + x;\n  }} catch (err) {{}}\n}}\n"
        );
        let slice = SnapshotFileSlice {
            rel_path: "src/unsafe_sample.ts",
            content: code.as_bytes(),
        };
        let analysis = analyze_typescript_ast(&slice).expect("oxc analyze");
        assert_eq!(analysis.exported_symbols, 1);
        assert!(analysis.findings.iter().any(|f| f.rule_id == "SEC-VUL-001"));
        assert!(analysis.findings.iter().any(|f| f.rule_id == "TSM-ANY-001"));
        assert!(analysis.findings.iter().any(|f| f.rule_id == "TSM-VAR-001"));
        assert!(analysis.findings.iter().any(|f| f.rule_id == "ERR-FLT-001"));
        assert!(analysis.findings.iter().any(|f| f.rule_id == "CMT-DOC-001"));
    }

    #[test]
    fn oxc_detects_deep_nesting_and_high_complexity() {
        let code = concat!(
            "/** Sample doc */\n",
            "export function deepBranch(a: boolean, b: boolean, c: boolean, d: boolean, e: boolean) {\n",
            "  if (a) { if (b) { if (c) { if (d) { if (e) { return 1; } } } } }\n",
            "  return 0;\n}\n"
        );
        let slice = SnapshotFileSlice {
            rel_path: "src/nested.ts",
            content: code.as_bytes(),
        };
        let analysis = analyze_typescript_ast(&slice).expect("oxc analyze");
        assert!(analysis.max_nesting_depth >= 5);
        assert!(analysis
            .findings
            .iter()
            .any(|f| f.rule_id == "CPX-NEST-001"));
        assert!(analysis
            .findings
            .iter()
            .any(|f| f.rule_id == "SIM-ARGS-001"));
    }

    #[test]
    fn oxc_exempts_top_level_tests_dir_from_any_and_jsdoc_noise() {
        let code = b"export function helper(payload: any) {\n  return payload;\n}\n";
        let slice = SnapshotFileSlice {
            rel_path: "tests/foo.ts",
            content: code,
        };
        let analysis = analyze_typescript_ast(&slice).expect("oxc test path");
        assert!(!analysis.findings.iter().any(|f| f.rule_id == "TSM-ANY-001"));
        assert!(!analysis.findings.iter().any(|f| f.rule_id == "CMT-DOC-001"));
    }

    #[test]
    fn oxc_exempts_test_fixtures_from_sec_vul_001_while_enforcing_prod_new_function() {
        let ev = concat!("ev", "al(\"1+1\")");
        let fixture_code = format!(
            "export function fixtureSample(x: any) {{\n  const a = {ev};\n  return new Function('return ' + x) + a;\n}}\n"
        );
        let fixture_slice = SnapshotFileSlice {
            rel_path: "tests/fixtures/parity-mixed/unsafe-sample.ts",
            content: fixture_code.as_bytes(),
        };
        let fixture_analysis = analyze_typescript_ast(&fixture_slice).expect("fixture audit");
        assert!(
            !fixture_analysis
                .findings
                .iter()
                .any(|f| f.rule_id == "SEC-VUL-001"),
            "test fixture must be exempt from SEC-VUL-001"
        );

        let prod_slice = SnapshotFileSlice {
            rel_path: "src/dynamic_fn.ts",
            content: b"/** doc */\nexport const fnRef = new Function('return 1');\n",
        };
        let prod_analysis = analyze_typescript_ast(&prod_slice).expect("prod audit");
        assert!(prod_analysis
            .findings
            .iter()
            .any(|f| f.rule_id == "SEC-VUL-001"));
    }

    #[test]
    fn oxc_accepts_js_dialects_and_catches_member_exec_and_reexport_cycles() {
        for ok_path in [
            "src/a.js",
            "src/a.jsx",
            "src/a.mjs",
            "src/a.cjs",
            "src/a.mts",
            "src/a.cts",
        ] {
            let slice = SnapshotFileSlice {
                rel_path: ok_path,
                content: b"/** doc */\nexport const ok = 1;\n",
            };
            assert!(
                analyze_typescript_ast(&slice).is_ok(),
                "{ok_path} must succeed"
            );
        }
        let unsupported = SnapshotFileSlice {
            rel_path: "src/a.py",
            content: b"x = 1\n",
        };
        assert!(analyze_typescript_ast(&unsupported).is_err());

        let js_exec = SnapshotFileSlice {
            rel_path: "src/run.js",
            content: b"export * from './dep';\nchild_process.execSync('echo hi');\n",
        };
        let analyzed = analyze_typescript_ast(&js_exec).expect("js exec");
        assert!(analyzed.findings.iter().any(|f| f.rule_id == "SEC-VUL-002"));
        assert!(analyzed.internal_imports.iter().any(|p| p == "./dep"));

        let dep_imports = vec!["./run".to_string()];
        let cyc = analyze_ts_dependency_cycles(&[
            ("src/run.js", &analyzed.internal_imports),
            ("src/dep.js", &dep_imports),
        ])
        .expect("reexport cycle");
        assert_eq!(cyc.len(), 1);
    }

    #[test]
    fn oxc_cycle_detector_handles_acyclic_multi_cycle_and_self_loop() {
        let a_imports = vec!["./b".to_string()];
        let b_imports = vec!["./c".to_string()];
        let c_empty = Vec::new();
        let acyclic = analyze_ts_dependency_cycles(&[
            ("src/a.ts", &a_imports),
            ("src/b.ts", &b_imports),
            ("src/c.ts", &c_empty),
        ])
        .expect("acyclic check");
        assert!(acyclic.is_empty());

        let c_back = vec!["./a".to_string()];
        let cyclic = analyze_ts_dependency_cycles(&[
            ("src/a.ts", &a_imports),
            ("src/b.ts", &b_imports),
            ("src/c.ts", &c_back),
        ])
        .expect("multi-node cycle");
        assert_eq!(cyclic.len(), 1);
        assert_eq!(cyclic[0].rule_id, "import-cycle");
        assert!(cyclic[0].message.contains("src/a.ts"));

        let self_imports = vec!["./self".to_string()];
        let self_cycle = analyze_ts_dependency_cycles(&[("src/self.ts", &self_imports)])
            .expect("self loop cycle");
        assert_eq!(self_cycle.len(), 1);
        assert_eq!(self_cycle[0].file, "src/self.ts");
    }

    #[test]
    fn oxc_detects_arrow_and_function_trampoline_chains() {
        let code = concat!(
            "const hopA = (x: number) => hopB(x);\n",
            "function hopB(x: number) {\n  return realCompute(x);\n}\n",
            "function realCompute(x: number) {\n  if (x > 0) { return x * 2; }\n  return 0;\n}\n",
        );
        let slice = SnapshotFileSlice {
            rel_path: "src/tramp.ts",
            content: code.as_bytes(),
        };
        let analysis = analyze_typescript_ast(&slice).expect("ts trampoline");
        assert_eq!(analysis.max_trampoline_chain_depth, 2);
        assert_eq!(analysis.trivial_forwarders, 2);
        assert_eq!(analysis.trampoline_lines, 4);
        assert!(analysis
            .findings
            .iter()
            .any(|f| f.rule_id == "HYG-WRAP-002"));
        assert!(analysis.findings.iter().any(|f| f.rule_id == "GOV-GAM-001"));
    }

    #[test]
    fn oxc_syntax_error_fails_closed_and_multibyte_utf8_jsdoc_is_safe() {
        let bad = SnapshotFileSlice {
            rel_path: "src/bad_syntax.ts",
            content: b"/** doc */\nexport function broken( {\n",
        };
        let bad_res = analyze_typescript_ast(&bad).expect("syntax failure yields Error findings");
        assert!(
            bad_res.findings.iter().any(|f| {
                f.rule_id == "FGT-VRF-001"
                    && f.severity == crate::audit_engine::rule_registry::AuditSeverity::Error
            }),
            "expected FGT-VRF-001 Error on syntax error, got: {:?}",
            bad_res.findings
        );

        let utf8 = SnapshotFileSlice {
            rel_path: "src/utf8_doc.ts",
            content: "/** 中文文档注释 🚀 */\nexport function greet(x: number): number {\n  return x + 1;\n}\n"
                .as_bytes(),
        };
        let utf8_res = analyze_typescript_ast(&utf8).expect("multibyte UTF-8 JSDoc must not panic");
        assert!(
            !utf8_res
                .findings
                .iter()
                .any(|f| f.rule_id == "FGT-VRF-001" || f.rule_id == "CMT-DOC-001"),
            "unexpected error/doc finding on UTF-8 JSDoc: {:?}",
            utf8_res.findings
        );
    }
}
