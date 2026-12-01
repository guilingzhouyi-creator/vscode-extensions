//! Module: fg-native — TAXC Seek-Only Container Reader Tests
//! File Path: crates/fg-native/src/tests/container_reader.rs
//! Architecture Role: Verifies 1:1 structural parse and error parity between streaming
//!   `ContainerReader::open` and full-buffer `ContainerView::parse`, plus selective section reads
//!   over containers with corrupted untouched payloads.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001.

use std::fs;
use std::path::Path;

use fg_core::models::{FileMode, IndexStage, Oid};

use super::ContainerReader;
use crate::checksum::crc32c;
use crate::constants::{
    HEADER_LEN, MAX_SECTION_COUNT, SECTION_ENTRY_LEN, TAXC_FORMAT_VERSION, TRAILER_LEN,
};
use crate::container::{ContainerBuilder, ContainerView};
use crate::document::RepoDocument;
use crate::error::NativeError;
use crate::section_tag::SectionTag;
use crate::sections::head::HeadState;
use crate::sections::indx::{IndexEntry, IndxSection, StatCache};
use crate::sections::meta::{LayoutMode, MetaSection};
use crate::sections::oplog::{OpLogEntry, OpLogParts};
use crate::sections::prom::{PromotionRecord, PromotionStatus, CHALLENGE_NONCE_LEN};
use crate::sections::refs::RefRecord;
use crate::sections::worktree_registry::WorktreeRecord;

fn sample_bytes(include_optional: bool) -> Vec<u8> {
    let mut builder = ContainerBuilder::new();
    for tag in SectionTag::ALL {
        if !include_optional && !tag.is_mandatory() {
            continue;
        }
        builder
            .add_section(tag, format!("payload-{}", tag.as_str()).into_bytes())
            .expect("add section");
    }
    builder.try_build().expect("try_build")
}

fn refresh_table_crc(bytes: &mut [u8], section_count: usize) {
    let table_end = HEADER_LEN + section_count * SECTION_ENTRY_LEN;
    let table_crc = crc32c(&bytes[..table_end]);
    let trailer_off = bytes.len() - TRAILER_LEN;
    bytes[trailer_off..trailer_off + 4].copy_from_slice(&table_crc.to_le_bytes());
}

fn assert_parse_parity(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("write test container");
    let view_res = ContainerView::parse(bytes);
    let reader_res = ContainerReader::open(path);
    match (view_res, reader_res) {
        (Ok(view), Ok(mut reader)) => {
            assert_eq!(reader.header(), view.header());
            assert_eq!(reader.section_count(), view.section_count());
            let view_entries: Vec<_> = view.entries().copied().collect();
            let reader_entries: Vec<_> = reader.entries().copied().collect();
            assert_eq!(reader_entries, view_entries);
            for tag in SectionTag::ALL {
                assert_eq!(reader.has_section(tag), view.has_section(tag));
                match (view.payload(tag), reader.read_section(tag)) {
                    (Ok(vp), Ok(rp)) => assert_eq!(rp.as_slice(), vp),
                    (Err(ve), Err(re)) => {
                        assert_eq!(std::mem::discriminant(&re), std::mem::discriminant(&ve));
                        assert_eq!(re.to_string(), ve.to_string());
                    }
                    (v, r) => {
                        panic!("payload parity mismatch for {tag}: view={v:?}, reader={r:?}")
                    }
                }
            }
        }
        (Err(ve), Err(re)) => {
            assert_eq!(
                std::mem::discriminant(&re),
                std::mem::discriminant(&ve),
                "error variant mismatch: reader={re:?}, view={ve:?}"
            );
            assert_eq!(re.to_string(), ve.to_string());
        }
        (v, r) => panic!("parse parity mismatch: view={v:?}, reader={r:?}"),
    }
}

