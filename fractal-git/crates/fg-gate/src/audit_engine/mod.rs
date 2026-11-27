//! Module: fg-gate — Unified Pure-Rust In-Memory Snapshot Audit Engine
//! File Path: crates/fg-gate/src/audit_engine/mod.rs
//! Architecture Role: Coordinates physical hygiene experts, Oxc AST TypeScript/JavaScript experts,
//!   Rust `syn` AST experts, Python/GDScript/Shell experts, and cross-file dependency cycle graphs
//!   strictly over immutable in-memory `(rel_path, bytes)` slices.
//! Dependencies & Triggers: Orchestrates `rule_registry`, `hygiene_expert`, `oxc_ts_experts`,
//!   and `polyglot_experts`; consumed by `fractal-git` scoring & Taxis daemon async review.
//! Responsibilities: Produce per-file metrics, structural findings, import inventories, and
//!   project-wide cycle findings in a single thread-safe pure-Rust pass.
//! Exit Semantics & Design Rationale: Zero filesystem writes, zero child process spawning (`node`),
//!   100% SSOT rule ID closure (`RCFG-RULE-DRIFT` clean).

pub mod hygiene_expert;
pub mod oxc_ts_experts;
pub mod polyglot_experts;
pub mod rule_registry;
pub mod source_mask;
mod source_mask_lex;
mod source_mask_literals;
mod source_mask_syntax;
pub mod trampoline;
mod trampoline_graph;

use fg_core::error::FractalResult;

pub use hygiene_expert::{inspect_file_hygiene, scan_content_secrets, HygieneMeasurement};
pub use oxc_ts_experts::{
    analyze_dependency_cycles, analyze_ts_dependency_cycles, analyze_typescript_ast,
    group_cross_language_imports, group_ts_imports, scan_ts_tautological_calls, TsAstAnalysis,
};
pub use polyglot_experts::{analyze_polyglot_slice, scan_destructive_taint, PolyglotAstAnalysis};
pub use rule_registry::{
    build_registered_finding, is_test_code_path, is_test_or_fixture_path, record_finding,
    AuditFinding, AuditSeverity, FileAuditOutcome, SnapshotFileSlice, SourceLanguage,
};
pub use source_mask::{mask_source, LineFeatureTape, MaskedSource};
pub use trampoline::{analyze_trampolines, TrampolineAnalysis, TrampolineCandidate};

/// Project-wide snapshot audit output uniting per-file outcomes and cross-file graph defects.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotAuditBundle {
    /// Per-file measurements and local findings sorted identically to input order.
    pub file_outcomes: Vec<FileAuditOutcome>,
    /// Cross-file structural defects (such as TypeScript `import-cycle` SCCs).
    pub cross_file_findings: Vec<AuditFinding>,
}

