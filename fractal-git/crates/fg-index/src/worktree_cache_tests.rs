//! Unit tests for `WorktreeSidecarCache` (`TXWC` v2) and `IndexFingerprintInput`.

use super::{IndexFingerprintInput, WorktreeSidecarCache};
use crate::cache_tree::CacheTreeNode;
use crate::untracked_cache::{UntrDirRecord, UntrackedCache};
use fg_core::crc32c as crc32c_castagnoli;
use fg_core::models::Oid;
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_cache_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "fg_index_txwc_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    dir.join(name)
}

fn sample_input(oid: Oid) -> IndexFingerprintInput<'static> {
    IndexFingerprintInput {
        path: "src/lib.rs",
        mode: 0o100644,
        oid,
        size: 128,
        mtime_secs: 99,
        mtime_nanos: 1,
        ctime_secs: 100,
        ctime_nanos: 2,
        dev: 7,
        ino: 888,
        flags: 0,
    }
}

#[test]
fn crc32c_matches_castagnoli_vector() {
    assert_eq!(crc32c_castagnoli(b"123456789"), 0xE306_9283);
    assert_eq!(crc32c_castagnoli(b""), 0x0000_0000);
}

#[test]
fn fingerprint_changes_on_mode_ctime_dev_ino_or_flags_mutation() {
    let oid = Oid::from_bytes([0x42; 20]);
    let base = sample_input(oid);
    let base_fp = WorktreeSidecarCache::compute_index_fingerprint(&[base]);

    let mut chmod_entry = base;
    chmod_entry.mode = 0o100755;
    assert_ne!(
        base_fp,
        WorktreeSidecarCache::compute_index_fingerprint(&[chmod_entry])
    );

    let mut ctime_entry = base;
    ctime_entry.ctime_secs += 1;
    assert_ne!(
        base_fp,
        WorktreeSidecarCache::compute_index_fingerprint(&[ctime_entry])
    );

    let mut dev_entry = base;
    dev_entry.dev += 1;
    assert_ne!(
        base_fp,
        WorktreeSidecarCache::compute_index_fingerprint(&[dev_entry])
    );

    let mut ino_entry = base;
    ino_entry.ino += 1;
    assert_ne!(
        base_fp,
        WorktreeSidecarCache::compute_index_fingerprint(&[ino_entry])
    );

    let mut flags_entry = base;
    flags_entry.flags = 1;
    assert_ne!(
        base_fp,
        WorktreeSidecarCache::compute_index_fingerprint(&[flags_entry])
    );
}

#[test]
fn save_atomic_and_load_if_valid_fail_closed_checks() {
    let oid = Oid::from_bytes([0x42; 20]);
    let fp = WorktreeSidecarCache::compute_index_fingerprint(&[sample_input(oid)]);
    let mut tree = CacheTreeNode::new_root();
    tree.entry_count = 1;
    tree.tree_oid = Some(Oid::from_bytes([0x77; 20]));

    let mut dirs = BTreeMap::new();
    dirs.insert(
        "".to_owned(),
        UntrDirRecord {
            dir_mtime_secs: 500,
            dir_mtime_nanos: 10,
            local_gitignore_hash: [0; 32],
            local_gitignore_mtime_secs: 0,
            local_gitignore_mtime_nanos: 0,
            untracked_entries: vec!["temp.txt".to_owned()],
            subdirs: vec!["src".to_owned()],
            valid: true,
        },
    );
    let sidecar = WorktreeSidecarCache {
        bound_index_fingerprint: fp,
        monitor_instance_id: 0xDEAD_BEEF_CAFE_0001,
        last_fsmonitor_epoch: 42,
        cache_tree: Some(tree),
        untracked_cache: Some(UntrackedCache {
            fs_mtime_verified: true,
            global_exclude_hash: [0x11; 32],
            dirs,
        }),
    };

    let path = temp_cache_path("worktree.txw");
    sidecar.save_atomic(&path).expect("save_atomic");

    let loaded = WorktreeSidecarCache::load_if_valid(&path, &fp).expect("load_if_valid");
    assert_eq!(loaded, sidecar);

    let mut wrong_fp = fp;
    wrong_fp[0] ^= 0xFF;
    assert!(WorktreeSidecarCache::load_if_valid(&path, &wrong_fp).is_none());

    let mut bytes = fs::read(&path).expect("read");
    bytes[10] ^= 0x01;
    fs::write(&path, &bytes).expect("write corrupt");
    assert!(WorktreeSidecarCache::load_if_valid(&path, &fp).is_none());

    let _ = fs::remove_dir_all(path.parent().expect("parent"));
    assert!(WorktreeSidecarCache::load_if_valid(&path, &fp).is_none());
}

#[test]
fn compute_index_fingerprint_matches_reference_stream_across_algorithms() {
    use fg_core::models::HashAlgorithm;
    use fg_core::Sm3Hasher;

    let entries = [
        sample_input(Oid::from_bytes([0x11; 20])),
        IndexFingerprintInput {
            path: "crates/fg-index/src/worktree_cache.rs",
            oid: Oid::from_sha256([0x22; 32]),
            flags: 3,
            ..sample_input(Oid::ZERO)
        },
        IndexFingerprintInput {
            path: "README.md",
            oid: Oid::from_sm3([0x33; 32]),
            mode: 0o100755,
            ..sample_input(Oid::ZERO)
        },
    ];

    let mut expected = Sm3Hasher::new();
    expected.update(b"TXWC-INDX-FP-V2\0");
    expected.update(&(entries.len() as u64).to_le_bytes());
    for entry in &entries {
        expected.update(&(entry.path.len() as u32).to_le_bytes());
        expected.update(entry.path.as_bytes());
        expected.update(&entry.mode.to_le_bytes());
        let tag = match entry.oid.algorithm() {
            HashAlgorithm::Sha1 => 1u8,
            HashAlgorithm::Sha256 => 2u8,
            HashAlgorithm::Sm3 => 3u8,
            HashAlgorithm::Blake3 => 4u8,
        };
        expected.update(&[tag]);
        expected.update(entry.oid.as_slice());
        expected.update(&entry.size.to_le_bytes());
        expected.update(&entry.mtime_secs.to_le_bytes());
        expected.update(&entry.mtime_nanos.to_le_bytes());
        expected.update(&entry.ctime_secs.to_le_bytes());
        expected.update(&entry.ctime_nanos.to_le_bytes());
        expected.update(&entry.dev.to_le_bytes());
        expected.update(&entry.ino.to_le_bytes());
        expected.update(&[entry.flags]);
    }
    assert_eq!(
        WorktreeSidecarCache::compute_index_fingerprint(&entries),
        expected.finalize()
    );
}
