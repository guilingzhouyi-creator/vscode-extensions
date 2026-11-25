//! Integration and unit tests for 5D ELOC and density metrics.

use fg_algorithms::diff::eloc_5d::{
    classify_line_for_path, evaluate_file_5d_eloc_for_path, evaluate_file_diff_5d_eloc_for_path,
    CommentBlockState,
};
use fg_algorithms::diff::{
    classify_line, evaluate_diff_5d_eloc, evaluate_file_5d_eloc, LineSemanticKind,
};

#[test]
fn test_pure_comments_produce_zero_eloc() {
    let code = "// Comment 1\n/* Block comment */\n/// Rustdoc line\n   \n";
    let metrics = evaluate_file_5d_eloc(code);
    assert_eq!(metrics.effective_lines_of_code, 0.0);
    assert_eq!(metrics.substance_preservation_ratio, 0.0);
    assert_eq!(metrics.effective_lines_of_code, 0.0);
    assert_eq!(metrics.substance_preservation_ratio, 0.0);
    assert_eq!(metrics.comment_lines, 3);
    assert_eq!(metrics.blank_lines, 1);
}

#[test]
fn test_substantive_code_metrics() {
    let code =
        "pub fn add(operand_a: i32, operand_b: i32) -> i32 {\n    operand_a + operand_b\n}\n";
    let metrics = evaluate_file_5d_eloc(code);
    assert_eq!(metrics.substantive_lines, 3);
    assert_eq!(metrics.effective_lines_of_code, 3.0);
    assert!(metrics.substance_preservation_ratio >= 0.75);
}

#[test]
fn test_diff_5d_turnover() {
    let added_lines = ["pub fn calculate() -> u32 {", "    42", "}"];
    let deleted_lines = ["// old comment", "pub fn old() {}"];
    let delta = evaluate_diff_5d_eloc(added_lines.iter().copied(), deleted_lines.iter().copied());
    assert_eq!(delta.physical_lines_added, 3);
    assert_eq!(delta.effective_lines_added, 3.0);
    assert_eq!(delta.effective_lines_deleted, 1.0);
    assert!(delta.net_turnover_weighted >= 3.8);
    assert_eq!(delta.physical_lines_added, 3);
    assert_eq!(delta.effective_lines_added, 3.0);
}

#[test]
fn test_line_semantic_classification() {
    assert_eq!(classify_line(""), LineSemanticKind::Blank);
    assert_eq!(classify_line("   "), LineSemanticKind::Blank);
    assert_eq!(classify_line("// comment"), LineSemanticKind::Comment);
    assert_eq!(
        classify_line("/// doc comment"),
        LineSemanticKind::DocComment
    );
    assert_eq!(
        classify_line("return self.inner.call();"),
        LineSemanticKind::Trampoline
    );
    assert_eq!(classify_line("{}"), LineSemanticKind::Trampoline);
    assert_eq!(classify_line("let a = 10;"), LineSemanticKind::Substantive);
}

#[test]
fn test_rust_attributes_classify_as_substantive_not_comment() {
    let mut state = CommentBlockState::default();
    assert_eq!(
        classify_line_for_path("src/lib.rs", "#[derive(Debug, Clone)]", &mut state),
        LineSemanticKind::Substantive
    );
    assert_eq!(
        classify_line_for_path("src/lib.rs", "#[cfg(test)]", &mut state),
        LineSemanticKind::Substantive
    );
    assert_eq!(
        classify_line_for_path("src/lib.rs", "#[inline]", &mut state),
        LineSemanticKind::Substantive
    );
    assert_eq!(
        classify_line_for_path("src/lib.rs", "#![allow(dead_code)]", &mut state),
        LineSemanticKind::Substantive
    );

    let rust_source = "#[derive(Debug)]\n#[cfg(test)]\nmod tests {\n    #[inline]\n    fn helper() -> usize { 1 }\n}\n";
    let metrics = evaluate_file_5d_eloc_for_path("crates/demo/src/lib.rs", rust_source);
    assert_eq!(metrics.comment_lines, 0);
    assert_eq!(metrics.effective_lines_of_code, 6.0);
}

#[test]
fn test_language_aware_python_powershell_and_gdscript_comments() {
    let py_source =
        "# header comment\n\"\"\"\nPython module docstring\n\"\"\"\ndef run():\n    return 1\n";
    let py_metrics = evaluate_file_5d_eloc_for_path("scripts/runner.py", py_source);
    assert_eq!(py_metrics.comment_lines, 4);
    assert_eq!(py_metrics.effective_lines_of_code, 2.0);

    let ps1_source = "<#\nBlock comment\n#>\n# line comment\nWrite-Output 'ok'\n";
    let ps1_metrics = evaluate_file_5d_eloc_for_path("scripts/ps1/gate.ps1", ps1_source);
    assert_eq!(ps1_metrics.comment_lines, 4);
    assert_eq!(ps1_metrics.effective_lines_of_code, 1.0);

    let mut gd_state = CommentBlockState::default();
    assert_eq!(
        classify_line_for_path(
            "scripts/player.gd",
            "## GDScript doc comment",
            &mut gd_state
        ),
        LineSemanticKind::DocComment
    );
    assert_eq!(
        classify_line_for_path("scripts/player.gd", "# regular comment", &mut gd_state),
        LineSemanticKind::Comment
    );
}

