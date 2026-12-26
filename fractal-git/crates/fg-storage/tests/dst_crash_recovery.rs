//! Deterministic Simulation Testing (DST) for WAL torn tails, bit-flips, TAXC atomic renames,
//! and multi-thread `ContainerFileLock` durability.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use fg_core::models::Oid;
use fg_native::{
    delta_log_path, ContainerFileLock, ContainerReader, LayoutMode, MutationOutcome, RefRecord,
    RepoDocument, DELTA_COMPACT_MAX_FRAMES,
};
use fg_storage::wal_journal::{WalJournal, WalRecord, WAL_FRAME_HEADER_LEN};

static DST_SEQ: AtomicU64 = AtomicU64::new(1);

struct SimRng(u64);

impl SimRng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

struct CrashSimHarness {
    root: PathBuf,
}

impl CrashSimHarness {
    fn new(label: &str) -> Self {
        let seq = DST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("taxis_dst_{label}_{}_{}", std::process::id(), seq));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create DST sandbox root");
        Self { root }
    }
}

impl Drop for CrashSimHarness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn oid_from_u64(v: u64) -> Oid {
    let mut raw = [0u8; 20];
    raw[..8].copy_from_slice(&v.to_le_bytes());
    Oid::from_bytes(raw)
}

#[test]
fn dst_wal_torn_tail_and_bitflip_across_200_seeds() {
    for seed in 1..=200u64 {
        let mut rng = SimRng::new(seed);
        let harness = CrashSimHarness::new("wal");
        let wal_path = harness.root.join("ops.wal");
        let journal = WalJournal::open(&wal_path).expect("open wal");

        let count = ((rng.next_u64() % 6) + 2) as usize;
        let mut records = Vec::with_capacity(count);
        let mut frame_end_offsets = Vec::with_capacity(count);
        for idx in 0..count {
            let rec = match idx % 3 {
                0 => WalRecord::BeginTx {
                    tx_id: format!("tx-{seed}-{idx}"),
                    timestamp_ms: 1_700_000_000_000 + (seed as i64) * 100 + idx as i64,
                },
                1 => WalRecord::StageFile {
                    tx_id: format!("tx-{seed}-{}", idx.saturating_sub(1)),
                    path: format!("src/mod_{idx}/file_{seed}.rs"),
                    oid: oid_from_u64(seed * 1000 + idx as u64),
                },
                _ => WalRecord::CommitTx {
                    tx_id: format!("tx-{seed}-{}", idx.saturating_sub(2)),
                    commit_oid: oid_from_u64(seed * 2000 + idx as u64),
                },
            };
            journal.append(&rec).expect("append wal");
            records.push(rec);
            let cur_len = fs::metadata(&wal_path).expect("wal meta").len() as usize;
            frame_end_offsets.push(cur_len);
        }

        let intact_bytes = fs::read(&wal_path).expect("read intact wal");
        let tear_bytes = ((rng.next_u64() % 18) + 1) as usize;
        let truncated_len = intact_bytes.len().saturating_sub(tear_bytes);
        let torn_bytes = intact_bytes[..truncated_len].to_vec();
        if torn_bytes.len() < intact_bytes.len() {
            fs::write(&wal_path, &torn_bytes).expect("inject torn tail");
            let replay = journal.replay().expect("torn tail must recover cleanly");
            assert!(
                replay.records.len() < records.len() && replay.had_torn_tail(),
                "seed={seed}: expected torn tail detection"
            );
            assert_eq!(replay.records, records[..replay.records.len()]);
        }

        // Append an incomplete trailing header right after an intact frame boundary and confirm safe discard.
        let boundary_end = frame_end_offsets[records.len() - 2];
        let mut torn_after_boundary = intact_bytes[..boundary_end].to_vec();
        torn_after_boundary.extend_from_slice(&[0x54, 0x41, 0x58, 0x57, 0x20, 0x00, 0x00]);
        fs::write(&wal_path, &torn_after_boundary).expect("write torn tail after boundary");
        let replay2 = journal.replay().expect("torn tail after boundary recovers");
        assert!(replay2.had_torn_tail());
        assert_eq!(replay2.records, records[..records.len() - 1]);

        // Single-bit corruption inside first complete frame payload MUST fail closed.
        let mut corrupted = intact_bytes.clone();
        if corrupted.len() > WAL_FRAME_HEADER_LEN + 2 {
            let flip_idx = WAL_FRAME_HEADER_LEN + 1;
            corrupted[flip_idx] ^= 0x01;
            fs::write(&wal_path, &corrupted).expect("inject interior bitflip");
            assert!(
                journal.replay().is_err(),
                "seed={seed}: interior CRC mismatch must fail closed"
            );
        }
    }
}