#[test]
fn differential_parity_valid_and_corrupted_containers() {
    let path = crate::test_support::scratch_path("reader-parity.txc");
    let count_all = SectionTag::ALL.len();

    // 1. Valid containers (with and without optional sections).
    assert_parse_parity(&path, &sample_bytes(true));
    assert_parse_parity(&path, &sample_bytes(false));

    // 2. Truncated file.
    assert_parse_parity(&path, b"TAXC");

    // 3. Bad magic.
    let mut bad_magic = sample_bytes(true);
    bad_magic[0] = b'Z';
    assert_parse_parity(&path, &bad_magic);

    // 4. Unsupported version.
    let mut bad_ver = sample_bytes(true);
    bad_ver[4..6].copy_from_slice(&(TAXC_FORMAT_VERSION + 1).to_le_bytes());
    assert_parse_parity(&path, &bad_ver);

    // 5. Section count exceeded.
    let mut bad_cnt = sample_bytes(true);
    bad_cnt[8..12].copy_from_slice(&(MAX_SECTION_COUNT + 1).to_le_bytes());
    assert_parse_parity(&path, &bad_cnt);

    // 6. Body length mismatch.
    let mut bad_body = sample_bytes(true);
    let forged_body = (bad_body.len() as u64 + 16).to_le_bytes();
    bad_body[12..20].copy_from_slice(&forged_body);
    assert_parse_parity(&path, &bad_body);

    // 7. Table CRC mismatch.
    let mut bad_table_crc = sample_bytes(true);
    bad_table_crc[6] ^= 0x01;
    assert_parse_parity(&path, &bad_table_crc);

    // 8. Bad trailing magic.
    let mut bad_trailing = sample_bytes(true);
    let tail = bad_trailing.len();
    bad_trailing[tail - 1] = b'!';
    assert_parse_parity(&path, &bad_trailing);

    // 9. Unsupported header flags.
    let mut bad_hdr_flags = sample_bytes(true);
    bad_hdr_flags[6..8].copy_from_slice(&1u16.to_le_bytes());
    refresh_table_crc(&mut bad_hdr_flags, count_all);
    assert_parse_parity(&path, &bad_hdr_flags);

    // 10. Unsupported section flags.
    let mut bad_sec_flags = sample_bytes(true);
    bad_sec_flags[HEADER_LEN + 24..HEADER_LEN + 28].copy_from_slice(&1u32.to_le_bytes());
    refresh_table_crc(&mut bad_sec_flags, count_all);
    assert_parse_parity(&path, &bad_sec_flags);

    // 11. Unsorted section table.
    let mut unsorted = sample_bytes(true);
    let entry0_end = HEADER_LEN + SECTION_ENTRY_LEN;
    let entry1_end = entry0_end + SECTION_ENTRY_LEN;
    let (left, right) = unsorted[HEADER_LEN..entry1_end].split_at_mut(SECTION_ENTRY_LEN);
    left.swap_with_slice(right);
    refresh_table_crc(&mut unsorted, count_all);
    assert_parse_parity(&path, &unsorted);

    // 12. Section out of bounds.
    let mut oob = sample_bytes(true);
    oob[HEADER_LEN + 4..HEADER_LEN + 12].copy_from_slice(&(u64::MAX - 7).to_le_bytes());
    oob[HEADER_LEN + 12..HEADER_LEN + 20].copy_from_slice(&16u64.to_le_bytes());
    refresh_table_crc(&mut oob, count_all);
    assert_parse_parity(&path, &oob);

    // 13. Section misaligned.
    let mut misalign = sample_bytes(true);
    let orig_off = u64::from_le_bytes(
        misalign[HEADER_LEN + 4..HEADER_LEN + 12]
            .try_into()
            .expect("8 bytes"),
    );
    misalign[HEADER_LEN + 4..HEADER_LEN + 12].copy_from_slice(&(orig_off + 1).to_le_bytes());
    refresh_table_crc(&mut misalign, count_all);
    assert_parse_parity(&path, &misalign);

    // 14. Overlapping sections.
    let mut overlap = sample_bytes(true);
    let second = HEADER_LEN + SECTION_ENTRY_LEN;
    overlap[second + 4..second + 12].copy_from_slice(&orig_off.to_le_bytes());
    refresh_table_crc(&mut overlap, count_all);
    assert_parse_parity(&path, &overlap);

    // 15. Non-zero padding (use 9 sections so table_end = 276 is unaligned -> 4 padding bytes).
    let mut pad_builder = ContainerBuilder::new();
    for tag in SectionTag::ALL {
        if tag == SectionTag::Idmp {
            continue;
        }
        pad_builder
            .add_section(tag, format!("pad-{}", tag.as_str()).into_bytes())
            .expect("add");
    }
    let mut bad_pad = pad_builder.try_build().expect("build 9");
    let pad_pos = HEADER_LEN + 9 * SECTION_ENTRY_LEN;
    bad_pad[pad_pos] = 0xAA;
    assert_parse_parity(&path, &bad_pad);

    // 16. Missing mandatory section.
    let mut missing_builder = ContainerBuilder::new();
    for tag in SectionTag::ALL {
        if tag == SectionTag::Conf || !tag.is_mandatory() {
            continue;
        }
        missing_builder
            .add_section(tag, b"x".to_vec())
            .expect("add");
    }
    let missing_bytes = missing_builder.try_build().expect("build missing");
    assert_parse_parity(&path, &missing_bytes);

    // 17. Section payload CRC mismatch (open succeeds; payload/read_section fails identically).
    let mut bad_sec_crc = sample_bytes(true);
    let view = ContainerView::parse(&bad_sec_crc).expect("parse");
    let meta_off = view
        .entries()
        .find(|e| e.tag == SectionTag::Meta)
        .expect("meta")
        .offset as usize;
    drop(view);
    bad_sec_crc[meta_off] ^= 0xFF;
    assert_parse_parity(&path, &bad_sec_crc);

    let _ = fs::remove_file(&path);
}

