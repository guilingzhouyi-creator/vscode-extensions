//! Module: taxis_cmd::audit_cmd::test_kernel_git_parity — Native Git Parity Unit Tests
//! File Path: src/bin/taxis_cmd/audit_cmd/tests/kernel_git_parity.rs
//! Architecture Role: Validates offline canonical SHA-1 golden vectors, canonical directory-trailing-
//!   slash tree ordering, fail-closed `--require-git` enforcement, and live differential parity.
//! Domain Governance Rules: FGT-OBJ-001, FGT-ALG-001.

use fg_core::models::{FileMode, Oid};
use fg_object::{GitTree, GitTreeEntry};

use super::kernel_git_parity_golden::verify_golden_vectors;
use super::{audit_git_object_parity, finish_git_differential};

#[test]
fn golden_vectors_match_canonical_git_sha1() {
    let mut violations = Vec::new();
    let checked = verify_golden_vectors(&mut violations);
    assert_eq!(checked, 11);
    assert!(
        violations.is_empty(),
        "golden vector violations: {:?}",
        violations
    );
}

#[test]
fn canonical_tree_sorting_enforces_trailing_slash_and_mixed_case() {
    let oid = Oid::from_hex("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391").unwrap();
    let empty_tree_oid = Oid::from_hex("4b825dc642cb6eb9a060e54bf8d69288fbee4904").unwrap();
    let entries = vec![
        GitTreeEntry::new(FileMode::RegularFile, "apple.txt", oid),
        GitTreeEntry::new(FileMode::RegularFile, "Zebra.txt", oid),
        GitTreeEntry::new(FileMode::RegularFile, "a.txt", oid),
        GitTreeEntry::new(FileMode::Directory, "a", empty_tree_oid),
        GitTreeEntry::new(FileMode::RegularFile, "a-b", oid),
        GitTreeEntry::new(FileMode::ExecutableFile, "run.sh", oid),
        GitTreeEntry::new(FileMode::Symlink, "sym", oid),
    ];
    let tree = GitTree::new(entries);
    let names: Vec<&str> = tree.entries().iter().map(|e| e.name.as_str()).collect();
    // ASCII order: 'Z' (90) < 'a' (97), '-' (45) < '.' (46) < '/' (47 for dir "a/"), 'a' < 'r' < 's'
    assert_eq!(
        names,
        vec![
            "Zebra.txt",
            "a-b",
            "a.txt",
            "a",
            "apple.txt",
            "run.sh",
            "sym"
        ]
    );
}

#[test]
fn require_git_fails_closed_when_git_unavailable() {
    let mut violations = Vec::new();
    let golden = verify_golden_vectors(&mut violations);
    let report =
        finish_git_differential(true, "nonexistent-git-binary-for-test", golden, violations);
    assert!(!report.passed);
    assert!(!report.git_differential_executed);
    assert!(report
        .violations
        .iter()
        .any(|v| v.contains("--require-git")));
}

#[test]
fn live_differential_parity_matches_git_when_available() {
    let report = audit_git_object_parity(false);
    assert!(
        report.passed,
        "git parity violations: {:?}",
        report.violations
    );
    if report.git_differential_executed {
        assert!(report.vectors_checked >= 25);
        assert!(report.git_version.is_some());
    }
}
