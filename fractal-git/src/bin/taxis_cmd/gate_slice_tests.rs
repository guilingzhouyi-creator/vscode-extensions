//! Module: taxis_cmd::gate_slice_tests — Unit Tests for Incremental 5D Slice Gate
//! File Path: src/bin/taxis_cmd/gate_slice_tests.rs
//! Architecture Role: Unit test suite covering 5D slice evaluation, dual ledgers, and retirement.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

use std::collections::BTreeMap;
use std::fs;

use fg_core::models::{FileMode, Oid};
use fg_gate::diff_bounds::{AdmissionSample, DiffBoundsGovernor};

use super::common::CliContext;
use super::gate_slice::{
    build_evaluated_slice_entry, build_witness_flags, collect_changed_index_paths,
    compute_batch_totals, evaluate_slice_from_context, EvaluatedSliceEntry,
};
use super::gate_slice_ledger::{load_dual_ledger_samples, parse_ledger_sample_line};
use super::gate_slice_retire_matchers::{line_references_js_ts_file, line_references_rust_file};
use super::tree_view::TreeEntry;

fn eval_text(path: &str, old_text: &str, new_text: &str) -> EvaluatedSliceEntry {
    build_evaluated_slice_entry(
        path.to_string(),
        false,
        false,
        Some(old_text.as_bytes()),
        Some(new_text.as_bytes()),
    )
    .expect("non-binary text entry")
}

#[test]
fn large_existing_file_single_line_edit_avoids_whole_file_overflow() {
    let mut old_lines: Vec<String> = (0..135)
        .map(|idx| format!("pub fn compute_step_{idx}(v: usize) -> usize {{ v + {idx} }}"))
        .collect();
    let old_text = format!("{}\n", old_lines.join("\n"));
    old_lines[12] = "pub fn compute_step_12(v: usize) -> usize { v * 2 + 12 }".to_string();
    let new_text = format!("{}\n", old_lines.join("\n"));
    let evaluated = eval_text("src/large_existing.rs", &old_text, &new_text);

    assert_eq!(evaluated.bounds.physical_lines_added, 1);
    assert_eq!(evaluated.bounds.physical_lines_deleted, 1);
    assert_eq!(evaluated.bounds.effective_lines_added, 1.0);
    assert_eq!(evaluated.bounds.effective_lines_deleted, 1.0);
    assert!(!evaluated.bounds.is_new_file);
    assert!(fg_gate::diff_bounds::audit_single_file_envelope(
        &evaluated.path,
        &evaluated.bounds,
        false
    )
    .is_ok());
}

#[test]
fn large_existing_file_small_substantive_patch_passes_full_governor_admission() {
    let mut old_lines: Vec<String> = (0..140)
        .map(|idx| format!("pub fn item_{idx}(x: i64) -> i64 {{ x + {idx} }}"))
        .collect();
    let old_text = format!("{}\n", old_lines.join("\n"));
    old_lines[20] = "pub fn item_20(x: i64) -> i64 { x.saturating_add(42) }".to_string();
    old_lines.insert(
        21,
        "pub fn item_extra_a(x: i64) -> i64 { x * 3 }".to_string(),
    );
    old_lines.insert(
        22,
        "pub fn item_extra_b(x: i64) -> i64 { x * 5 }".to_string(),
    );
    let new_text = format!("{}\n", old_lines.join("\n"));
    let entries = [eval_text("src/large_module.rs", &old_text, &new_text)];
    let totals = compute_batch_totals(&entries);
    let witness_flags = build_witness_flags(&entries, totals.total_effective_lines_added, 0.0);
    let inputs = [(
        entries[0].path.as_str(),
        entries[0].bounds,
        witness_flags[0],
    )];
    let verdict = DiffBoundsGovernor::evaluate_with_witnesses(&inputs, &totals, &[]);

    assert!(verdict.is_admitted);
    assert!(verdict.file_violations.is_empty());
    assert_eq!(totals.total_effective_lines_added, 3.0);
    assert_eq!(totals.total_net_turnover, 3.8);
}

#[test]
fn edit_inside_block_comment_yields_zero_effective_additions() {
    let old_text = "/*\n * Old comment interior line\n */\npub fn live() -> usize { 1 }\n";
    let new_text =
        "/*\nUpdated plain prose without leading asterisk\n */\npub fn live() -> usize { 1 }\n";
    let evaluated = eval_text("src/commented.rs", old_text, new_text);
    assert_eq!(evaluated.bounds.physical_lines_added, 1);
    assert_eq!(evaluated.bounds.effective_lines_added, 0.0);
}

