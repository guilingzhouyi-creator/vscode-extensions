//! Unit tests for `fg_topology::native_refs` cache invalidation and linked-worktree `ORIG_HEAD`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fg_core::{Oid, RefStore};
use fg_native::{LayoutMode, RefRecord, RepoDocument};

use crate::DiskRefStore;

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fg_topology_native_refs_{label}_{}_{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp test dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_ref_cache_invalidates_on_same_size_external_trailer_change() {
    let dir = TestDir::new("cache_trailer");
    let common_dir = dir.path().join(".taxis");
    std::fs::create_dir_all(&common_dir).expect("mkdir .taxis");
    let container = fg_native::container_path(&common_dir);

    let oid_a = Oid::from_bytes([0x11; 20]);
    let oid_b = Oid::from_bytes([0x22; 20]);
    let mut doc = RepoDocument::for_new_repository(LayoutMode::Dev).expect("doc");
    doc.refs
        .upsert(RefRecord {
            name: "refs/heads/main".to_owned(),
            oid: oid_a,
            peeled: None,
        })
        .expect("upsert a");
    doc.save_atomic(&container).expect("save a");
    let size_a = std::fs::metadata(&container).expect("meta a").len();

    let reader = DiskRefStore::new(&common_dir);
    assert_eq!(
        reader
            .native_resolve_name(&container, "refs/heads/main")
            .expect("read a"),
        Some(oid_a)
    );

    // External writer updates the same ref with an equal-length OID (identical file size,
    // potentially identical Windows 15.6 ms mtime) without notifying `reader`.
    let external = DiskRefStore::new(&common_dir);
    external
        .update_ref("refs/heads/main", &oid_b, Some(&oid_a))
        .expect("external update");
    let size_b = std::fs::metadata(&container).expect("meta b").len();
    assert_eq!(size_a, size_b, "container size should remain identical");

    assert_eq!(
        reader
            .native_resolve_name(&container, "refs/heads/main")
            .expect("read b"),
        Some(oid_b),
        "trailer-keyed cache must immediately observe external same-size update"
    );
}

#[test]
fn linked_worktree_orig_head_is_isolated_from_shared_container() {
    let dir = TestDir::new("linked_orig_head");
    let common_dir = dir.path().join(".taxis");
    let linked_dir = common_dir.join("worktrees").join("wt-1");
    std::fs::create_dir_all(&linked_dir).expect("mkdir linked");
    std::fs::write(linked_dir.join("commondir"), "../..\n").expect("write commondir");
    let container = fg_native::container_path(&common_dir);
    let doc = RepoDocument::for_new_repository(LayoutMode::Dev).expect("doc");
    doc.save_atomic(&container).expect("save doc");

    let main_store = DiskRefStore::new(&common_dir);
    let linked_store = DiskRefStore::new(&linked_dir);

    let main_orig = Oid::from_bytes([0xaa; 20]);
    let linked_orig = Oid::from_bytes([0xbb; 20]);

    main_store
        .write_orig_head(&main_orig)
        .expect("write main orig");
    assert_eq!(
        main_store
            .native_resolve_name(&container, "ORIG_HEAD")
            .expect("resolve main"),
        Some(main_orig)
    );
    assert_eq!(
        linked_store
            .native_resolve_name(&container, "ORIG_HEAD")
            .expect("resolve linked absent"),
        None,
        "linked worktree must not inherit main worktree ORIG_HEAD"
    );

    linked_store
        .write_orig_head(&linked_orig)
        .expect("write linked orig");
    assert!(linked_dir.join("ORIG_HEAD").is_file());
    assert_eq!(
        linked_store
            .native_resolve_name(&container, "ORIG_HEAD")
            .expect("resolve linked"),
        Some(linked_orig)
    );
    assert_eq!(
        main_store
            .native_resolve_name(&container, "ORIG_HEAD")
            .expect("main orig preserved"),
        Some(main_orig),
        "linked worktree ORIG_HEAD write must not clobber shared repo.txc ORIG_HEAD"
    );
}

#[test]
fn write_symbolic_ref_stores_natively_in_refs_without_polluting_conf() {
    let dir = TestDir::new("native_symref");
    let common_dir = dir.path().join(".taxis");
    std::fs::create_dir_all(&common_dir).expect("mkdir .taxis");
    let container = fg_native::container_path(&common_dir);

    let tip = Oid::from_bytes([0x55; 20]);
    let mut doc = RepoDocument::for_new_repository(LayoutMode::Dev).expect("doc");
    doc.refs
        .upsert(RefRecord {
            name: "refs/remotes/origin/main".to_owned(),
            oid: tip,
            peeled: None,
        })
        .expect("upsert remote main");
    doc.save_atomic(&container).expect("save doc");

    let store = DiskRefStore::new(&common_dir);
    store
        .write_symbolic_ref("refs/remotes/origin/HEAD", "refs/remotes/origin/main")
        .expect("write symbolic ref");

    assert_eq!(
        store
            .read_symbolic_ref("refs/remotes/origin/HEAD")
            .expect("read symbolic ref")
            .as_deref(),
        Some("refs/remotes/origin/main")
    );
    assert_eq!(
        store
            .native_resolve_name(&container, "refs/remotes/origin/HEAD")
            .expect("resolve symbolic ref"),
        Some(tip)
    );

    let reloaded = RepoDocument::load(&container).expect("reload container");
    assert_eq!(
        reloaded.refs.get_symbolic("refs/remotes/origin/HEAD"),
        Some("refs/remotes/origin/main")
    );
    assert!(
        reloaded
            .conf
            .entries()
            .iter()
            .all(|entry| entry.section != "symref"),
        "CONF must not accumulate symref entries on native writes"
    );
}
