//! Module: fg-native — TAXC Container Unit & Hardening Tests
//! File Path: crates/fg-native/src/container_tests.rs
//! Architecture Role: Verifies container round-trips, alignment, CRC checks, interval overlap
//!   rejection, zero-padding enforcement, zlib flag rejection, and advisory file locking.

use super::{ContainerBuilder, ContainerFileLock, ContainerView};
use crate::checksum::crc32c;
use crate::constants::{
    FLAG_ZLIB_SECTIONS, HEADER_LEN, SECTION_ENTRY_LEN, SECTION_FLAG_ZLIB, TAXC_FORMAT_VERSION,
    TRAILER_LEN,
};
use crate::error::NativeError;
use crate::section_tag::SectionTag;

fn sample_builder() -> ContainerBuilder {
    let mut builder = ContainerBuilder::new();
    for tag in SectionTag::ALL {
        builder
            .add_section(tag, format!("payload-{}", tag.as_str()).into_bytes())
            .expect("section add must succeed below the ceiling");
    }
    builder
}

fn refresh_table_crc(bytes: &mut [u8], section_count: usize) {
    let table_end = HEADER_LEN + section_count * SECTION_ENTRY_LEN;
    let table_crc = crc32c(&bytes[..table_end]);
    let trailer_off = bytes.len() - TRAILER_LEN;
    bytes[trailer_off..trailer_off + 4].copy_from_slice(&table_crc.to_le_bytes());
}

#[test]
fn round_trips_all_sections_and_alignment() {
    let bytes = sample_builder().try_build().expect("try_build");
    let view = ContainerView::parse(&bytes).expect("built container must parse");
    assert_eq!(view.section_count(), SectionTag::ALL.len());
    for tag in SectionTag::ALL {
        let payload = view.payload(tag).expect("section must verify");
        assert_eq!(payload, format!("payload-{}", tag.as_str()).as_bytes());
    }
    for entry in view.entries() {
        assert_eq!(entry.offset % 8, 0, "section {} misaligned", entry.tag);
    }
}

#[test]
fn rejects_header_and_magic_and_version_and_count_and_body_len() {
    assert!(matches!(
        ContainerView::parse(b"TAXC"),
        Err(NativeError::FileTooShort { .. })
    ));

    let mut bad_magic = sample_builder().build();
    bad_magic[0] = b'X';
    assert!(matches!(
        ContainerView::parse(&bad_magic),
        Err(NativeError::BadMagic { .. })
    ));

    let mut bad_ver = sample_builder().build();
    let bad_version = TAXC_FORMAT_VERSION + 1;
    bad_ver[4..6].copy_from_slice(&bad_version.to_le_bytes());
    assert!(matches!(
        ContainerView::parse(&bad_ver),
        Err(NativeError::UnsupportedFormatVersion { found, supported })
        if found == bad_version && supported == TAXC_FORMAT_VERSION
    ));

    let mut bad_cnt = sample_builder().build();
    bad_cnt[8..12].copy_from_slice(&0xFFFFu32.to_le_bytes());
    assert!(matches!(
        ContainerView::parse(&bad_cnt),
        Err(NativeError::SectionCountExceeded { .. })
    ));

    let mut bad_body = sample_builder().build();
    let forged = (bad_body.len() as u64 + 64).to_le_bytes();
    bad_body[12..20].copy_from_slice(&forged);
    assert!(matches!(
        ContainerView::parse(&bad_body),
        Err(NativeError::BodyLengthMismatch { .. })
    ));
}

#[test]
fn detects_table_and_section_crc_tampering() {
    let mut bytes = sample_builder().build();
    bytes[6] ^= 0xFF;
    assert!(matches!(
        ContainerView::parse(&bytes),
        Err(NativeError::TableCrcMismatch { .. })
    ));

    let mut sec_bytes = sample_builder().build();
    let view = ContainerView::parse(&sec_bytes).expect("parse");
    let offsets: Vec<usize> = view.entries().map(|entry| entry.offset as usize).collect();
    let meta_off = view
        .entries()
        .find(|entry| entry.tag == SectionTag::Meta)
        .expect("meta")
        .offset as usize;
    drop(view);

    sec_bytes[meta_off + 1] ^= 0x01;
    let view = ContainerView::parse(&sec_bytes).expect("table CRC untouched");
    assert!(matches!(
        view.payload(SectionTag::Meta),
        Err(NativeError::SectionCrcMismatch { tag: "META", .. })
    ));

    sec_bytes[offsets[0]] ^= 0xFF;
    let view2 = ContainerView::parse(&sec_bytes).expect("table CRC untouched");
    assert!(!view2.verify_all_sections().is_empty());
}

#[test]
fn rejects_overlapping_sections_nonzero_padding_and_zlib_flags() {
    let mut overlap_bytes = sample_builder().build();
    let count = SectionTag::ALL.len();
    let first_off = u64::from_le_bytes(
        overlap_bytes[HEADER_LEN + 4..HEADER_LEN + 12]
            .try_into()
            .expect("8 bytes"),
    );
    let second_entry = HEADER_LEN + SECTION_ENTRY_LEN;
    overlap_bytes[second_entry + 4..second_entry + 12].copy_from_slice(&first_off.to_le_bytes());
    refresh_table_crc(&mut overlap_bytes, count);
    assert!(matches!(
        ContainerView::parse(&overlap_bytes),
        Err(NativeError::SectionOverlap { .. })
    ));

    let mut pad_bytes = sample_builder().build();
    let pad_pos = HEADER_LEN + count * SECTION_ENTRY_LEN;
    if pad_pos < first_off as usize {
        pad_bytes[pad_pos] = 0xA5;
        assert!(matches!(
            ContainerView::parse(&pad_bytes),
            Err(NativeError::NonZeroPadding { offset, found: 0xA5 }) if offset == pad_pos
        ));
    }

    let mut hdr_zlib = sample_builder().build();
    hdr_zlib[6..8].copy_from_slice(&FLAG_ZLIB_SECTIONS.to_le_bytes());
    refresh_table_crc(&mut hdr_zlib, count);
    assert!(matches!(
        ContainerView::parse(&hdr_zlib),
        Err(NativeError::UnsupportedFlags { .. })
    ));

    let mut sec_zlib = sample_builder().build();
    sec_zlib[HEADER_LEN + 24..HEADER_LEN + 28].copy_from_slice(&SECTION_FLAG_ZLIB.to_le_bytes());
    refresh_table_crc(&mut sec_zlib, count);
    assert!(matches!(
        ContainerView::parse(&sec_zlib),
        Err(NativeError::UnsupportedFlags { .. })
    ));
}

