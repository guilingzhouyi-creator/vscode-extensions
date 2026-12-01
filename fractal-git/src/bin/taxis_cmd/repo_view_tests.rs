//! Module: taxis_cmd::repo_view_tests — Repository View & Revision Parsing Tests
//! File Path: src/bin/taxis_cmd/repo_view_tests.rs
//! Architecture Role: Unit test suite verifying ancestry suffix parsing, short-reference candidate
//!   expansion, commit/tag header parsing, and cyclic symref cycle breaking on `RepoView`.
//! Dependencies & Triggers: Loaded under `#[cfg(test)]` by `src/bin/taxis_cmd/repo_view.rs`.
//! Responsibilities: Exercise revision parsing and cycle-safe symref lookup invariants.
//! Exit Semantics & Design Rationale: Keeps unit tests external to `repo_view.rs` so production
//!   repository-view logic stays compact and within the workspace ELOC ceiling.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-OBJ-001`: Canonical Git object framing guard

use super::repo_view_rev::{
    parse_commit_tree, parse_tag_target, reference_candidates, split_ancestry_suffix, AncestryStep,
};
use fg_core::models::Oid;

#[test]
fn a_revision_without_a_suffix_yields_no_steps() {
    let (base, steps) = split_ancestry_suffix("HEAD");
    assert_eq!(base, "HEAD");
    assert!(steps.is_empty());
}

#[test]
fn a_bare_tilde_means_one_first_parent_step() {
    let (base, steps) = split_ancestry_suffix("HEAD~");
    assert_eq!(base, "HEAD");
    assert_eq!(steps, vec![AncestryStep::FirstParent(1)]);
}

#[test]
fn a_counted_tilde_is_one_step_with_a_count() {
    let (base, steps) = split_ancestry_suffix("main~3");
    assert_eq!(base, "main");
    assert_eq!(steps, vec![AncestryStep::FirstParent(3)]);
}

#[test]
fn a_caret_names_the_nth_parent() {
    let (base, steps) = split_ancestry_suffix("HEAD^2");
    assert_eq!(base, "HEAD");
    assert_eq!(steps, vec![AncestryStep::NthParent(2)]);
}

#[test]
fn mixed_suffixes_are_kept_in_order() {
    let (base, steps) = split_ancestry_suffix("HEAD^2~2");
    assert_eq!(base, "HEAD");
    assert_eq!(
        steps,
        vec![AncestryStep::NthParent(2), AncestryStep::FirstParent(2)]
    );
}

#[test]
fn resolves_a_short_name_through_the_reference_namespaces() {
    let candidates = reference_candidates("main");
    assert!(candidates.contains(&"refs/heads/main".to_string()));
    assert!(candidates.contains(&"refs/tags/main".to_string()));
}

#[test]
fn resolves_short_fractal_coordinates_across_heads_and_fractal_namespaces() {
    let candidates = reference_candidates("cell/core/card/k1/main");
    assert!(candidates.contains(&"refs/heads/cell/core/card/k1/main".to_string()));
    assert!(candidates.contains(&"refs/fractal/cell/core/card/k1/main".to_string()));
}

#[test]
fn a_fully_qualified_name_is_not_rewritten() {
    assert_eq!(
        reference_candidates("refs/heads/main"),
        vec!["refs/heads/main".to_string()]
    );
}

#[test]
fn reads_the_tree_header_of_a_commit() {
    let payload = b"tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent 0000\n\nmessage\n";
    let tree = parse_commit_tree(payload).expect("parse");
    assert_eq!(tree.to_hex(), "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
}

#[test]
fn rejects_a_commit_without_a_tree_header() {
    assert!(parse_commit_tree(b"author x\n\nmessage\n").is_err());
}

#[test]
fn reads_the_target_of_an_annotated_tag() {
    let payload = b"object 4b825dc642cb6eb9a060e54bf8d69288fbee4904\ntype commit\ntag v1\n\nnote\n";
    let target = parse_tag_target(payload).expect("parse");
    assert_eq!(target.to_hex(), "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
}

#[test]
fn a_zero_id_round_trips_through_hex_syntax() {
    assert_eq!(
        Oid::from_hex(&Oid::ZERO.to_hex()).expect("parse"),
        Oid::ZERO
    );
}

#[test]
fn rejects_cyclic_symbolic_reference_without_stack_overflow() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let git_dir = temp_dir.path().join(".git");
    std::fs::create_dir_all(git_dir.join("objects")).expect("objects");
    std::fs::create_dir_all(git_dir.join("refs/heads")).expect("refs/heads");
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/a\n").expect("write HEAD");
    std::fs::write(git_dir.join("refs/heads/a"), "ref: refs/heads/b\n").expect("write a");
    std::fs::write(git_dir.join("refs/heads/b"), "ref: refs/heads/a\n").expect("write b");

    let ctx = super::CliContext {
        git_dir: temp_dir.path().to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    let view = super::RepoView::open(&ctx).expect("open repo view");
    let err = view
        .lookup_reference("HEAD")
        .expect_err("cyclic symref must return typed error");
    assert!(matches!(err, fg_core::error::FractalError::CorruptStore(_)));
}
