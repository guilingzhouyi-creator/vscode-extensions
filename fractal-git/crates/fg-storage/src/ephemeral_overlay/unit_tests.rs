use std::collections::BTreeMap;
use std::fs;

use fg_core::models::{FileMode, Oid};
use fg_core::traits::OdbStore;
use tempfile::TempDir;

use super::{
    flush_overlay_to_worktree, normalize_overlay_rel_path, vfs_diff_summary, vfs_edit_replace,
    vfs_edit_splice, vfs_grep, vfs_list, vfs_read, vfs_remove, vfs_stat, vfs_write, BaseTreeEntry,
    EphemeralOverlay, OverlaySource, OverlayStore,
};
use crate::{LooseOdb, MaterializeTargetKind, MaterializedBlobPool, OdbRouter};

#[test]
fn txov_crc_roundtrip_tamper_and_path_jail_rejections() {
    let tmp = TempDir::new().expect("tempdir");
    let store = OverlayStore::open(tmp.path().join("overlays"));
    let commit_a = Oid::from_bytes([7u8; 20]);
    let mut overlay = EphemeralOverlay::empty(commit_a, 42);
    vfs_write(
        &mut overlay,
        "src/lib.rs",
        b"pub fn x() {}\n".to_vec(),
        FileMode::RegularFile,
    )
    .expect("write");
    vfs_remove(&mut overlay, "old.rs").expect("remove");
    store.save("agent-1", &overlay).expect("save");

    let loaded = store.load_or_init("agent-1", commit_a, 42).expect("reload");
    assert_eq!(loaded, overlay);
    assert!(store.inspect_health().healthy);

    let txo_path = store.root().join("agent-1.txo");
    let mut raw = fs::read(&txo_path).expect("read txo");
    raw[10] ^= 0xff;
    fs::write(&txo_path, raw).expect("tamper");
    assert!(store.load_or_init("agent-1", commit_a, 42).is_err());
    assert!(!store.inspect_health().healthy);

    assert!(normalize_overlay_rel_path("../secret").is_err());
    assert!(normalize_overlay_rel_path(".taxis/config").is_err());
    assert!(normalize_overlay_rel_path(".git/HEAD").is_err());
    assert!(normalize_overlay_rel_path("C:\\evil.txt").is_err());
}

#[test]
fn dual_path_vfs_ops_and_incremental_flush_detach_hardlinks() {
    let tmp = TempDir::new().expect("tempdir");
    let repo_dir = tmp.path().join("repo");
    fs::create_dir_all(repo_dir.join("objects")).expect("mkdir objects");
    let loose = LooseOdb::new(&repo_dir);
    let base_bytes = b"pub fn alpha() -> u32 { 1 }\npub fn beta() -> u32 { 2 }\n";
    let gone_bytes = b"// obsolete\n";
    let base_oid = loose.write_object("blob", base_bytes).expect("base oid");
    let gone_oid = loose.write_object("blob", gone_bytes).expect("gone oid");

    let mut base = BTreeMap::new();
    base.insert(
        "src/mod.rs".to_owned(),
        BaseTreeEntry {
            oid: base_oid,
            mode: FileMode::RegularFile,
        },
    );
    base.insert(
        "src/gone.rs".to_owned(),
        BaseTreeEntry {
            oid: gone_oid,
            mode: FileMode::RegularFile,
        },
    );

    let router = OdbRouter::open(repo_dir.join("objects")).expect("router");
    let mut overlay = EphemeralOverlay::empty(Oid::from_bytes([1u8; 20]), 1);
    let outcome = vfs_edit_replace(
        &base,
        &mut overlay,
        &router,
        ("src/mod.rs", "{ 1 }", "{ 99 }"),
    )
    .expect("edit replace");
    assert_eq!(outcome.replacements, 1);
    vfs_edit_splice(
        &base,
        &mut overlay,
        &router,
        "src/mod.rs",
        (0, 0, b"// h\n"),
    )
    .expect("splice");
    vfs_write(
        &mut overlay,
        "src/new.rs",
        b"pub fn added() -> u32 { 99 }\n".to_vec(),
        FileMode::RegularFile,
    )
    .expect("write new");
    vfs_remove(&mut overlay, "src/gone.rs").expect("remove gone");

    let listed = vfs_list(&base, &overlay, "src");
    assert_eq!(listed, vec!["src/mod.rs", "src/new.rs"]);
    assert_eq!(
        vfs_stat(&base, &overlay, &router, "src/mod.rs")
            .expect("stat")
            .expect("present")
            .source,
        OverlaySource::Overlay
    );
    assert!(vfs_read(&base, &overlay, &router, "src/gone.rs")
        .expect("read")
        .is_none());
    let hits = vfs_grep(&base, &overlay, &router, "99", "src").expect("grep");
    assert_eq!(hits.len(), 2);

    let diff = vfs_diff_summary(&base, &overlay);
    assert_eq!(diff.added, vec!["src/new.rs"]);
    assert_eq!(diff.modified, vec!["src/mod.rs"]);
    assert_eq!(diff.deleted, vec!["src/gone.rs"]);

    // Flush over a read-only CAS ghost hardlink and verify sibling stays untouched!
    let pool = MaterializedBlobPool::open(repo_dir.join("cache/blobs"), 1024 * 1024);
    let wt = tmp.path().join("wt_flush");
    let sibling = tmp.path().join("wt_sibling");
    fs::create_dir_all(wt.join("src")).expect("wt");
    fs::create_dir_all(sibling.join("src")).expect("sib");
    pool.populate_and_materialize(
        &base_oid,
        base_bytes,
        &wt.join("src/mod.rs"),
        MaterializeTargetKind::ReadOnlyGhost,
    )
    .expect("ghost wt");
    pool.populate_and_materialize(
        &base_oid,
        base_bytes,
        &sibling.join("src/mod.rs"),
        MaterializeTargetKind::ReadOnlyGhost,
    )
    .expect("ghost sib");
    pool.populate_and_materialize(
        &gone_oid,
        gone_bytes,
        &wt.join("src/gone.rs"),
        MaterializeTargetKind::ReadOnlyGhost,
    )
    .expect("ghost gone");

    let flush = flush_overlay_to_worktree(&wt, &overlay).expect("flush");
    assert_eq!(flush.written, 2);
    assert_eq!(flush.detached, 1);
    assert_eq!(flush.deleted, 1);
    assert!(!wt.join("src/gone.rs").exists());
    assert_eq!(
        fs::read(sibling.join("src/mod.rs")).expect("sib unchanged"),
        base_bytes
    );
    assert!(fs::read_to_string(wt.join("src/mod.rs"))
        .expect("flushed text")
        .contains("{ 99 }"));
}
