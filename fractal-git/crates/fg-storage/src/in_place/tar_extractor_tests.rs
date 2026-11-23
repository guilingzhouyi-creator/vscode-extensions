//! Unit Tests: In-Place TAR & TAR.GZ Extractor
//! File Path: crates/fg-storage/src/in_place/tar_extractor_tests.rs

use super::*;
use crate::archive::TarWriter;
use flate2::write::GzEncoder;
use flate2::Compression;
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
fn test_tar_in_place_reverse_extraction() {
    let dir = test_temp_dir("tar_extract_");
    let tar_path = dir.path().join("test.tar");
    let dest_dir = dir.path().join("dest");

    // 1. Create a 2-file Tar archive
    let file = File::create(&tar_path).expect("create tar");
    let mut writer = TarWriter::new(file);

    let data1 = b"Contents of first tar entry. High efficiency.";
    let data2 = b"Contents of second tar entry. Zero allocation.";

    writer
        .append_file("entry1.txt", 0o644, 1000, data1)
        .expect("entry1");
    writer
        .append_file("nested/entry2.txt", 0o644, 1001, data2)
        .expect("entry2");
    writer.finish().expect("finish");

    // 2. Perform in-place extraction
    let config = SpacePlanConfig::new(512, 512);
    let report = extract_tar_in_place(&tar_path, &dest_dir, &config).expect("extract tar in place");

    assert_eq!(report.files_extracted, 2);
    assert_eq!(report.final_archive_len, 0);

    // 3. Verify extracted contents
    let read1 = fs::read(dest_dir.join("entry1.txt")).expect("read 1");
    assert_eq!(&read1[..], data1);

    let read2 = fs::read(dest_dir.join("nested/entry2.txt")).expect("read 2");
    assert_eq!(&read2[..], data2);
}

#[test]
fn test_tar_standard_extraction_keeps_archive_intact() {
    let dir = test_temp_dir("tar_standard_");
    let tar_path = dir.path().join("stream.tar");
    let dest_dir = dir.path().join("standard_dest");

    let data1 = b"Plain tar member one kept intact.";
    let data2 = b"Plain tar member two inside a nested directory.";

    let file = File::create(&tar_path).expect("create tar");
    let mut writer = TarWriter::new(file);
    writer
        .append_file("one.txt", 0o755, 1000, data1)
        .expect("entry one");
    writer
        .append_file("nested/two.txt", 0o644, 1001, data2)
        .expect("entry two");
    writer.finish().expect("finish tar");

    let before = fs::read(&tar_path).expect("read tar before");
    let original_len = before.len() as u64;

    let report = extract_tar_standard(&tar_path, &dest_dir).expect("extract tar standard");

    assert_eq!(report.files_extracted, 2);
    assert_eq!(
        report.total_extracted_bytes,
        (data1.len() + data2.len()) as u64
    );
    assert_eq!(report.total_truncated_bytes, 0);
    assert_eq!(report.final_archive_len, original_len);

    let after = fs::read(&tar_path).expect("read tar after");
    assert_eq!(after, before, "source archive must stay byte-identical");

    let read1 = fs::read(dest_dir.join("one.txt")).expect("read one");
    assert_eq!(&read1[..], data1);
    let read2 = fs::read(dest_dir.join("nested/two.txt")).expect("read two");
    assert_eq!(&read2[..], data2);
}

#[test]
fn test_tar_gz_standard_extraction_keeps_archive_intact() {
    let dir = test_temp_dir("targz_standard_");
    let gz_path = dir.path().join("stream.tar.gz");
    let dest_dir = dir.path().join("standard_dest");

    let data1 = b"Gzip tar member one served from the decompressed buffer.";
    let data2 = b"Gzip tar member two with executable bits requested.";

    let file = File::create(&gz_path).expect("create tar.gz");
    let encoder = GzEncoder::new(file, Compression::default());
    let mut writer = TarWriter::new(encoder);
    writer
        .append_file("alpha.txt", 0o644, 1000, data1)
        .expect("alpha");
    writer
        .append_file("beta.sh", 0o755, 1001, data2)
        .expect("beta");
    let encoder = writer.finish().expect("finish tar");
    let mut finished = encoder.finish().expect("finish gzip");
    finished.flush().expect("flush gzip");
    drop(finished);

    let before = fs::read(&gz_path).expect("read tar.gz before");
    let original_len = before.len() as u64;

    let report = extract_tar_standard(&gz_path, &dest_dir).expect("extract tar.gz standard");

    assert_eq!(report.files_extracted, 2);
    assert_eq!(
        report.total_extracted_bytes,
        (data1.len() + data2.len()) as u64
    );
    assert_eq!(report.total_truncated_bytes, 0);
    assert_eq!(report.final_archive_len, original_len);

    let after = fs::read(&gz_path).expect("read tar.gz after");
    assert_eq!(after, before, "source archive must stay byte-identical");

    let read1 = fs::read(dest_dir.join("alpha.txt")).expect("read alpha");
    assert_eq!(&read1[..], data1);
    let read2 = fs::read(dest_dir.join("beta.sh")).expect("read beta");
    assert_eq!(&read2[..], data2);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = fs::metadata(dest_dir.join("beta.sh"))
            .expect("beta metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
}

#[test]
fn test_targz_forward_hole_punch_reports_measured_reclamation() {
    let dir = test_temp_dir("targz_hole_");
    let gz_path = dir.path().join("punch.tar.gz");
    let dest_dir = dir.path().join("punch_dest");

    let payload = vec![0x33u8; 16 * 1024];
    let file = File::create(&gz_path).expect("create tar.gz");
    let encoder = GzEncoder::new(file, Compression::default());
    let mut writer = TarWriter::new(encoder);
    writer
        .append_file("payload.bin", 0o644, 1000, &payload)
        .expect("payload");
    let encoder = writer.finish().expect("finish tar");
    let mut finished = encoder.finish().expect("finish gzip");
    finished.flush().expect("flush gzip");
    drop(finished);

    let original_len = fs::metadata(&gz_path).expect("metadata").len();

    let report = match extract_targz_forward_hole_punch(&gz_path, &dest_dir, 64) {
        Ok(report) => report,
        Err(FractalError::UnsupportedFilesystemCapability(_)) => return,
        Err(error) => panic!("unexpected hole punch error: {error:?}"),
    };

    assert_eq!(report.files_extracted, 1);
    assert_eq!(report.total_extracted_bytes, payload.len() as u64);
    // Forward hole punching folds consumed regions into sparse extents and never shortens the
    // archive, so the reported length must be the measured value and truncation stays at zero.
    assert_eq!(report.final_archive_len, original_len);
    assert_eq!(
        report.total_truncated_bytes, 0,
        "forward hole punching must not claim tail truncation"
    );
    assert!(
        report.hole_punched_bytes > 0,
        "punched-byte counters must be measured, not hardcoded at zero"
    );
    assert!(report.hole_punched_bytes <= original_len);
    assert_eq!(
        report.hole_punched_bytes + report.total_truncated_bytes,
        original_len
    );

    let remaining_len = fs::metadata(&gz_path).expect("metadata after").len();
    assert_eq!(remaining_len, report.final_archive_len);

    let extracted = fs::read(dest_dir.join("payload.bin")).expect("read payload");
    assert_eq!(extracted.len(), payload.len());
    assert!(extracted.iter().all(|&byte| byte == 0x33));

    let projected = report.into_extraction_report();
    assert_eq!(projected.files_extracted, 1);
    assert_eq!(projected.total_truncated_bytes, 0);
    assert_eq!(projected.final_archive_len, original_len);
}
