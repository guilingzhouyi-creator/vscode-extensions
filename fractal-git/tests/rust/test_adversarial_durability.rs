//! Module: tests::test_adversarial_durability — Adversarial Verification for FastCDC & WAL Durability
//! File Path: tests/rust/test_adversarial_durability.rs
//! Architecture Role: Empirically challenges and falsifies claims regarding:
//!   1. FastCDC Boundary Healing, Shift Invariance, and >= 70% Chunk Reuse under apply_edits
//!   2. Crash-Safe WAL Frame Durability, Torn-Tail Recovery, and Asynchronous CAS Writeback
//!
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001, FGT-ALG-001.

use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

use fg_native::{ContainerView, NativeError};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use fractal_git::algorithms::cdc::apply_edits::{apply_edits, EditOp};
use fractal_git::algorithms::cdc::FastCdcChunker;
use fractal_git::algorithms::succinct::EliasFano;
use fractal_git::core::models::{compute_object_oid, FileMode, ObjectKind, Oid};
use fractal_git::storage::backends::idx_writer::IdxWriter;
use fractal_git::storage::backends::pack_writer::PackEntryMeta;
use fractal_git::storage::backends::OdbRouter;
use fractal_git::storage::cas_backend::CasBackend;
use fractal_git::storage::wal_journal::{WalJournal, WalRecord};
use fractal_git::{
    CanonicalMergeResult, FractalError, GitTree, GitTreeEntry, GitTreeRef, PacketLine,
    ThreeWayMerge,
};
use sha1::{Digest, Sha1};
use std::io::Write;

fn temp_adversarial_dir(prefix: &str) -> TempDir {
    let base = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("target")
        .join("test_tmp");
    let _ = fs::create_dir_all(&base);
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(&base)
        .or_else(|_| tempfile::tempdir())
        .expect("create temp dir")
}

#[test]
fn test_adversarial_fastcdc_boundary_healing_and_reuse_stress() {
    let chunker = FastCdcChunker::new(512, 2048, 8192);

    // Generate a realistic 64 KB source file with repetitive identifiers and functions
    let mut file_content = String::with_capacity(64 * 1024);
    file_content.push_str("//! Adversarial stress test payload for FastCDC boundary healing.\n");
    for i in 0..1200 {
        file_content.push_str(&format!(
            "pub fn service_endpoint_{i}(token: u64) -> Result<u64, ()> {{ Ok(token.wrapping_add({i})) }}\n"
        ));
    }
    let original_bytes = file_content.as_bytes();
    let original_chunks = chunker.chunk(original_bytes);
    assert!(
        original_chunks.len() >= 10,
        "Original file should produce >= 10 chunks"
    );

    // Case A: Shift insertion at offset 100 (prefix byte insertion shifting all downstream offsets)
    let shift_insert = b"// INJECTED PADDING PREFIX HEADER LINE FORCING BYTE SHIFTS\n";
    let edit_shift = vec![EditOp::new(100, 0, shift_insert)];
    let shift_chunks = apply_edits(&chunker, original_bytes, &original_chunks, &edit_shift)
        .expect("apply shift edit");

    let mut shift_reused = 0;
    for sc in &shift_chunks {
        if original_chunks.iter().any(|oc| oc.oid == sc.oid) {
            shift_reused += 1;
        }
    }
    let shift_reuse_pct = (shift_reused as f64 / shift_chunks.len() as f64) * 100.0;
    assert!(
        shift_reuse_pct >= 70.0,
        "ADVERSARIAL CHALLENGE: FastCDC boundary healing under shift insertion must achieve >= 70% reuse (got {:.1}%)",
        shift_reuse_pct
    );

    // Case B: In-place middle block edit (middle function rewritten)
    let mid_offset = original_bytes.len() / 2;
    let edit_mid = vec![EditOp::new(
        mid_offset,
        120,
        b"// COMPLETELY OVERWRITTEN FUNCTION BODY IMPLEMENTATION FOR VERIFICATION TEST\n",
    )];
    let mid_chunks =
        apply_edits(&chunker, original_bytes, &original_chunks, &edit_mid).expect("apply mid edit");

    let mut mid_reused = 0;
    for mc in &mid_chunks {
        if original_chunks.iter().any(|oc| oc.oid == mc.oid) {
            mid_reused += 1;
        }
    }
    let mid_reuse_pct = (mid_reused as f64 / mid_chunks.len() as f64) * 100.0;
    assert!(
        mid_reuse_pct >= 80.0,
        "ADVERSARIAL CHALLENGE: In-place localized edit must achieve >= 80% reuse (got {:.1}%)",
        mid_reuse_pct
    );
}

