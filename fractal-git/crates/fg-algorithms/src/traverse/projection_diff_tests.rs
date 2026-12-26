//! Unit tests verifying $O(\Delta_{\text{scoped}})$ tree-OID and scope pruning in `projection_diff`.

use std::cell::Cell;
use std::collections::BTreeMap;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FileMode, Oid, ProjectionScope, ProjectionTier};

use super::{tree_diff_touches_fileset, tree_diff_touches_scope};
use crate::query::FilesetExpr;

fn oid(byte: u8) -> Oid {
    Oid::from_bytes([byte; 20])
}

fn encode_tree(entries: &[(FileMode, &str, Oid)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (mode, name, entry_oid) in entries {
        let mode_str = match mode {
            FileMode::Directory => "40000",
            FileMode::RegularFile => "100644",
            FileMode::ExecutableFile => "100755",
            FileMode::Symlink => "120000",
            FileMode::Gitlink => "160000",
        };
        out.extend_from_slice(mode_str.as_bytes());
        out.push(b' ');
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(entry_oid.as_bytes());
    }
    out
}

#[test]
fn tree_diff_prunes_identical_and_out_of_scope_subtrees_without_reading() {
    let mut trees: BTreeMap<Oid, Vec<u8>> = BTreeMap::new();
    let unchanged_sub = oid(0xA1);
    let unreached_sub_old = oid(0xB1);
    let unreached_sub_new = oid(0xB2);
    let target_sub_old = oid(0xC1);
    let target_sub_new = oid(0xC2);
    let root_old = oid(0xD1);
    let root_new = oid(0xD2);

    // Omit `unchanged_sub`, `unreached_sub_old`, and `unreached_sub_new` payloads: opening
    // any of them would fail with `CorruptStore`, proving zero unnecessary ODB reads.
    trees.insert(
        target_sub_old,
        encode_tree(&[(FileMode::RegularFile, "lib.rs", oid(0x11))]),
    );
    trees.insert(
        target_sub_new,
        encode_tree(&[(FileMode::RegularFile, "lib.rs", oid(0x12))]),
    );
    trees.insert(
        root_old,
        encode_tree(&[
            (FileMode::Directory, "crates", target_sub_old),
            (FileMode::Directory, "docs", unreached_sub_old),
            (FileMode::Directory, "unchanged", unchanged_sub),
        ]),
    );
    trees.insert(
        root_new,
        encode_tree(&[
            (FileMode::Directory, "crates", target_sub_new),
            (FileMode::Directory, "docs", unreached_sub_new),
            (FileMode::Directory, "unchanged", unchanged_sub),
        ]),
    );

    let reads = Cell::new(0usize);
    let read_payload = |tree_oid: &Oid| -> FractalResult<Vec<u8>> {
        reads.set(reads.get() + 1);
        trees.get(tree_oid).cloned().ok_or_else(|| {
            FractalError::CorruptStore(format!("missing tree {}", tree_oid.to_hex()))
        })
    };

    let docs_only = ProjectionScope::restricted(
        ProjectionTier::AgentCard,
        vec!["vendor/**".to_owned()],
        Vec::new(),
    )
    .expect("vendor scope");
    assert!(
        !tree_diff_touches_scope(Some(&root_old), &root_new, &docs_only, &read_payload)
            .expect("vendor scope prunes crates & docs"),
    );
    assert_eq!(reads.get(), 2);

    reads.set(0);
    let crates_scope = ProjectionScope::restricted(
        ProjectionTier::AgentCard,
        vec!["crates/**".to_owned()],
        Vec::new(),
    )
    .expect("crates scope");
    assert!(
        tree_diff_touches_scope(Some(&root_old), &root_new, &crates_scope, &read_payload)
            .expect("crates change detected"),
    );
    assert_eq!(reads.get(), 4);

    reads.set(0);
    let fileset = FilesetExpr::parse("ext:md & root:vendor").expect("parse fileset");
    assert!(
        !tree_diff_touches_fileset(Some(&root_old), &root_new, &fileset, &read_payload)
            .expect("vendor fileset prunes crates & docs"),
    );
    assert_eq!(reads.get(), 2);
}

#[test]
fn tree_diff_rejects_cyclic_tree_with_corrupt_store_error() {
    let mut trees: BTreeMap<Oid, Vec<u8>> = BTreeMap::new();
    let cyclic_root = oid(0xE1);
    let cyclic_child = oid(0xE2);

    // Cycle: cyclic_root -> sub (cyclic_child) -> loop_back (cyclic_root)
    trees.insert(
        cyclic_root,
        encode_tree(&[(FileMode::Directory, "sub", cyclic_child)]),
    );
    trees.insert(
        cyclic_child,
        encode_tree(&[(FileMode::Directory, "loop_back", cyclic_root)]),
    );

    let read_payload = |tree_oid: &Oid| -> FractalResult<Vec<u8>> {
        trees.get(tree_oid).cloned().ok_or_else(|| {
            FractalError::CorruptStore(format!("missing tree {}", tree_oid.to_hex()))
        })
    };

    let scope = ProjectionScope::restricted(
        ProjectionTier::AgentCard,
        vec!["sub/**".to_owned()],
        Vec::new(),
    )
    .expect("sub scope");

    let err = tree_diff_touches_scope(None, &cyclic_root, &scope, &read_payload)
        .expect_err("cyclic tree must return CorruptStore error");
    assert!(
        matches!(err, FractalError::CorruptStore(_)),
        "expected CorruptStore, got {err:?}"
    );
}
