//! Module: taxis_cmd::audit_cmd::kernel_git_parity_trees — Live Tree Differential Verifier
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_git_parity_trees.rs
//! Architecture Role: Recursively materializes nested Git tree fixtures and compares `fg-object`
//!   OIDs plus canonical `ls-tree` entry ordering against `git mktree` and `git ls-tree`.
//! Domain Governance Rules: FGT-OBJ-001, FGT-ALG-001, FGT-PRF-001.

use std::fmt::Write as _;
use std::path::Path;

use fg_core::models::FileMode;
use fg_object::{GitTree, GitTreeEntry};

use super::kernel_git_parity_tree_fixtures::{TreeFixtureNode, TREE_FIXTURES};
use super::{git_hash_object_blob, git_ls_tree_names, git_mktree, push_parity_violation};

/// Verifies all 12 nested tree fixtures and returns `(count, first_tree_hex)`.
pub(super) fn diff_tree_vectors(
    git_bin: &str,
    git_dir: &Path,
    violations: &mut Vec<String>,
) -> (usize, String) {
    let mut first_tree_hex = String::new();
    for (label, nodes) in TREE_FIXTURES {
        let tree_oid = verify_tree_spec(git_bin, git_dir, nodes, label, violations);
        if first_tree_hex.is_empty() {
            first_tree_hex = tree_oid;
        }
    }
    (TREE_FIXTURES.len(), first_tree_hex)
}

/// Materializes one tree fixture bottom-up and compares both the resulting tree OID (`mktree`)
/// and canonical entry sequence (`ls-tree` with `core.quotepath=false`) against `git`.
fn verify_tree_spec(
    git_bin: &str,
    git_dir: &Path,
    nodes: &[TreeFixtureNode<'_>],
    label: &str,
    violations: &mut Vec<String>,
) -> String {
    let mut entries = Vec::with_capacity(nodes.len());
    let mut child_label = String::with_capacity(label.len() + 32);
    let mut err_scratch = String::with_capacity(128);
    for node in nodes {
        match node {
            TreeFixtureNode::Dir { name, children } => {
                child_label.clear();
                let _ = write!(&mut child_label, "{label}/{name}");
                let child_oid_hex =
                    verify_tree_spec(git_bin, git_dir, children, &child_label, violations);
                match GitTreeEntry::from_hex(FileMode::Directory, *name, &child_oid_hex) {
                    Ok(entry) => entries.push(entry),
                    Err(err) => push_parity_violation(
                        violations,
                        &mut err_scratch,
                        format_args!("FGT-OBJ-001 invalid child tree oid: {err}"),
                    ),
                }
            }
            TreeFixtureNode::Gitlink { name, oid_hex } => {
                match GitTreeEntry::from_hex(FileMode::Gitlink, *name, oid_hex) {
                    Ok(entry) => entries.push(entry),
                    Err(err) => push_parity_violation(
                        violations,
                        &mut err_scratch,
                        format_args!("FGT-OBJ-001 invalid gitlink oid: {err}"),
                    ),
                }
            }
            TreeFixtureNode::File {
                name,
                mode,
                content,
            } => match git_hash_object_blob(git_bin, git_dir, content.as_bytes()) {
                Ok(blob_hex) => match GitTreeEntry::from_hex(*mode, *name, &blob_hex) {
                    Ok(entry) => entries.push(entry),
                    Err(err) => push_parity_violation(
                        violations,
                        &mut err_scratch,
                        format_args!("FGT-OBJ-001 invalid blob oid: {err}"),
                    ),
                },
                Err(err) => push_parity_violation(
                    violations,
                    &mut err_scratch,
                    format_args!("FGT-OBJ-001 git hash-object failed on {label}/{name}: {err}"),
                ),
            },
        }
    }

    let tree = GitTree::new(entries.clone());
    let engine_oid = tree.oid_hex();

    let git_oid = match git_mktree(git_bin, git_dir, &entries) {
        Ok(oid) => oid,
        Err(err) => {
            violations.push(format!("FGT-OBJ-001 git mktree failed on {label}: {err}"));
            return engine_oid;
        }
    };
    if engine_oid != git_oid {
        violations.push(format!(
            "FGT-OBJ-001 tree parity failure on {label}: git {git_oid}, engine {engine_oid}"
        ));
    }

    match git_ls_tree_names(git_bin, git_dir, &git_oid) {
        Ok(git_names) => {
            let mut engine_names = Vec::with_capacity(tree.entries().len());
            for entry in tree.entries() {
                engine_names.push(entry.name.as_str());
            }
            let mut git_name_refs = Vec::with_capacity(git_names.len());
            for name in &git_names {
                git_name_refs.push(name.as_str());
            }
            if git_name_refs != engine_names {
                violations.push(format!(
                    "FGT-ALG-001 tree ordering failure on {label}: git {:?}, engine {:?}",
                    git_name_refs, engine_names
                ));
            }
        }
        Err(err) => {
            violations.push(format!("FGT-OBJ-001 git ls-tree failed on {label}: {err}"));
        }
    }

    engine_oid
}
