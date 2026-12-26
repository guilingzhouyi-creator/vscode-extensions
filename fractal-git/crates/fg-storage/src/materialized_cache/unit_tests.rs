use std::fs;

use fg_core::models::Oid;
use tempfile::TempDir;

use super::{
    same_volume, MaterializeOutcome, MaterializeTargetKind, MaterializedBlobPool, RingIndex,
};

fn test_oid(tag: u8) -> Oid {
    Oid::from_bytes([tag; 20])
}

#[test]
fn ring_index_roundtrip_and_sieve_eviction_work() {
    let tmp = TempDir::new().expect("tempdir");
    let idx_path = tmp.path().join("ring-index.txm");

    let mut ring = RingIndex::empty(100);
    assert!(ring
        .record_batch(&[(test_oid(1), 40), (test_oid(2), 40)], 1)
        .is_empty());
    // Touch oid(1) so it survives the upcoming eviction pass
    assert!(ring.record_batch(&[(test_oid(1), 40)], 2).is_empty());
    let evicted = ring.record_batch(&[(test_oid(3), 50)], 3);
    assert_eq!(evicted, vec![test_oid(2)]);
    assert!(ring.total_bytes() <= 100);

    ring.save_atomic(&idx_path).expect("save ring");
    let loaded = RingIndex::load_verified(&idx_path).expect("load ring");
    assert_eq!(loaded.entries.len(), 2);
    assert!(loaded.entries.iter().any(|e| e.oid == test_oid(1)));
    assert!(loaded.entries.iter().any(|e| e.oid == test_oid(3)));

    // Corrupt a byte inside payload and confirm fail-closed CRC32C rejection
    let mut raw = fs::read(&idx_path).expect("read raw");
    raw[25] ^= 0xff;
    fs::write(&idx_path, raw).expect("write corrupt");
    assert!(RingIndex::load_verified(&idx_path).is_err());
}

#[test]
fn pool_hit_miss_isolation_and_unlink_eviction_preserve_active_hardlinks() {
    let tmp = TempDir::new().expect("tempdir");
    let cache_dir = tmp.path().join("cache/blobs");
    let wt1 = tmp.path().join("wt1");
    let wt2 = tmp.path().join("wt2");
    fs::create_dir_all(&wt1).expect("wt1");
    fs::create_dir_all(&wt2).expect("wt2");

    assert!(same_volume(&cache_dir, &wt1));

    let pool = MaterializedBlobPool::open(cache_dir.clone(), 120);
    let oid_a = test_oid(0xaa);
    let oid_b = test_oid(0xbb);
    let payload_a = vec![b'A'; 70];
    let payload_b = vec![b'B'; 70];

    let ghost1 = wt1.join("ghost_a.txt");
    let (out1, cached1) = pool
        .populate_and_materialize(
            &oid_a,
            &payload_a,
            &ghost1,
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("populate a");
    assert_eq!(out1, MaterializeOutcome::MissPopulated);
    assert!(cached1);
    pool.commit_ring_batch(&[(oid_a, payload_a.len() as u64)])
        .expect("commit a");

    // Second projection hits CAS directly without reading ODB:
    // writable file MUST NOT share writable inode with cached CAS blob or ghost1.
    let edit2 = wt2.join("edit_a.txt");
    let hit = pool
        .materialize_if_present(&oid_a, &edit2, MaterializeTargetKind::WritableInScope)
        .expect("hit writable");
    assert!(matches!(
        hit,
        MaterializeOutcome::HitCopy | MaterializeOutcome::HitReflink
    ));
    fs::write(&edit2, b"MUTATED_BY_AGENT").expect("mutate edit2");
    assert_eq!(fs::read(&ghost1).expect("read ghost1"), payload_a);
    assert_eq!(
        fs::read(pool.blob_path(&oid_a)).expect("read cas a"),
        payload_a
    );

    // Populating oid_b exceeds 120B budget and evicts oid_a via unlink only.
    // ghost1 MUST keep intact bytes via preserved inode even after oid_a is unlinked from cache.
    let ghost2 = wt2.join("ghost_b.txt");
    let _ = pool
        .populate_and_materialize(
            &oid_b,
            &payload_b,
            &ghost2,
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("populate b");
    let evicted = pool
        .commit_ring_batch(&[(oid_b, payload_b.len() as u64)])
        .expect("commit b");
    assert_eq!(evicted, 1);
    assert!(!pool.blob_path(&oid_a).exists());
    assert_eq!(
        fs::read(&ghost1).expect("ghost1 survives unlink"),
        payload_a
    );

    let health = pool.inspect_health();
    assert!(health.healthy);
    assert_eq!(health.entries, 1);

    let prune = pool.prune_all().expect("prune");
    assert!(prune.entries_removed >= 1);
    assert!(!pool.blob_path(&oid_b).exists());
}

#[test]
fn oversize_and_corrupt_ring_index_recover_cleanly() {
    let tmp = TempDir::new().expect("tempdir");
    let cache_dir = tmp.path().join("cache/blobs");
    let wt = tmp.path().join("wt");
    fs::create_dir_all(&wt).expect("wt");

    let pool = MaterializedBlobPool::open(cache_dir.clone(), 64);
    let oid = test_oid(0xcc);
    let dst = wt.join("oversize.bin");
    let (outcome, should_commit) = pool
        .populate_and_materialize(
            &oid,
            &[0x55; 128],
            &dst,
            MaterializeTargetKind::WritableInScope,
        )
        .expect("oversize");
    assert_eq!(outcome, MaterializeOutcome::BypassedOversize);
    assert!(!should_commit);
    assert_eq!(fs::read(&dst).expect("read dst"), vec![0x55; 128]);
    assert!(!pool.blob_path(&oid).exists());

    fs::create_dir_all(&cache_dir).expect("cache dir");
    fs::write(cache_dir.join("ring-index.txm"), b"CORRUPT").expect("write bad index");
    let bad_health = pool.inspect_health();
    assert!(!bad_health.healthy);

    let small_oid = test_oid(0xdd);
    let small_dst = wt.join("small.txt");
    let _ = pool
        .populate_and_materialize(
            &small_oid,
            b"small-ok",
            &small_dst,
            MaterializeTargetKind::WritableInScope,
        )
        .expect("populate small");
    pool.commit_ring_batch(&[(small_oid, 8)])
        .expect("commit recovers corrupt ring");
    assert!(pool.inspect_health().healthy);
}
