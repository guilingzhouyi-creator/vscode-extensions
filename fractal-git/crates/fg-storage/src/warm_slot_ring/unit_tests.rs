use std::fs;

use fg_core::models::{FileMode, Oid};
use fg_core::traits::OdbStore;
use tempfile::TempDir;

use super::{RecycleSlotMeta, SlotManifestEntry, WarmSlotIndex, WarmSlotRing};
use crate::LooseOdb;

#[test]
fn slot_index_crc_roundtrip_and_best_overlap_selection() {
    let tmp = TempDir::new().expect("tempdir");
    let idx_path = tmp.path().join("slots.txm");
    let mut ring_idx = WarmSlotIndex::empty(4);
    let oid_a = Oid::from_bytes([1u8; 20]);
    let oid_b = Oid::from_bytes([2u8; 20]);
    let oid_c = Oid::from_bytes([3u8; 20]);

    ring_idx.slots.push(super::WarmSlotRecord {
        slot_id: 1,
        base_tree_oid: oid_a,
        scope_hash: 10,
        mode_discriminant: 1,
        last_used_epoch: 100,
        manifest: vec![SlotManifestEntry {
            rel_path: "a.rs".to_owned(),
            oid: oid_a,
            mode: FileMode::RegularFile,
            size: 10,
            in_scope: true,
        }],
    });
    ring_idx.slots.push(super::WarmSlotRecord {
        slot_id: 2,
        base_tree_oid: oid_b,
        scope_hash: 20,
        mode_discriminant: 1,
        last_used_epoch: 105,
        manifest: vec![
            SlotManifestEntry {
                rel_path: "a.rs".to_owned(),
                oid: oid_a,
                mode: FileMode::RegularFile,
                size: 10,
                in_scope: true,
            },
            SlotManifestEntry {
                rel_path: "b.rs".to_owned(),
                oid: oid_b,
                mode: FileMode::RegularFile,
                size: 12,
                in_scope: false,
            },
        ],
    });
    ring_idx.save_atomic(&idx_path).expect("save slots.txm");
    let loaded = WarmSlotIndex::load_verified(&idx_path).expect("load slots.txm");
    let chosen = loaded.select_best_slot_index(
        oid_c,
        99,
        &[
            ("a.rs".to_owned(), oid_a, true),
            ("b.rs".to_owned(), oid_b, true),
        ],
    );
    assert_eq!(chosen, Some(1));

    let mut corrupted = fs::read(&idx_path).expect("read");
    corrupted[24] ^= 0xff;
    fs::write(&idx_path, corrupted).expect("write bad");
    assert!(WarmSlotIndex::load_verified(&idx_path).is_err());
}

#[test]
fn recycle_sanitizes_untracked_secrets_dirty_files_and_evicts_oldest() {
    let tmp = TempDir::new().expect("tempdir");
    let ring = WarmSlotRing::open(tmp.path().join("warm"), 1);

    let clean_bytes = b"pub fn clean() {}\n";
    let odb = LooseOdb::new(tmp.path());
    let clean_oid = odb.write_object("blob", clean_bytes).expect("oid");

    for round in 1..=2u64 {
        let wt = tmp.path().join(format!("wt_{round}"));
        fs::create_dir_all(wt.join("src")).expect("mkdir");
        fs::write(wt.join(".taxis"), b"gitdir: ../projections/wt\n").expect("pointer");
        fs::write(wt.join(".env"), b"SECRET=leak").expect("secret");
        fs::write(wt.join("src/clean.rs"), clean_bytes).expect("clean");
        fs::write(wt.join("src/dirty.rs"), b"MUTATED_DIRTY").expect("dirty");
        let dirty_expected_oid = odb
            .write_object("blob", b"ORIGINAL_COMMITTED")
            .expect("orig oid");
        let expected = vec![
            SlotManifestEntry {
                rel_path: "src/clean.rs".to_owned(),
                oid: clean_oid,
                mode: FileMode::RegularFile,
                size: clean_bytes.len() as u64,
                in_scope: true,
            },
            SlotManifestEntry {
                rel_path: "src/dirty.rs".to_owned(),
                oid: dirty_expected_oid,
                mode: FileMode::RegularFile,
                size: 18,
                in_scope: true,
            },
        ];
        let slot_id = ring
            .recycle_worktree(
                &wt,
                RecycleSlotMeta {
                    base_tree_oid: clean_oid,
                    scope_hash: round,
                    mode_discriminant: 1,
                },
                &expected,
                true,
            )
            .expect("recycle")
            .expect("slot id");
        assert_eq!(slot_id, round);
        assert!(!wt.exists());
    }

    assert_eq!(ring.inspect_health().slot_count, 1);
    let claimed_dir = tmp.path().join("claimed");
    let claimed = ring
        .claim_best_slot(&claimed_dir, clean_oid, 99, &[])
        .expect("claim")
        .expect("some slot");
    assert_eq!(claimed.record.slot_id, 2);
    assert!(!claimed_dir.join(".env").exists());
    assert!(!claimed_dir.join(".taxis").exists());
    assert!(!claimed_dir.join("src/dirty.rs").exists());
    assert_eq!(claimed.record.manifest.len(), 1);
    assert_eq!(claimed.record.manifest[0].rel_path, "src/clean.rs");
}
