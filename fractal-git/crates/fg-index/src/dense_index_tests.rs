use std::collections::BTreeMap;

use fg_core::models::{FileMode, IndexStage, Oid};

use super::{ConflictSparseSet, DenseIndexColumns, GermanPathView};
use crate::entry::StagingEntry;

fn oid_from(seed: u64) -> Oid {
    let mut raw = [0u8; 20];
    raw[..8].copy_from_slice(&seed.to_le_bytes());
    Oid::from_bytes(raw)
}

#[test]
fn german_path_view_size_and_order_parity() {
    assert_eq!(std::mem::size_of::<GermanPathView>(), 16);
    let mut arena = Vec::new();
    let samples = [
        "",
        "a",
        "ab",
        "a.rs",
        "src/lib.rs",
        "0123456789ab",
        "0123456789abc",
        "crates/fg-index/src/dense_index.rs",
        "crates/核心模块/文件.rs",
    ];
    let views: Vec<GermanPathView> = samples
        .iter()
        .map(|s| GermanPathView::from_str(&mut arena, s).expect("from_str"))
        .collect();
    for (i, sa) in samples.iter().enumerate() {
        assert_eq!(views[i].as_str(&arena), *sa);
        for (j, sb) in samples.iter().enumerate() {
            assert_eq!(views[i].cmp_str(&arena, sb), sa.cmp(sb));
            assert_eq!(views[i].cmp_views(&views[j], &arena), sa.cmp(sb));
        }
    }
}

#[test]
fn dense_index_matches_btreemap_across_mixed_mutations_and_compaction() {
    let mut dense = DenseIndexColumns::new();
    let mut reference: BTreeMap<String, (FileMode, Oid, bool)> = BTreeMap::new();
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;

    let steps = if cfg!(miri) { 120u64 } else { 1200u64 };
    let check_stride = if cfg!(miri) { 29u64 } else { 97u64 };
    for step in 0..steps {
        rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let key_idx = (rng >> 32) % 260;
        let path = if key_idx.is_multiple_of(3) {
            format!("short_{key_idx:03}")
        } else {
            format!("crates/sub_{}/deep_path_entry_{key_idx:03}.rs", key_idx % 7)
        };
        if step.is_multiple_of(5) {
            let removed_ref = reference.remove(&path).is_some();
            let removed_dense = dense.remove_key(&path);
            assert_eq!(removed_dense, removed_ref, "remove mismatch at step {step}");
        } else {
            let is_sparse = key_idx.is_multiple_of(11);
            let mode = if is_sparse {
                FileMode::Directory
            } else {
                FileMode::RegularFile
            };
            let oid = oid_from(step + 1);
            dense
                .upsert_key(&path, mode, oid, is_sparse)
                .expect("upsert");
            reference.insert(path, (mode, oid, is_sparse));
        }

        if step % check_stride == 0 {
            assert_eq!(dense.len(), reference.len());
            let iter = dense.iter();
            assert_eq!(iter.len(), reference.len());
            for (actual, (exp_key, (exp_mode, exp_oid, exp_sparse))) in iter.zip(reference.iter()) {
                assert_eq!(actual.path_key, exp_key.as_str());
                assert_eq!(actual.mode, *exp_mode);
                assert_eq!(actual.oid, *exp_oid);
                assert_eq!(actual.is_sparse_dir, *exp_sparse);
            }
        }
    }

    dense.compact();
    assert_eq!(dense.len(), reference.len());
    for (exp_key, (exp_mode, exp_oid, exp_sparse)) in &reference {
        let got = dense.get_key(exp_key).expect("present after compact");
        assert_eq!(got.mode, *exp_mode);
        assert_eq!(got.oid, *exp_oid);
        assert_eq!(got.is_sparse_dir, *exp_sparse);
    }
}

#[test]
fn conflict_sparse_set_tracks_and_clears_slots() {
    let mut sparse = ConflictSparseSet::new();
    assert!(sparse.is_empty());
    let entry = StagingEntry::with_stage(
        "crates/mod/conflict_file.rs",
        FileMode::RegularFile,
        oid_from(7),
        IndexStage::Ours,
    );
    sparse
        .record_stage("crates/mod/conflict_file.rs", &entry)
        .expect("record");
    assert_eq!(sparse.len(), 1);
    assert!(sparse.get("crates/mod/conflict_file.rs").is_some());
    assert!(sparse.remove("crates/mod/conflict_file.rs"));
    assert!(sparse.is_empty());
}