#[test]
fn test_adversarial_wal_frame_durability_and_torn_tail_crash_recovery() {
    let tmp = temp_adversarial_dir("wal_durability");
    let test_dir = tmp.path();
    let wal_path = test_dir.join("durability.wal");

    // 1. Write 3 valid transactional commit records to WAL
    let fake_oid_1 = Oid::from_bytes([0x11; 20]);
    let fake_oid_2 = Oid::from_bytes([0x22; 20]);
    let fake_oid_3 = Oid::from_bytes([0x33; 20]);

    {
        let wal = WalJournal::open(&wal_path).expect("open wal");
        wal.append(&WalRecord::CommitTx {
            tx_id: "tx-durability-01".into(),
            commit_oid: fake_oid_1,
        })
        .expect("append 1");
        wal.append(&WalRecord::CommitTx {
            tx_id: "tx-durability-02".into(),
            commit_oid: fake_oid_2,
        })
        .expect("append 2");
        wal.append(&WalRecord::CommitTx {
            tx_id: "tx-durability-03".into(),
            commit_oid: fake_oid_3,
        })
        .expect("append 3");
    }

    // 2. Simulate torn-tail write (append 7 garbage bytes representing sudden power loss during write)
    {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&wal_path)
            .expect("open wal for corruption");
        file.write_all(b"CORRUPT").expect("write torn tail");
        file.sync_all().expect("sync");
    }

    // 3. Replay WAL: Crash recovery must recover all 3 valid transactions without failing
    let recovered_wal = WalJournal::open(&wal_path).expect("reopen torn wal");
    let replay = recovered_wal.replay().expect("replay torn wal");

    assert_eq!(
        replay.records.len(),
        3,
        "WAL crash recovery must restore exactly 3 complete transactions"
    );
    assert_eq!(
        replay.discarded_tail_bytes, 7,
        "WAL recovery must identify 7 discarded torn-tail bytes"
    );

    // 4. Verify Asynchronous CAS Writeback can persist recovered payloads
    let cas = CasBackend::without_cache(test_dir.join("cas"));
    let sample_payload = b"Sample durable Git object content written asynchronously";
    let persisted_oid = cas
        .put_block(ObjectKind::Blob, sample_payload)
        .expect("cas writeback");
    let expected_oid = compute_object_oid(ObjectKind::Blob, sample_payload);
    assert_eq!(
        persisted_oid, expected_oid,
        "CAS writeback OID must match computed Git SHA-1"
    );
}

#[test]
fn test_adversarial_taxc_body_length_wrap_and_git_tree_iter_termination() {
    let mut bytes = vec![0u8; 32];
    bytes[0..4].copy_from_slice(b"TAXC");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    let section_count = 10u32;
    bytes[8..12].copy_from_slice(&section_count.to_le_bytes());
    let table_end = 24u64 + u64::from(section_count) * 28;
    let wrapped_body_len = (bytes.len() as u64).wrapping_sub(table_end).wrapping_sub(8);
    assert!(wrapped_body_len > (1u64 << 60));
    bytes[12..20].copy_from_slice(&wrapped_body_len.to_le_bytes());

    let err = ContainerView::parse(&bytes).expect_err("wrapped TAXC body_len must fail");
    assert!(matches!(err, NativeError::BodyLengthMismatch { .. }));

    // Malformed GitTreeRef must yield one Err then terminate immediately without infinite loop.
    let malformed_tree = GitTreeRef::from_bytes(b"100644_missing_space_and_nul");
    let items: Vec<_> = malformed_tree.iter().take(10).collect();
    assert_eq!(items.len(), 1);
    assert!(items[0].is_err());
}