/// Runs all pure-Rust snapshot experts across an immutable slice of candidate files.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::Gate`] if any rule fails SSOT registry closure.
pub fn audit_snapshot_slices(
    slices: &[SnapshotFileSlice<'_>],
) -> FractalResult<SnapshotAuditBundle> {
    let file_outcomes = if slices.len() >= 4 {
        audit_slices_parallel(slices)?
    } else {
        audit_slices_serial(slices)?
    };

    let import_map = group_ts_imports(&file_outcomes);
    let import_pairs: Vec<(&str, &[String])> = import_map.into_iter().collect();
    let cross_file_findings = analyze_ts_dependency_cycles(&import_pairs)?;

    Ok(SnapshotAuditBundle {
        file_outcomes,
        cross_file_findings,
    })
}

fn audit_slices_serial(slices: &[SnapshotFileSlice<'_>]) -> FractalResult<Vec<FileAuditOutcome>> {
    let mut file_outcomes = Vec::with_capacity(slices.len());
    for slice in slices {
        file_outcomes.push(audit_single_slice(slice)?);
    }
    Ok(file_outcomes)
}

fn audit_slices_parallel(slices: &[SnapshotFileSlice<'_>]) -> FractalResult<Vec<FileAuditOutcome>> {
    let max_threads = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
        .min(slices.len())
        .min(16);
    if max_threads <= 1 {
        return audit_slices_serial(slices);
    }

    let chunk_size = slices.len().div_ceil(max_threads);
    let mut chunk_results: Vec<FractalResult<Vec<FileAuditOutcome>>> =
        Vec::with_capacity(max_threads);
    let mut worker_panicked = false;
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(max_threads);
        for chunk in slices.chunks(chunk_size) {
            handles.push(scope.spawn(move || audit_slices_serial(chunk)));
        }
        for handle in handles {
            match handle.join() {
                Ok(chunk_outcome) => chunk_results.push(chunk_outcome),
                Err(_) => worker_panicked = true,
            }
        }
    });
    if worker_panicked {
        return Err(fg_core::error::FractalError::PolicyViolation(String::from(
            "snapshot audit worker thread panicked",
        )));
    }

    let mut file_outcomes = Vec::with_capacity(slices.len());
    for chunk_res in chunk_results {
        file_outcomes.extend(chunk_res?);
    }
    Ok(file_outcomes)
}

/// Runs all pure-Rust snapshot experts on a single immutable candidate slice without cross-file cycle aggregation.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError`] if auditing or rule registry closure fails.
pub fn audit_single_slice(slice: &SnapshotFileSlice<'_>) -> FractalResult<FileAuditOutcome> {
    let language = SourceLanguage::detect(slice.rel_path);
    let mut findings = Vec::with_capacity(8);
    let source_text = std::str::from_utf8(slice.content).ok();
    let pre_masked = source_text.and_then(|text| {
        let needs_mask = !is_test_or_fixture_path(slice.rel_path)
            || matches!(
                language,
                SourceLanguage::Go
                    | SourceLanguage::Python
                    | SourceLanguage::Shell
                    | SourceLanguage::GdScript
            );
        (needs_mask && !text.is_empty()).then(|| mask_source(text, language))
    });
    let hygiene = hygiene_expert::inspect_file_hygiene_with_masked(
        slice,
        language,
        pre_masked.as_ref(),
        &mut findings,
    )?;

    if !hygiene.valid_utf8 {
        return Ok(FileAuditOutcome {
            file: slice.rel_path.to_owned(),
            language,
            lines: hygiene.lines,
            non_blank_lines: hygiene.non_blank_lines,
            eloc: hygiene.eloc,
            max_nesting_depth: 0,
            exported_symbols: 0,
            function_complexities: Vec::new(),
            internal_imports: Vec::new(),
            external_packages: Vec::new(),
            shannon_entropy: hygiene.shannon_entropy,
            trivial_forwarders: 0,
            trampoline_lines: 0,
            max_trampoline_chain_depth: 0,
            findings,
        });
    }

    match language {
        SourceLanguage::TypeScript => {
            let source = source_text.unwrap_or("");
            let ts =
                oxc_ts_experts::analyze_typescript_ast_with_masked(slice, pre_masked.as_ref())?;
            findings.extend(ts.findings);
            scan_ts_tautological_calls(slice.rel_path, source, &mut findings)?;
            Ok(FileAuditOutcome {
                file: slice.rel_path.to_owned(),
                language,
                lines: hygiene.lines,
                non_blank_lines: hygiene.non_blank_lines,
                eloc: hygiene.eloc.saturating_sub(ts.trampoline_lines),
                max_nesting_depth: ts.max_nesting_depth,
                exported_symbols: ts.exported_symbols,
                function_complexities: ts.function_complexities,
                internal_imports: ts.internal_imports,
                external_packages: ts.external_packages,
                shannon_entropy: hygiene.shannon_entropy,
                trivial_forwarders: ts.trivial_forwarders,
                trampoline_lines: ts.trampoline_lines,
                max_trampoline_chain_depth: ts.max_trampoline_chain_depth,
                findings,
            })
        }
        SourceLanguage::Rust
        | SourceLanguage::Go
        | SourceLanguage::Python
        | SourceLanguage::Shell
        | SourceLanguage::GdScript => {
            let poly = polyglot_experts::analyze_polyglot_slice_with_masked(
                slice,
                language,
                pre_masked.as_ref(),
            )?;
            findings.extend(poly.findings);
            Ok(FileAuditOutcome {
                file: slice.rel_path.to_owned(),
                language,
                lines: hygiene.lines,
                non_blank_lines: hygiene.non_blank_lines,
                eloc: hygiene.eloc.saturating_sub(poly.trampoline_lines),
                max_nesting_depth: poly.max_nesting_depth,
                exported_symbols: poly.exported_symbols,
                function_complexities: poly.function_complexities,
                internal_imports: poly.internal_imports,
                external_packages: poly.external_packages,
                shannon_entropy: hygiene.shannon_entropy,
                trivial_forwarders: poly.trivial_forwarders,
                trampoline_lines: poly.trampoline_lines,
                max_trampoline_chain_depth: poly.max_trampoline_chain_depth,
                findings,
            })
        }
        SourceLanguage::Other => Ok(FileAuditOutcome {
            file: slice.rel_path.to_owned(),
            language,
            lines: hygiene.lines,
            non_blank_lines: hygiene.non_blank_lines,
            eloc: hygiene.eloc,
            max_nesting_depth: 0,
            exported_symbols: 0,
            function_complexities: Vec::new(),
            internal_imports: Vec::new(),
            external_packages: Vec::new(),
            shannon_entropy: hygiene.shannon_entropy,
            trivial_forwarders: 0,
            trampoline_lines: 0,
            max_trampoline_chain_depth: 0,
            findings,
        }),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn snapshot_audit_evaluates_non_ast_languages_without_ast_gate() {
        let slices = [SnapshotFileSlice {
            rel_path: "scripts/sample.py",
            content: b"def add(a, b):\n    return a + b\n",
        }];
        let bundle = audit_snapshot_slices(&slices).expect("python slice audit");
        assert_eq!(bundle.file_outcomes.len(), 1);
        assert_eq!(bundle.file_outcomes[0].language, SourceLanguage::Python);
        assert_eq!(bundle.file_outcomes[0].exported_symbols, 1);
    }

    #[cfg(not(feature = "ast-gate"))]
    #[test]
    fn snapshot_audit_fails_closed_for_ts_and_rust_when_ast_gate_disabled() {
        let ts_slice = [SnapshotFileSlice {
            rel_path: "src/app.ts",
            content: b"export const answer = 42;\n",
        }];
        let ts_err = audit_snapshot_slices(&ts_slice).expect_err("ts must fail closed");
        assert!(ts_err.to_string().contains("ast-gate"));

        let rs_slice = [SnapshotFileSlice {
            rel_path: "src/lib.rs",
            content: b"pub fn answer() -> i32 { 42 }\n",
        }];
        let rs_err = audit_snapshot_slices(&rs_slice).expect_err("rust must fail closed");
        assert!(rs_err.to_string().contains("ast-gate"));
    }

    #[cfg(feature = "ast-gate")]
    #[test]
    fn snapshot_audit_subtracts_trampoline_eloc_and_detects_rust_python_cycles() {
        let rust_a = SnapshotFileSlice {
            rel_path: "crates/demo/src/alpha.rs",
            content: concat!(
                "use crate::beta::helper;\n",
                "/// Entry\n",
                "pub fn f(x: i32) -> i32 {\n    g(x)\n}\n",
                "fn g(x: i32) -> i32 {\n    helper(x)\n}\n",
            )
            .as_bytes(),
        };
        let rust_b = SnapshotFileSlice {
            rel_path: "crates/demo/src/beta.rs",
            content: b"use crate::alpha::f;\n/// Helper\npub fn helper(x: i32) -> i32 {\n    if x > 0 { x } else { 0 }\n}\n",
        };
        let py_a = SnapshotFileSlice {
            rel_path: "py/mod_a.py",
            content: b"from .mod_b import b_fn\ndef a_fn(x):\n    return x + 1\n",
        };
        let py_b = SnapshotFileSlice {
            rel_path: "py/mod_b.py",
            content: b"from .mod_a import a_fn\ndef b_fn(x):\n    return x + 2\n",
        };
        let bundle =
            audit_snapshot_slices(&[rust_a, rust_b, py_a, py_b]).expect("cross-lang audit");
        assert_eq!(bundle.file_outcomes[0].trampoline_lines, 6);
        assert_eq!(bundle.file_outcomes[0].eloc, 1);
        assert_eq!(bundle.file_outcomes[0].max_trampoline_chain_depth, 2);
        let cycle_files: Vec<&str> = bundle
            .cross_file_findings
            .iter()
            .filter(|f| f.rule_id == "import-cycle")
            .map(|f| f.file.as_str())
            .collect();
        assert!(cycle_files.iter().any(|p| p.ends_with("alpha.rs")));
        assert!(cycle_files.iter().any(|p| p.ends_with("mod_a.py")));
    }

    #[cfg(feature = "ast-gate")]
    #[test]
    fn audit_engine_has_zero_trampoline_false_positives_on_own_sources() {
        let paths = [
            "crates/fg-gate/src/audit_engine/mod.rs",
            "crates/fg-gate/src/audit_engine/source_mask.rs",
            "crates/fg-gate/src/audit_engine/trampoline.rs",
            "crates/fg-gate/src/audit_engine/hygiene_expert/mod.rs",
            "crates/fg-gate/src/audit_engine/hygiene_expert/clones.rs",
            "crates/fg-gate/src/audit_engine/polyglot_experts/rust_expert.rs",
            "crates/fg-gate/src/audit_engine/polyglot_experts/go_expert.rs",
        ];
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let root_dir = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root");
        let loaded: Vec<(&str, Vec<u8>)> = paths
            .iter()
            .map(|rel| {
                (
                    *rel,
                    std::fs::read(root_dir.join(rel)).expect("read source"),
                )
            })
            .collect();
        let slices: Vec<SnapshotFileSlice<'_>> = loaded
            .iter()
            .map(|(rel, bytes)| SnapshotFileSlice {
                rel_path: rel,
                content: bytes.as_slice(),
            })
            .collect();
        let bundle = audit_snapshot_slices(&slices).expect("self audit");
        for outcome in &bundle.file_outcomes {
            let wrap_hits: Vec<_> = outcome
                .findings
                .iter()
                .filter(|f| f.rule_id.starts_with("HYG-WRAP") || f.rule_id == "GOV-GAM-001")
                .collect();
            assert!(
                wrap_hits.is_empty(),
                "unexpected trampoline/gaming hit on {}: {:?}",
                outcome.file,
                wrap_hits
            );
        }
    }
}