#[test]
fn dst_container_atomic_mutations_survive_stale_tmp_and_concurrent_locks() {
    let harness = CrashSimHarness::new("txc");
    let txc_path = harness.root.join("repo.txc");
    let initial = RepoDocument::for_new_repository(LayoutMode::Dev).expect("doc");
    initial.publish_new(&txc_path).expect("publish");

    // Simulate a crashed writer leaving a truncated `.tmp` alongside `repo.txc`.
    let tmp_path = txc_path.with_extension("txc.tmp");
    {
        let mut tmp_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)
            .expect("create stale tmp");
        tmp_file
            .write_all(b"TAXC_CORRUPTED_PARTIAL")
            .expect("write");
    }

    let doc_before = RepoDocument::load(&txc_path).expect("load ignores stale tmp");
    assert_eq!(doc_before.refs.len(), 0);

    // Concurrent lock contention across worker threads must serialize cleanly without corruption.
    let workers = 4usize;
    let per_worker = 8usize;
    std::thread::scope(|scope| {
        for worker_id in 0..workers {
            let path_ref = &txc_path;
            scope.spawn(move || {
                for step in 0..per_worker {
                    let ref_name = format!("refs/heads/dst_w{worker_id}_{step}");
                    let oid = oid_from_u64((worker_id * 100 + step + 10) as u64);
                    RepoDocument::mutate_sections_atomic(path_ref, |txn| {
                        txn.refs_mut()?.upsert(RefRecord {
                            name: ref_name,
                            oid,
                            peeled: None,
                        })?;
                        Ok(MutationOutcome::Commit(()))
                    })
                    .expect("atomic section mutation");
                }
            });
        }
    });

    let lock_path = txc_path.with_extension("txc.lock");
    let _lock = ContainerFileLock::acquire(&lock_path, 5_000).expect("acquire final lock");
    let reader = ContainerReader::open(&txc_path).expect("full CRC check after concurrency");
    assert!(reader.section_count() >= 7);
    drop(_lock);

    let final_doc = RepoDocument::load(&txc_path).expect("reload final doc");
    assert_eq!(final_doc.refs.len(), workers * per_worker);
}

#[test]
fn dst_taxd_hot_append_torn_tail_and_fold_compaction() {
    let harness = CrashSimHarness::new("taxd");
    let txc_path = harness.root.join("repo.txc");
    let txd_path = delta_log_path(&txc_path);
    let initial = RepoDocument::for_new_repository(LayoutMode::Dev).expect("doc");
    initial.publish_new(&txc_path).expect("publish");

    let base_snapshot = fs::read(&txc_path).expect("read base txc");
    assert!(!txd_path.exists());

    // First hot mutation appends to repo.txd without rewriting repo.txc.
    for step in 0..5u64 {
        RepoDocument::mutate_sections_atomic(&txc_path, |txn| {
            txn.refs_mut()?.upsert(RefRecord {
                name: format!("refs/heads/hot_{step:02}"),
                oid: oid_from_u64(500 + step),
                peeled: None,
            })?;
            Ok(MutationOutcome::Commit(()))
        })
        .expect("hot append");
    }
    assert!(txd_path.is_file(), "hot mutations must create repo.txd");
    assert_eq!(
        fs::read(&txc_path).expect("base unchanged"),
        base_snapshot,
        "repo.txc must remain byte-identical during hot appends"
    );
    assert_eq!(RepoDocument::load(&txc_path).expect("reload").refs.len(), 5);

    // Inject torn tail on repo.txd and verify earlier frames survive and next write repairs tail.
    let txd_bytes = fs::read(&txd_path).expect("read txd");
    fs::write(&txd_path, &txd_bytes[..txd_bytes.len().saturating_sub(7)]).expect("torn txd");
    let after_tear = RepoDocument::load(&txc_path).expect("load recovers from torn txd");
    assert_eq!(after_tear.refs.len(), 4);

    // Drive through compaction threshold: after frame 64 is appended, the 65th hot mutation
    // folds all prior overlays back into repo.txc and cleans up repo.txd.
    let mut observed_compaction = false;
    let target_total = DELTA_COMPACT_MAX_FRAMES + 4;
    for step in 4..target_total {
        let had_txd_before = txd_path.exists();
        RepoDocument::mutate_sections_atomic(&txc_path, |txn| {
            txn.refs_mut()?.upsert(RefRecord {
                name: format!("refs/heads/compact_{step:03}"),
                oid: oid_from_u64(1000 + step as u64),
                peeled: None,
            })?;
            Ok(MutationOutcome::Commit(()))
        })
        .expect("hot mutation triggers fold");
        if had_txd_before && !txd_path.exists() {
            observed_compaction = true;
        }
    }
    assert!(
        observed_compaction,
        "repo.txd must fold back into repo.txc and clean up at threshold"
    );
    let compacted_doc = RepoDocument::load(&txc_path).expect("load folded doc");
    assert_eq!(compacted_doc.refs.len(), target_total);
    let _reader = ContainerReader::open(&txc_path).expect("strict open after fold");
}