#[test]
fn test_adversarial_ref_delta_and_cas_pfx_cycle_rejection() {
    let tmp = temp_adversarial_dir("cycle_rejection");
    let objects_dir = tmp.path().join("objects");
    let pack_dir = objects_dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let oid_a = Oid::from_bytes([0x61; 20]);
    let delta_stream = [0x04u8, 0x04, 0x91, 0x00, 0x04];
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&delta_stream).expect("write delta");
    let compressed = encoder.finish().expect("finish zlib");

    let mut pack_bytes = Vec::new();
    pack_bytes.extend_from_slice(b"PACK");
    pack_bytes.extend_from_slice(&2u32.to_be_bytes());
    pack_bytes.extend_from_slice(&1u32.to_be_bytes());
    pack_bytes.push((7u8 << 4) | (delta_stream.len() as u8));
    pack_bytes.extend_from_slice(oid_a.as_bytes());
    pack_bytes.extend_from_slice(&compressed);
    pack_bytes.extend_from_slice(&[0u8; 20]);

    fs::write(pack_dir.join("pack-cycle.pack"), &pack_bytes).expect("write pack");
    let idx_file = fs::File::create(pack_dir.join("pack-cycle.idx")).expect("create idx");
    IdxWriter::write_idx(
        vec![PackEntryMeta {
            oid: oid_a,
            crc32: 0,
            offset: 12,
        }],
        &Oid::ZERO,
        idx_file,
    )
    .expect("write idx");

    let router = OdbRouter::open(&objects_dir).expect("open router");
    let pack_err = router
        .read(&oid_a)
        .expect_err("cyclic REF_DELTA must fail without resetting budget");
    assert!(matches!(pack_err, FractalError::CorruptStore(_)));

    // CAS .pfx cycle rejection
    let cas = CasBackend::without_cache(tmp.path().join("cas"));
    let cas_a = Oid::from_bytes([0x71; 20]);
    let cas_b = Oid::from_bytes([0x72; 20]);
    for (oid, base) in [(cas_a, cas_b), (cas_b, cas_a)] {
        let pfx_path = cas.pfx_block_path(&oid);
        fs::create_dir_all(pfx_path.parent().expect("parent")).expect("mkdir");
        let mut raw = vec![0x03u8, ObjectKind::Blob.as_u8()];
        raw.extend_from_slice(base.as_bytes());
        raw.push(1);
        fs::write(&pfx_path, &raw).expect("write pfx");
    }
    let cas_err = cas
        .get_block(&cas_a)
        .expect_err("cyclic .pfx chain must return error");
    assert!(matches!(cas_err, FractalError::ObjectCodec(_)));
}

#[test]
fn test_adversarial_succinct_three_way_and_packetline_bounds() {
    // 1. EliasFano invalid low_bit_width > 64
    let ef = EliasFano::from_slice(&[10, 20, 30]).expect("from_slice");
    let mut ef_bytes = ef.to_bytes();
    ef_bytes[6] = 65;
    let payload_end = ef_bytes.len() - 20;
    let mut hasher = Sha1::new();
    hasher.update(&ef_bytes[..payload_end]);
    let checksum: [u8; 20] = hasher.finalize().into();
    ef_bytes[payload_end..].copy_from_slice(&checksum);
    assert!(EliasFano::from_bytes(&ef_bytes).is_err());

    // 2. ThreeWayMerge canonical dir/blob sort + empty name entry
    let sub_base = GitTree::new(vec![GitTreeEntry::new(
        FileMode::RegularFile,
        "k.txt",
        Oid::from_bytes([0x01; 20]),
    )]);
    let sub_theirs = GitTree::new(vec![
        GitTreeEntry::new(FileMode::RegularFile, "k.txt", Oid::from_bytes([0x01; 20])),
        GitTreeEntry::new(FileMode::RegularFile, "m.txt", Oid::from_bytes([0x02; 20])),
    ]);
    let base = GitTree::new(vec![
        GitTreeEntry::new(FileMode::RegularFile, "", Oid::from_bytes([0x03; 20])),
        GitTreeEntry::new(FileMode::Directory, "foo", *sub_base.oid()),
    ]);
    let ours = GitTree::new(vec![
        GitTreeEntry::new(FileMode::RegularFile, "", Oid::from_bytes([0x03; 20])),
        GitTreeEntry::new(
            FileMode::RegularFile,
            "foo-bar",
            Oid::from_bytes([0x04; 20]),
        ),
        GitTreeEntry::new(FileMode::Directory, "foo", *sub_base.oid()),
    ]);
    let theirs = GitTree::new(vec![
        GitTreeEntry::new(FileMode::RegularFile, "", Oid::from_bytes([0x03; 20])),
        GitTreeEntry::new(FileMode::Directory, "foo", *sub_theirs.oid()),
    ]);
    let mut lookup = |oid: &Oid| -> Option<GitTree> {
        if *oid == *sub_base.oid() {
            Some(sub_base.clone())
        } else if *oid == *sub_theirs.oid() {
            Some(sub_theirs.clone())
        } else {
            None
        }
    };
    let merged =
        ThreeWayMerge::merge_canonical_trees(Some(&base), Some(&ours), Some(&theirs), &mut lookup);
    match merged {
        CanonicalMergeResult::Clean(tree) => {
            let names: Vec<&str> = tree.entries().iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["", "foo-bar", "foo"]);
        }
        other => panic!("expected clean canonical merge, got {other:?}"),
    }

    // 3. PacketLine > 65516 rejection
    let oversized = vec![b'x'; 65_517];
    assert!(PacketLine::try_encode_binary(&oversized).is_err());
    assert!(PacketLine::try_encode_line(&"x".repeat(65_517)).is_err());
}