#[test]
fn selective_loaders_ignore_corrupted_untouched_large_indx_and_round_trip_all_sections() {
    let path = crate::test_support::scratch_path("reader-selective-large-indx.txc");
    let mut doc = RepoDocument::new(
        MetaSection::new([0x77; 16], 1_700_000_000_123, LayoutMode::Dev),
        HeadState::Symbolic {
            target: "refs/heads/main".to_owned(),
        },
    );
    doc.refs
        .upsert(RefRecord {
            name: "refs/heads/main".to_owned(),
            oid: Oid::from_bytes([0x11; 20]),
            peeled: None,
        })
        .expect("upsert ref");
    doc.conf
        .set("user", None, "name", "Taxis")
        .expect("set conf");
    let op = OpLogEntry::new(OpLogParts {
        parent_ids: Vec::new(),
        head_oid: Some(Oid::from_bytes([0x11; 20])),
        head_target: Some("refs/heads/main".to_owned()),
        branches: vec![("refs/heads/main".to_owned(), Oid::from_bytes([0x11; 20]))],
        staged_promotions: Vec::new(),
        timestamp_ms: 1_700_000_000_123,
        actor: "taxis".to_owned(),
        command: "commit".to_owned(),
        description: "seed".to_owned(),
    })
    .expect("oplog");
    doc.oplog.upsert(op).expect("upsert op");
    doc.prom.set_active(PromotionRecord {
        request_id: "promo-selective".to_owned(),
        candidate_oid: Oid::from_bytes([0x22; 20]),
        source_ref: "refs/fractal/trunk".to_owned(),
        target_ref: "refs/heads/main".to_owned(),
        composite_score: 99.0,
        cai_index: 95.0,
        credible_interval_lower: 91.0,
        anti_gaming_passed: true,
        status: PromotionStatus::Pending,
        created_at_ms: 1000,
        expires_at_ms: 2000,
        challenge_nonce: [0x22; CHALLENGE_NONCE_LEN],
        agent_uid: "agent".to_owned(),
        summary: "ok".to_owned(),
    });
    doc.wktr
        .upsert(WorktreeRecord::full(""))
        .expect("upsert wktr");
    doc.wkfl.merge_msg = Some("Merge topic".to_owned());

    // Populate a large synthetic INDX (> 1 MiB encoded).
    let mut indx = IndxSection::new();
    for idx in 0..16_384u32 {
        let mut oid_bytes = [0u8; 20];
        oid_bytes[..4].copy_from_slice(&idx.to_be_bytes());
        indx.upsert(IndexEntry {
            path: format!("dir_{:02}/file_{idx:05}.rs", idx % 64),
            mode: FileMode::RegularFile,
            oid: Oid::from_bytes(oid_bytes),
            stage: IndexStage::Normal,
            stat: StatCache::default(),
            flags: 0,
        })
        .expect("upsert indx");
    }
    doc.indx = indx;

    doc.save_atomic(&path).expect("save doc");

    // Verify all 8 selective loaders work cleanly.
    assert_eq!(
        RepoDocument::load_meta_section(&path).expect("meta"),
        doc.meta
    );
    assert_eq!(
        RepoDocument::load_head_and_refs(&path).expect("head+refs"),
        (doc.head.clone(), doc.refs.clone())
    );
    assert_eq!(
        RepoDocument::load_conf_section(&path).expect("conf"),
        doc.conf
    );
    assert_eq!(
        RepoDocument::load_oplog_section(&path).expect("oplog"),
        doc.oplog
    );
    assert_eq!(
        RepoDocument::load_prom_section(&path).expect("prom"),
        doc.prom
    );
    assert_eq!(
        RepoDocument::load_wktr_section(&path).expect("wktr"),
        doc.wktr
    );
    assert_eq!(
        RepoDocument::load_wkfl_section(&path).expect("wkfl"),
        doc.wkfl
    );
    assert_eq!(
        RepoDocument::load_indx_section(&path).expect("indx"),
        doc.indx
    );

    // Corrupt a byte inside the large INDX payload on disk without updating the table CRC.
    let mut raw = fs::read(&path).expect("read container");
    let view = ContainerView::parse(&raw).expect("parse");
    let indx_entry = *view
        .entries()
        .find(|e| e.tag == SectionTag::Indx)
        .expect("indx entry");
    assert!(
        indx_entry.length > 1_000_000,
        "INDX payload should exceed 1MB"
    );
    drop(view);
    raw[indx_entry.offset as usize + 128] ^= 0x55;
    fs::write(&path, &raw).expect("write corrupted indx");

    // Selective reads of META and HEAD+REFS must succeed cleanly without touching INDX payload.
    assert_eq!(
        RepoDocument::load_meta_section(&path).expect("load_meta_section ignores INDX corruption"),
        doc.meta
    );
    assert_eq!(
        RepoDocument::load_head_and_refs(&path)
            .expect("load_head_and_refs ignores INDX corruption"),
        (doc.head, doc.refs)
    );
    // Selective read of INDX itself must fail with SectionCrcMismatch.
    let indx_err = RepoDocument::load_indx_section(&path).expect_err("corrupt INDX must fail");
    assert!(matches!(
        indx_err,
        NativeError::SectionCrcMismatch { tag: "INDX", .. }
    ));

    let _ = fs::remove_file(&path);
}