#[test]
fn atomic_write_empty_sections_and_wrap_guards() {
    let path = crate::test_support::scratch_path("atomic-write.txc");
    sample_builder()
        .write_atomic(&path)
        .expect("atomic write must succeed");
    let written = std::fs::read(&path).expect("read");
    let view = ContainerView::parse(&written).expect("parse");
    assert!(view.has_section(SectionTag::Meta));
    let _ = std::fs::remove_file(&path);

    let mut empty_builder = ContainerBuilder::new();
    for tag in SectionTag::ALL {
        empty_builder.add_section(tag, Vec::new()).expect("empty");
    }
    let empty_bytes = empty_builder.build();
    let empty_view = ContainerView::parse(&empty_bytes).expect("parse empty");
    assert_eq!(empty_view.payload(SectionTag::Indx).expect("indx").len(), 0);

    let mut wrapped = vec![0u8; crate::constants::MIN_CONTAINER_LEN];
    wrapped[0..4].copy_from_slice(&crate::constants::TAXC_MAGIC);
    wrapped[4..6].copy_from_slice(&TAXC_FORMAT_VERSION.to_le_bytes());
    let section_count = 10u32;
    wrapped[8..12].copy_from_slice(&section_count.to_le_bytes());
    let table_end = HEADER_LEN as u64 + u64::from(section_count) * 28;
    let wrapped_body_len = (wrapped.len() as u64)
        .wrapping_sub(table_end)
        .wrapping_sub(TRAILER_LEN as u64);
    wrapped[12..20].copy_from_slice(&wrapped_body_len.to_le_bytes());
    assert!(matches!(
        ContainerView::parse(&wrapped),
        Err(NativeError::BodyLengthMismatch { .. })
    ));

    let mut overflow_entry = sample_builder().build();
    overflow_entry[HEADER_LEN + 4..HEADER_LEN + 12].copy_from_slice(&(u64::MAX - 7).to_le_bytes());
    overflow_entry[HEADER_LEN + 12..HEADER_LEN + 20].copy_from_slice(&16u64.to_le_bytes());
    refresh_table_crc(&mut overflow_entry, SectionTag::ALL.len());
    assert!(matches!(
        ContainerView::parse(&overflow_entry),
        Err(NativeError::SectionOutOfBounds { .. })
    ));
}

#[test]
fn container_file_lock_mutual_exclusion_and_preservation() {
    let lock_path = crate::test_support::scratch_path("lock_test.txc.lock");
    let lock1 = ContainerFileLock::acquire(&lock_path, 500).expect("first lock acquire succeeds");
    assert!(ContainerFileLock::acquire(&lock_path, 80).is_err());
    drop(lock1);
    let lock3 =
        ContainerFileLock::acquire(&lock_path, 500).expect("acquire after release succeeds");
    drop(lock3);
    let _ = std::fs::remove_file(&lock_path);

    let preserve_path = crate::test_support::scratch_path("lock_preserve.txc.lock");
    let sentinel = b"peer-holds-this-inode";
    std::fs::write(&preserve_path, sentinel).expect("seed");
    let guard = ContainerFileLock::acquire(&preserve_path, 500).expect("acquire");
    drop(guard);
    assert_eq!(std::fs::read(&preserve_path).expect("read"), sentinel);
    let _ = std::fs::remove_file(&preserve_path);
}

#[test]
fn write_patched_container_matches_container_builder_bytes_and_crc() {
    let path = crate::test_support::scratch_path("patched-parity.txc");
    sample_builder()
        .write_atomic(&path)
        .expect("seed container");

    let new_indx = b"patched-indx-zero-copy-payload-0123456789".to_vec();
    let original = std::fs::read(&path).expect("read original");
    let view = ContainerView::parse(&original).expect("parse original");
    let lock_path = path.with_extension("txc.lock");
    let lock_guard = ContainerFileLock::acquire(&lock_path, 500).expect("lock");
    super::write_patched_container_with_lock(
        &path,
        (&view, &lock_guard),
        &[(SectionTag::Indx, new_indx.clone())],
    )
    .expect("zero-copy republish");
    drop(lock_guard);

    let patched_bytes = std::fs::read(&path).expect("read patched");
    let patched_view = ContainerView::parse(&patched_bytes).expect("parse patched");
    assert!(patched_view.verify_all_sections().is_empty());

    let mut builder = ContainerBuilder::new();
    for tag in SectionTag::ALL {
        let payload = if tag == SectionTag::Indx {
            new_indx.clone()
        } else {
            format!("payload-{}", tag.as_str()).into_bytes()
        };
        builder.add_section(tag, payload).expect("add section");
    }
    let expected_bytes = builder.try_build().expect("expected build");
    assert_eq!(patched_bytes, expected_bytes);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&lock_path);
}
