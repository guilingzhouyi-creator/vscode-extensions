use std::fs;

use fg_core::models::FileMode;
use fg_core::traits::OdbStore;
use tempfile::TempDir;

use super::{reslice_slot_incremental, ResliceTargetEntry, SlotManifestEntry};
use crate::{LooseOdb, MaterializeTargetKind, MaterializedBlobPool, OdbRouter};

#[test]
fn reslice_incremental_handles_noop_detach_on_write_diff_and_remove_safely() {
    let tmp = TempDir::new().expect("tempdir");
    let repo_dir = tmp.path().join("repo");
    fs::create_dir_all(repo_dir.join("objects")).expect("mkdir objects");
    let odb_write = LooseOdb::new(&repo_dir);
    let pool = MaterializedBlobPool::open(repo_dir.join("cache/blobs"), 1024 * 1024);

    let keep_bytes = b"keep\n";
    let ghost_bytes = b"ghost original\n";
    let changed_v1 = b"v1\n";
    let changed_v2 = b"v2\n";
    let keep_oid = odb_write.write_object("blob", keep_bytes).expect("keep");
    let ghost_oid = odb_write.write_object("blob", ghost_bytes).expect("ghost");
    let v1_oid = odb_write.write_object("blob", changed_v1).expect("v1");
    let v2_oid = odb_write.write_object("blob", changed_v2).expect("v2");
    let stale_oid = odb_write.write_object("blob", b"gone\n").expect("stale");

    let wt = tmp.path().join("wt_active");
    let sibling = tmp.path().join("wt_sibling");
    fs::create_dir_all(&wt).expect("wt");
    fs::create_dir_all(&sibling).expect("sibling");

    let _ = pool
        .populate_and_materialize(
            &keep_oid,
            keep_bytes,
            &wt.join("a_keep.rs"),
            MaterializeTargetKind::WritableInScope,
        )
        .expect("a");
    let _ = pool
        .populate_and_materialize(
            &ghost_oid,
            ghost_bytes,
            &wt.join("b_flip.rs"),
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("b");
    let _ = pool
        .populate_and_materialize(
            &ghost_oid,
            ghost_bytes,
            &sibling.join("b_flip.rs"),
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("sib b");
    let _ = pool
        .populate_and_materialize(
            &v1_oid,
            changed_v1,
            &wt.join("c_diff.rs"),
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("c");
    let _ = pool
        .populate_and_materialize(
            &stale_oid,
            b"gone\n",
            &wt.join("d_stale.rs"),
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("d");
    pool.commit_ring_batch(&[
        (keep_oid, keep_bytes.len() as u64),
        (ghost_oid, ghost_bytes.len() as u64),
        (v1_oid, changed_v1.len() as u64),
        (stale_oid, 5),
    ])
    .expect("commit cas");

    let prev = vec![
        SlotManifestEntry {
            rel_path: "a_keep.rs".into(),
            oid: keep_oid,
            mode: FileMode::RegularFile,
            size: 5,
            in_scope: true,
        },
        SlotManifestEntry {
            rel_path: "b_flip.rs".into(),
            oid: ghost_oid,
            mode: FileMode::RegularFile,
            size: 15,
            in_scope: false,
        },
        SlotManifestEntry {
            rel_path: "c_diff.rs".into(),
            oid: v1_oid,
            mode: FileMode::RegularFile,
            size: 3,
            in_scope: false,
        },
        SlotManifestEntry {
            rel_path: "d_stale.rs".into(),
            oid: stale_oid,
            mode: FileMode::RegularFile,
            size: 5,
            in_scope: false,
        },
    ];
    let target = vec![
        ResliceTargetEntry {
            rel_path: "a_keep.rs".into(),
            oid: keep_oid,
            mode: FileMode::RegularFile,
            size: 5,
            in_scope: true,
        },
        ResliceTargetEntry {
            rel_path: "b_flip.rs".into(),
            oid: ghost_oid,
            mode: FileMode::RegularFile,
            size: 15,
            in_scope: true,
        },
        ResliceTargetEntry {
            rel_path: "c_diff.rs".into(),
            oid: v2_oid,
            mode: FileMode::RegularFile,
            size: 3,
            in_scope: true,
        },
    ];
    let router = OdbRouter::open(repo_dir.join("objects")).expect("router");
    let stats = reslice_slot_incremental(&wt, &prev, &target, &router, &pool).expect("reslice");
    assert_eq!(stats.noop_files, 1);
    assert_eq!(stats.scope_flipped_to_writable, 1);
    assert_eq!(stats.diff_written, 1);
    assert_eq!(stats.removed, 1);
    assert!(!wt.join("d_stale.rs").exists());
    assert_eq!(fs::read(wt.join("c_diff.rs")).expect("v2"), changed_v2);

    // Mutate detached b_flip.rs and confirm CAS blob + sibling read-only hardlink are safe!
    fs::write(wt.join("b_flip.rs"), b"MODIFIED").expect("mutate detached");
    assert_eq!(
        fs::read(sibling.join("b_flip.rs")).expect("sib intact"),
        ghost_bytes
    );
    assert_eq!(
        fs::read(pool.blob_path(&ghost_oid)).expect("cas intact"),
        ghost_bytes
    );
    assert!(fs::metadata(pool.blob_path(&ghost_oid))
        .expect("cas meta")
        .permissions()
        .readonly());
}