#[test]
fn dual_ledger_parser_supports_both_schemas() {
    let taxis_sample =
        parse_ledger_sample_line(r#"{"turnover":12.5,"passed":true}"#).expect("taxis ledger entry");
    assert_eq!(taxis_sample, AdmissionSample::new(12.5, true));

    let ar_sample = parse_ledger_sample_line(r#"{"netSemanticTurnover":8.0,"verdict":"ADMITTED"}"#)
        .expect("auto-refactor ledger entry");
    assert_eq!(ar_sample, AdmissionSample::new(8.0, true));

    let ar_blocked = parse_ledger_sample_line(
        r#"{"netSemanticTurnover":2.0,"verdict":"BLOCKED_INSUFFICIENT_TURNOVER"}"#,
    )
    .expect("auto-refactor blocked entry");
    assert_eq!(ar_blocked, AdmissionSample::new(2.0, false));
}

#[test]
fn collect_changed_index_paths_returns_empty_when_index_matches_head() {
    let oid = Oid::from_bytes([9u8; 20]);
    let mut head_tree = BTreeMap::new();
    head_tree.insert(
        "src/unchanged.rs".to_string(),
        TreeEntry {
            mode: FileMode::RegularFile,
            oid,
        },
    );
    let mut index_map = BTreeMap::new();
    index_map.insert("src/unchanged.rs".to_string(), (oid, FileMode::RegularFile));
    let changed = collect_changed_index_paths(&head_tree, &index_map);
    assert!(changed.is_empty());
}

#[test]
fn pure_addition_to_existing_file_is_capped_at_180_not_260() {
    let old_text = "pub fn seed() -> usize { 1 }\n";
    let mut new_lines = vec![old_text.trim_end().to_string()];
    for idx in 0..200 {
        new_lines.push(format!("pub fn extra_{idx}() -> usize {{ {idx} }}"));
    }
    let new_text = format!("{}\n", new_lines.join("\n"));
    let evaluated = eval_text("src/existing.rs", old_text, &new_text);
    let entries = [evaluated];
    let totals = compute_batch_totals(&entries);
    let witness_flags = build_witness_flags(&entries, totals.total_effective_lines_added, 0.0);
    assert!(!witness_flags[0]);

    let inputs = [(
        entries[0].path.as_str(),
        entries[0].bounds,
        witness_flags[0],
    )];
    let verdict = DiffBoundsGovernor::evaluate_with_witnesses(&inputs, &totals, &[]);
    assert!(!verdict.is_admitted);
    assert_eq!(verdict.file_violations.len(), 1);
    assert_eq!(
        verdict.file_violations[0].rule_id,
        "BLOCK_FILE_ADD_OVERFLOW"
    );
}

#[test]
fn gate_slice_fails_closed_on_unreadable_repo_or_corrupt_index() {
    let missing_dir =
        std::env::temp_dir().join(format!("taxis_gate_slice_missing_{}", std::process::id()));
    let _ = fs::remove_dir_all(&missing_dir);
    let ctx_missing = CliContext {
        git_dir: missing_dir.clone(),
        json_mode: true,
        args: Vec::new(),
    };
    let missing_err = evaluate_slice_from_context(&ctx_missing)
        .err()
        .expect("missing repo must fail closed");
    assert!(missing_err.contains("failed to open repository"));

    let corrupt_root =
        std::env::temp_dir().join(format!("taxis_gate_slice_corrupt_{}", std::process::id()));
    let _ = fs::remove_dir_all(&corrupt_root);
    let git_dir = corrupt_root.join(".git");
    fs::create_dir_all(git_dir.join("objects")).unwrap();
    fs::create_dir_all(git_dir.join("refs")).unwrap();
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(git_dir.join("index"), b"NOT_A_VALID_DIRC_INDEX").unwrap();

    let ctx_corrupt = CliContext {
        git_dir: git_dir.clone(),
        json_mode: true,
        args: Vec::new(),
    };
    let corrupt_err = evaluate_slice_from_context(&ctx_corrupt)
        .err()
        .expect("corrupt index must fail closed");
    assert!(corrupt_err.contains("failed to load git index"));

    let _ = fs::remove_dir_all(&corrupt_root);
}

#[test]
fn dual_ledger_reader_reads_work_root_taxis_ledger_and_bounded_tail() {
    let root = std::env::temp_dir().join(format!("taxis_dual_ledger_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let taxis_telemetry = root.join(".taxis/telemetry");
    let git_dir = root.join(".git");
    fs::create_dir_all(&taxis_telemetry).unwrap();
    fs::create_dir_all(git_dir.join("telemetry")).unwrap();

    let mut huge_prefix = String::new();
    for _ in 0..1600 {
        huge_prefix.push_str(
            "{\"turnover\":1.0,\"passed\":false,\"padding\":\"0123456789abcdef0123456789abcdef\"}\n",
        );
    }
    huge_prefix.push_str("{\"turnover\":18.5,\"passed\":true}\n");
    fs::write(
        taxis_telemetry.join("admission_ledger.ndjson"),
        huge_prefix.as_bytes(),
    )
    .unwrap();
    fs::write(
        git_dir.join("telemetry/admission_ledger.ndjson"),
        "{\"turnover\":14.0,\"passed\":true}\n",
    )
    .unwrap();

    let samples = load_dual_ledger_samples(&git_dir, &root);
    assert!(samples.contains(&AdmissionSample::new(18.5, true)));
    assert!(samples.contains(&AdmissionSample::new(14.0, true)));
    assert!(samples.len() < 1600);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn retirement_reference_detectors_distinguish_compiled_script_paths() {
    let deleted = "auto-refactor/scripts/sample-runner.js";
    let cases = [
        (
            "auto-refactor/package.json",
            r#""test": "node scripts/dist/sample-runner.js""#,
            false,
        ),
        (
            "auto-refactor/package.json",
            r#""self:audit": "node dist/cli/sample-runner.js""#,
            false,
        ),
        (
            "auto-refactor/package.json",
            r#""test": "node scripts/sample-runner.js""#,
            true,
        ),
        (
            "auto-refactor/package.json",
            r#""test": "node scripts/dist/sample-runner.js && node scripts/sample-runner.js""#,
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            "node scripts/dist/sample-runner.js || exit 1",
            false,
        ),
        (
            "scripts/ps1/pre-push-gate.ps1",
            r#"node "auto-refactor/scripts/dist/sample-runner.js""#,
            false,
        ),
        (
            "scripts/ps1/pre-push-gate.ps1",
            r#"node "auto-refactor/dist/cli/sample-runner.js""#,
            false,
        ),
        (
            "auto-refactor/scripts/common/suite-registry.ts",
            r#"script: "scripts/dist/sample-runner.js""#,
            false,
        ),
        (
            "auto-refactor/scripts/common/suite-registry.ts",
            r#"script: "scripts/sample-runner.js""#,
            true,
        ),
        (
            "scripts/common/probe.js",
            r#"spawn("node", ["scripts/dist/sample-runner.js"])"#,
            false,
        ),
        (
            "scripts/common/probe.js",
            r#"spawn("node", ["sample-runner.js"])"#,
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            "node $root/scripts/dist/sample-runner.js",
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            "node $root/dist/cli/sample-runner.js",
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            r#"node "$root""scripts/dist/sample-runner.js""#,
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            "node scripts/dist/../sample-runner.js",
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            "node dist/cli/../sample-runner.js",
            true,
        ),
        (
            "scripts/sh/pre-push-gate.sh",
            "node scripts/dist/sample-runner.js.bak",
            true,
        ),
    ];
    for (caller, line, expected) in cases {
        assert_eq!(
            line_references_js_ts_file(caller, line, deleted),
            expected,
            "{caller}: {line}"
        );
    }
    assert!(line_references_js_ts_file(
        "auto-refactor/package.json",
        r#""test": "node scripts/dist/sample-runner.js""#,
        "auto-refactor/scripts/dist/sample-runner.js",
    ));
    assert!(line_references_js_ts_file(
        "auto-refactor/package.json",
        r#""self:audit": "node dist/cli/sample-runner.js""#,
        "auto-refactor/dist/cli/sample-runner.js",
    ));
}

#[test]
fn retirement_reference_detectors_distinguish_live_and_dead_modules() {
    assert!(line_references_rust_file(
        "crates/fg-gate/src/lib.rs",
        "pub mod obsolete;",
        "crates/fg-gate/src/obsolete.rs"
    ));
    assert!(!line_references_rust_file(
        "crates/fg-gate/src/lib.rs",
        "// pub mod obsolete;",
        "crates/fg-gate/src/obsolete.rs"
    ));
    assert!(line_references_js_ts_file(
        "scripts/common/runner.js",
        "const helper = require('./lib/old-helper');",
        "scripts/common/lib/old-helper.js"
    ));
}
