//! Security Unit Tests: TAR & TAR.GZ Archive Hardening
//! File Path: crates/fg-storage/src/in_place/tar_extractor_security_tests.rs

use super::tests::test_temp_dir;
use super::*;
use crate::archive::TarWriter;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::Write;

#[test]
fn rejects_forged_oversized_tar_member_without_oom() {
    let dir = test_temp_dir("tar_forged_size_");
    let tar_path = dir.path().join("forged.tar");
    let dest_dir = dir.path().join("dest");

    let mut header = [0u8; 512];
    header[..8].copy_from_slice(b"evil.bin");
    header[100..108].copy_from_slice(b"0000644\0");
    // Declare 7 GiB payload in a 512-byte archive.
    header[124..136].copy_from_slice(b"77777777777 ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum::<u32>() + 8 * u32::from(b' ');
    let chk = format!("{:06o}\0 ", sum);
    header[148..156].copy_from_slice(chk.as_bytes());
    fs::write(&tar_path, header).expect("write forged tar");

    assert!(extract_tar_standard(&tar_path, &dest_dir).is_err());

    // Also verify .tar.gz rejects oversized member before allocating huge Vec.
    let gz_path = dir.path().join("forged.tar.gz");
    let gz_file = File::create(&gz_path).expect("create gz");
    let mut gz_enc = GzEncoder::new(gz_file, Compression::default());
    gz_enc.write_all(&header).expect("write gz header");
    gz_enc.finish().expect("finish gz");
    assert!(extract_tar_standard(&gz_path, &dest_dir).is_err());
}

fn build_ustar_header(name: &str, typeflag: u8, mode: &[u8], size: &[u8]) -> [u8; 512] {
    let mut header = [0u8; 512];
    let nb = name.as_bytes();
    header[..nb.len()].copy_from_slice(nb);
    header[100..108].copy_from_slice(mode);
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(size);
    header[136..148].copy_from_slice(b"00000000000 ");
    header[148..156].copy_from_slice(b"        ");
    header[156] = typeflag;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    let chk = format!("{sum:06o}\0 ");
    header[148..156].copy_from_slice(chk.as_bytes());
    header
}

#[test]
fn rejects_invalid_octal_fields_and_bad_ustar_checksum() {
    let dir = test_temp_dir("tar_bad_hdr_");
    let dest = dir.path().join("dest");

    // Invalid octal size must fail rather than defaulting to 0.
    let bad_octal_tar = dir.path().join("bad_octal.tar");
    let bad_hdr = build_ustar_header("a.txt", b'0', b"0000644\0", b"not_octal\0\0 ");
    let mut bytes = Vec::from(bad_hdr);
    bytes.extend_from_slice(&[0u8; 1024]);
    fs::write(&bad_octal_tar, &bytes).expect("write");
    assert!(extract_tar_standard(&bad_octal_tar, &dest).is_err());

    // Corrupted UStar checksum must be rejected.
    let bad_chk_tar = dir.path().join("bad_chk.tar");
    let mut chk_hdr = build_ustar_header("a.txt", b'0', b"0000644\0", b"00000000000 ");
    chk_hdr[155] ^= 0x01;
    let mut chk_bytes = Vec::from(chk_hdr);
    chk_bytes.extend_from_slice(&[0u8; 1024]);
    fs::write(&bad_chk_tar, &chk_bytes).expect("write");
    assert!(extract_tar_standard(&bad_chk_tar, &dest).is_err());
}

#[test]
fn rejects_unsafe_non_regular_tar_typeflags() {
    let dir = test_temp_dir("tar_typeflag_");
    let dest = dir.path().join("dest");

    for flag in *b"12346x" {
        let tar_path = dir.path().join(format!("flag_{flag}.tar"));
        let hdr = build_ustar_header("unsafe_entry", flag, b"0000644\0", b"00000000000 ");
        let mut bytes = Vec::from(hdr);
        bytes.extend_from_slice(&[0u8; 1024]);
        fs::write(&tar_path, &bytes).expect("write");

        let err = extract_tar_standard(&tar_path, &dest)
            .expect_err("non-regular tar typeflag must be rejected");
        assert!(matches!(err, FractalError::PolicyViolation(_)));
        assert!(!dest.join("unsafe_entry").exists());
    }
}

#[test]
fn rejects_gzip_bomb_multi_member_stream_above_archive_limit() {
    let dir = test_temp_dir("tar_gz_bomb_");
    let gz_path = dir.path().join("bomb.tar.gz");
    let dest = dir.path().join("dest");

    // Stream 3 x 96 MiB = 288 MiB (> MAX_TAR_ARCHIVE_BYTES = 256 MiB) compressed zeros.
    let gz_file = File::create(&gz_path).expect("create gz");
    let encoder = GzEncoder::new(gz_file, Compression::fast());
    let mut writer = TarWriter::new(encoder);
    let chunk = vec![0u8; 96 * 1024 * 1024];
    writer
        .append_file("part1.bin", 0o644, 1000, &chunk)
        .expect("part1");
    writer
        .append_file("part2.bin", 0o644, 1000, &chunk)
        .expect("part2");
    writer
        .append_file("part3.bin", 0o644, 1000, &chunk)
        .expect("part3");
    let encoder = writer.finish().expect("finish tar");
    let mut finished = encoder.finish().expect("finish gz");
    finished.flush().expect("flush");
    drop(finished);

    let err = extract_tar_standard(&gz_path, &dest)
        .expect_err("gzip bomb exceeding archive cap must fail");
    assert!(matches!(err, FractalError::CorruptStore(_)));
}

#[test]
fn rejects_symlink_traversal_under_dest_for_tar() {
    let dir = test_temp_dir("tar_symlink_");
    let outside = dir.path().join("outside");
    let dest = dir.path().join("dest");
    fs::create_dir_all(&outside).expect("create outside");
    fs::create_dir_all(&dest).expect("create dest");

    let tar_path = dir.path().join("evil.tar");
    let mut writer = TarWriter::new(File::create(&tar_path).expect("create tar"));
    writer
        .append_file("sub/pwn.txt", 0o644, 1000, b"escaped")
        .expect("append");
    writer.finish().expect("finish");

    let link_path = dest.join("sub");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link_path).expect("symlink");
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(&outside, &link_path).is_err() {
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link_path.to_string_lossy(),
                    &outside.to_string_lossy(),
                ])
                .output()
                .expect("mklink /J");
            assert!(status.status.success(), "failed to create test junction");
        }
    }

    let err = extract_tar_standard(&tar_path, &dest)
        .expect_err("tar extraction through symlinked dir must fail");
    assert!(matches!(err, FractalError::PolicyViolation(_)));
    assert!(!outside.join("pwn.txt").exists());
}
