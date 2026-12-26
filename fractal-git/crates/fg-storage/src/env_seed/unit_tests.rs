//! Unit tests for `fg_storage::env_seed`.

use std::fs;
use std::io::ErrorKind;

use tempfile::TempDir;

use super::codec::EnvSeedIndex;
use super::EnvSeedStore;
use crate::warm_slot_ring::remove_slot_tree_safe;

#[test]
fn env_seed_create_mount_and_safe_worktree_removal() {
    let sandbox = TempDir::new().expect("sandbox");
    let common_dir = sandbox.path().join(".taxis");
    let source_dir = sandbox.path().join("src_node_modules");
    fs::create_dir_all(source_dir.join("pkg-a")).expect("mkdir pkg-a");
    fs::write(source_dir.join("pkg-a/index.js"), b"module.exports = 42;\n").expect("write js");

    let store = EnvSeedStore::open_for_repo(&common_dir);
    let lock_bytes = b"{\"lockfileVersion\":3,\"name\":\"demo\"}\n";
    let record = store
        .create_seed("node", lock_bytes, &source_dir, "node_modules")
        .expect("create seed");
    assert!(record.seed_id.starts_with("node-"));
    assert_eq!(record.total_bytes, 21);

    let wt_dir = sandbox.path().join("wt-agent-1");
    fs::create_dir_all(wt_dir.join("src")).expect("mkdir wt src");
    let tracked = vec!["src/lib.rs".to_owned(), "package.json".to_owned()];

    let outcome = store
        .mount_seed(&record.seed_id, &wt_dir, None, false, &tracked)
        .expect("mount seed");
    assert_eq!(outcome.mount_rel_path, "node_modules");
    let mounted_file = wt_dir.join("node_modules/pkg-a/index.js");
    assert_eq!(
        fs::read_to_string(&mounted_file).expect("read mounted"),
        "module.exports = 42;\n"
    );

    remove_slot_tree_safe(&wt_dir).expect("remove worktree safely");
    assert!(!wt_dir.exists());

    let canonical_payload = common_dir
        .join("cache/env-seeds/payloads")
        .join(&record.seed_id)
        .join("pkg-a/index.js");
    assert_eq!(
        fs::read_to_string(&canonical_payload).expect("payload preserved"),
        "module.exports = 42;\n"
    );
}

#[test]
fn env_seed_refuses_tracked_path_collisions_and_detects_crc_corruption() {
    let sandbox = TempDir::new().expect("sandbox");
    let common_dir = sandbox.path().join(".taxis");
    let source_dir = sandbox.path().join("cargo_target");
    fs::create_dir_all(&source_dir).expect("mkdir target");
    fs::write(source_dir.join("marker.txt"), b"ok").expect("write marker");

    let store = EnvSeedStore::open_for_repo(&common_dir);
    let record = store
        .create_seed("cargo", b"Cargo.lock v3", &source_dir, "target/debug")
        .expect("create cargo seed");

    let wt_dir = sandbox.path().join("wt-2");
    fs::create_dir_all(&wt_dir).expect("mkdir wt-2");
    let tracked = vec!["target/debug/tracked.txt".to_owned()];
    let err = store
        .mount_seed(&record.seed_id, &wt_dir, None, false, &tracked)
        .expect_err("must refuse collision");
    assert_eq!(err.kind(), ErrorKind::PermissionDenied);

    let index_path = common_dir.join("cache/env-seeds/seeds.txm");
    let mut raw = fs::read(&index_path).expect("read index");
    raw[0] ^= 0xff;
    fs::write(&index_path, &raw).expect("corrupt index");
    let health = store.inspect_health();
    assert!(health.index_corrupt);
    assert!(EnvSeedIndex::decode_verified(&raw).is_err());

    let pruned = store.prune_all().expect("prune all");
    assert!(pruned.freed_bytes >= 2);
}
