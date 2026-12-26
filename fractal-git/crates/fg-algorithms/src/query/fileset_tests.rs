//! Unit tests for composable fileset evaluation and `ProjectionScope` lowering.

use fg_core::models::ProjectionTier;

use super::FilesetExpr;

#[test]
fn fileset_evaluates_boolean_composition_and_precedence() {
    let expr = FilesetExpr::parse("(root:crates & ext:rs) ~ glob:crates/fg-gate/**")
        .expect("parse fileset");
    assert!(expr.matches("crates/fg-core/src/lib.rs"));
    assert!(!expr.matches("crates/fg-gate/src/lib.rs"));
    assert!(!expr.matches("crates/fg-core/Cargo.toml"));
    assert!(!expr.matches("src/main.rs"));
}

#[test]
fn fileset_distinguishes_immediate_files_from_recursive_root() {
    let immediate = FilesetExpr::parse("files:crates/fg-core").expect("parse files:");
    assert!(immediate.matches("crates/fg-core/Cargo.toml"));
    assert!(!immediate.matches("crates/fg-core/src/lib.rs"));
    assert!(immediate.may_contain_dir("crates"));
    assert!(immediate.may_contain_dir("crates/fg-core"));
    assert!(!immediate.may_contain_dir("crates/fg-core/src"));
}

#[test]
fn fileset_lowers_simple_diff_into_projection_scope() {
    let expr =
        FilesetExpr::parse("(root:crates/fg-core | file:Cargo.toml) ~ ext:lock").expect("parse");
    let scope = expr
        .to_projection_scope(ProjectionTier::AgentCard)
        .expect("lower to ProjectionScope");
    assert!(scope.admits("crates/fg-core/src/lib.rs"));
    assert!(scope.admits("Cargo.toml"));
    assert!(!scope.admits("Cargo.lock"));
    assert!(!scope.admits("src/main.rs"));
}