#[test]
fn test_file_diff_for_path_tracks_doc_comment_backfill_and_rust_attrs() {
    let old_rust = "pub struct Foo;\n";
    let new_rust = "/// Struct documentation\n#[derive(Debug, Clone)]\npub struct Foo;\n";
    let delta = evaluate_file_diff_5d_eloc_for_path("src/foo.rs", old_rust, new_rust);
    assert_eq!(delta.physical_lines_added, 2);
    assert_eq!(delta.effective_lines_added, 1.0);
    assert_eq!(delta.doc_comment_lines_added, 1);

    let old_doc = "pub fn compute() -> usize { 1 }\n";
    let new_doc = "/// Computes one.\n/// Safe and pure.\npub fn compute() -> usize { 1 }\n";
    let doc_delta = evaluate_file_diff_5d_eloc_for_path("src/doc.rs", old_doc, new_doc);
    assert_eq!(doc_delta.physical_lines_added, 2);
    assert_eq!(doc_delta.effective_lines_added, 0.0);
    assert_eq!(doc_delta.doc_comment_lines_added, 2);
    assert_eq!(doc_delta.non_comment_non_blank_added, 0);
}

#[test]
fn test_cross_language_trampoline_calls_have_zero_eloc_and_preserve_substantive_code() {
    assert_eq!(classify_line("bar(x)"), LineSemanticKind::Trampoline);
    assert_eq!(
        classify_line("self.inner.bar(x)"),
        LineSemanticKind::Trampoline
    );
    assert_eq!(
        classify_line("return bar(x);"),
        LineSemanticKind::Trampoline
    );
    assert_eq!(classify_line("=> bar(x)"), LineSemanticKind::Trampoline);
    assert_eq!(classify_line("return bar(x)"), LineSemanticKind::Trampoline);
    assert_eq!(
        classify_line("return bar(x, &y, &mut z);"),
        LineSemanticKind::Trampoline
    );

    // Legitimate multi-expression or branching lines stay Substantive.
    assert_eq!(
        classify_line("return a(x) + b(y);"),
        LineSemanticKind::Substantive
    );
    assert_eq!(
        classify_line("return cond ? a(x) : b(y);"),
        LineSemanticKind::Substantive
    );
    assert_eq!(classify_line("if bar(x) {"), LineSemanticKind::Substantive);
    assert_eq!(
        classify_line("let out = bar(x);"),
        LineSemanticKind::Substantive
    );
    assert_eq!(classify_line("bar(x + 1)"), LineSemanticKind::Substantive);
    assert_eq!(
        classify_line("items.map((x) => bar(x));"),
        LineSemanticKind::Substantive
    );
    assert_eq!(
        classify_line("left.saturating_add(right)"),
        LineSemanticKind::Substantive
    );
    assert_eq!(
        classify_line("items.is_empty()"),
        LineSemanticKind::Substantive
    );
    assert_eq!(classify_line("Some(value)"), LineSemanticKind::Substantive);

    let mut py_state = CommentBlockState::default();
    assert_eq!(
        classify_line_for_path("app/svc.py", "return delegate(payload)", &mut py_state),
        LineSemanticKind::Trampoline
    );
    assert_eq!(
        classify_line_for_path("app/svc.py", "side_effect(payload)", &mut py_state),
        LineSemanticKind::Substantive
    );

    let mut go_state = CommentBlockState::default();
    assert_eq!(
        classify_line_for_path("pkg/svc.go", "return self.inner.Handle(ctx)", &mut go_state),
        LineSemanticKind::Trampoline
    );
    assert_eq!(
        classify_line_for_path("pkg/svc.go", "return items.Len()", &mut go_state),
        LineSemanticKind::Substantive
    );

    let rust_split = "pub fn compute(x: i32) -> i32 {\n    x * 2 + 1\n}\npub fn wrap_a(x: i32) -> i32 {\n    compute(x)\n}\npub fn wrap_b(x: i32) -> i32 {\n    self.inner.compute(x)\n}\n";
    let split_metrics = evaluate_file_5d_eloc_for_path("src/lib.rs", rust_split);
    assert_eq!(split_metrics.trampoline_lines, 2);
    assert_eq!(split_metrics.substantive_lines, 7);
    assert_eq!(split_metrics.effective_lines_of_code, 7.0);
    assert!((split_metrics.trampoline_ratio - (2.0 / 9.0)).abs() < 1e-6);

    let delta = evaluate_file_diff_5d_eloc_for_path(
        "src/lib.rs",
        "pub fn compute(x: i32) -> i32 {\n    x * 2 + 1\n}\n",
        rust_split,
    );
    assert_eq!(delta.trampoline_lines_added, 2);
    assert_eq!(delta.effective_lines_added, 4.0);
}
