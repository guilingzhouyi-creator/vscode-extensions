//! Unit Tests: In-Place Reverse & Standard ZIP Extractor
//! File Path: crates/fg-storage/src/in_place/zip_extractor_tests.rs

use super::*;
use crate::archive::ZipWriter;
use std::io::Write;

pub(super) fn test_temp_dir(prefix: &str) -> tempfile::TempDir {
    let base = std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("target")
        .join("test_tmp");
    let _ = std::fs::create_dir_all(&base);
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(&base)
        .or_else(|_| tempfile::tempdir())
        .expect("create test tempdir")
}

#[test]
fn test_zip_in_place_extraction_roundtrip() {
    let dir = test_temp_dir("zip_extract_");
    let zip_path = dir.path().join("archive.zip");
    let extract_dir = dir.path().join("extracted");

    // 1. Build a synthetic multi-file Zip archive using ZipWriter
    let file = File::create(&zip_path).expect("create zip");
    let mut writer = ZipWriter::new(file);

    let data1 = b"Hello World from file 1. High compression repeated repeated repeated.";
    let data2 = b"Second payload in zip. Rust engineering rules FGT-STO-001.";
    let data3 = vec![0x42u8; 8192]; // 8KB block

    writer
        .append_file("dir/file1.txt", 0o644, 1600000000, data1)
        .expect("append 1");
    writer
        .append_file("file2.txt", 0o644, 1600000001, data2)
        .expect("append 2");
    writer
        .append_file("large.bin", 0o644, 1600000002, &data3)
        .expect("append 3");

    let mut finished_file = writer.finish().expect("finish zip");
    finished_file.flush().expect("flush");
    let original_size = finished_file.metadata().expect("meta").len();
    assert!(original_size > 0);

    // 2. Perform in-place extraction
    let config = SpacePlanConfig::new(1024, 1024); // Small batch window for test
    let report = extract_zip_in_place(&zip_path, &extract_dir, &config).expect("extract in place");

    assert_eq!(report.files_extracted, 3);
    assert_eq!(
        report.total_extracted_bytes,
        (data1.len() + data2.len() + data3.len()) as u64
    );
    assert_eq!(report.final_archive_len, 0);
    assert!(report.total_truncated_bytes >= original_size);

    // 3. Verify extracted contents match original bytes
    let ext1 = fs::read(extract_dir.join("dir/file1.txt")).expect("read file1");
    assert_eq!(&ext1[..], data1);

    let ext2 = fs::read(extract_dir.join("file2.txt")).expect("read file2");
    assert_eq!(&ext2[..], data2);

    let ext3 = fs::read(extract_dir.join("large.bin")).expect("read large");
    assert_eq!(&ext3[..], &data3[..]);
}

#[test]
fn test_zip_path_traversal_rejection() {
    assert!(sanitize_relative_path("../evil.txt").is_err());
    assert!(sanitize_relative_path("/root/evil.txt").is_err());
    assert!(sanitize_relative_path("a/../../evil.txt").is_err());
    assert!(sanitize_relative_path("safe/path.txt").is_ok());
}

#[test]
fn test_zip_standard_extraction_keeps_archive_intact() {
    let dir = test_temp_dir("zip_standard_");
    let zip_path = dir.path().join("archive.zip");
    let extract_dir = dir.path().join("extracted");

    let data1 = b"Standard extraction member one. The source archive must survive.";
    let data2 = vec![0x5Au8; 4096];

    let file = File::create(&zip_path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    writer
        .append_file("alpha.txt", 0o644, 1600000000, data1)
        .expect("append alpha");
    writer
        .append_file("dir/beta.bin", 0o600, 1600000001, &data2)
        .expect("append beta");
    let mut finished = writer.finish().expect("finish zip");
    finished.flush().expect("flush");
    drop(finished);

    let before = fs::read(&zip_path).expect("read archive before");
    let original_len = before.len() as u64;

    let report = extract_zip_standard(&zip_path, &extract_dir).expect("extract standard");

    assert_eq!(report.files_extracted, 2);
    assert_eq!(
        report.total_extracted_bytes,
        (data1.len() + data2.len()) as u64
    );
    assert_eq!(report.total_truncated_bytes, 0);
    assert_eq!(report.final_archive_len, original_len);

    let after = fs::read(&zip_path).expect("read archive after");
    assert_eq!(after, before, "source archive must stay byte-identical");

    let extracted_alpha = fs::read(extract_dir.join("alpha.txt")).expect("read alpha");
    assert_eq!(&extracted_alpha[..], data1);
    let extracted_beta = fs::read(extract_dir.join("dir/beta.bin")).expect("read beta");
    assert_eq!(&extracted_beta[..], &data2[..]);
}

#[test]
fn test_zip_strips_suid_sgid_and_sticky_bits() {
    assert_eq!(sanitize_zip_unix_mode(0o104755 << 16), 0o0755);
    assert_eq!(sanitize_zip_unix_mode(0o102750 << 16), 0o0750);
    assert_eq!(sanitize_zip_unix_mode(0o101777 << 16), 0o0777);
    assert_eq!(sanitize_zip_unix_mode(0o107755 << 16), 0o0755);
    assert_eq!(sanitize_zip_unix_mode(0o100644 << 16), 0o0644);
}
