//! Security Unit Tests: ZIP Archive Hardening
//! File Path: crates/fg-storage/src/in_place/zip_extractor_security_tests.rs

use super::tests::test_temp_dir;
use super::*;
use crate::archive::ZipWriter;
use std::io::Write;

#[test]
fn rejects_unsafe_relative_paths_backslash_colon_nul_and_git_taxis() {
    for bad in [
        "",
        ".",
        "foo\\bar.txt",
        "..\\evil.txt",
        "C:evil.txt",
        "file.txt:ads",
        "evil\0.txt",
        ".git/config",
        ".GIT/hooks/pre-commit",
        "sub/.Git/HEAD",
        ".git./config",
        ".taxis/repo.txc",
        ".TAXIS/wal",
        "nested/.TaXiS/lock",
    ] {
        assert!(
            sanitize_relative_path(bad).is_err(),
            "expected '{bad}' to be rejected"
        );
    }
    assert!(sanitize_relative_path("./safe/gitignore.txt").is_ok());
    assert!(sanitize_relative_path("docs/.gitignore").is_ok());
}

struct SyntheticZipEntry<'a> {
    name: &'a str,
    method: u16,
    ext_attr: u32,
    declared_comp: u32,
    declared_uncomp: u32,
    raw_data: &'a [u8],
}

fn write_synthetic_zip(path: &Path, entries: &[SyntheticZipEntry<'_>]) {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for entry in entries {
        let lfh_offset = out.len() as u32;
        let name_bytes = entry.name.as_bytes();
        let name_len = name_bytes.len() as u16;
        let crc = crc32_ieee(entry.raw_data);

        out.extend_from_slice(&LFH_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&entry.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x0021u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&entry.declared_comp.to_le_bytes());
        out.extend_from_slice(&entry.declared_uncomp.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(entry.raw_data);

        cd.extend_from_slice(&CDH_SIGNATURE.to_le_bytes());
        cd.extend_from_slice(&0x0314u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&entry.method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0x0021u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&entry.declared_comp.to_le_bytes());
        cd.extend_from_slice(&entry.declared_uncomp.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&entry.ext_attr.to_le_bytes());
        cd.extend_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    let count = entries.len() as u16;
    out.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    let mut file = File::create(path).expect("create synthetic zip");
    file.write_all(&out).expect("write synthetic zip");
}

#[test]
fn parses_unix_external_attributes_dir_mode_and_dos_fallback() {
    let dir = test_temp_dir("zip_ext_attr_");
    let zip_path = dir.path().join("attrs.zip");
    write_synthetic_zip(
        &zip_path,
        &[
            SyntheticZipEntry {
                name: "unix_dir",
                method: 0,
                ext_attr: 0o040755 << 16,
                declared_comp: 0,
                declared_uncomp: 0,
                raw_data: b"",
            },
            SyntheticZipEntry {
                name: "unix_file",
                method: 0,
                ext_attr: (0o100644 << 16) | 0x10,
                declared_comp: 0,
                declared_uncomp: 0,
                raw_data: b"",
            },
            SyntheticZipEntry {
                name: "low16_only",
                method: 0,
                ext_attr: 0o040000,
                declared_comp: 0,
                declared_uncomp: 0,
                raw_data: b"",
            },
            SyntheticZipEntry {
                name: "dos_dir",
                method: 0,
                ext_attr: 0x10,
                declared_comp: 0,
                declared_uncomp: 0,
                raw_data: b"",
            },
        ],
    );

    let mut file = File::open(&zip_path).expect("open zip");
    let eocd = read_zip_eocd(&mut file).expect("eocd");
    let members = read_zip_central_directory(&mut file, &eocd).expect("cd");
    assert!(members[0].is_dir, "UNIX S_IFDIR >> 16 must set is_dir");
    assert!(!members[1].is_dir, "UNIX regular file must not be dir");
    assert!(
        !members[2].is_dir,
        "low 16-bit 0o040000 without >> 16 must not be treated as UNIX dir"
    );
    assert!(
        members[3].is_dir,
        "DOS 0x10 with unix_mode == 0 must set is_dir"
    );

    // UNIX symlink member (0o120777 << 16) must be rejected.
    let sym_zip = dir.path().join("sym.zip");
    write_synthetic_zip(
        &sym_zip,
        &[SyntheticZipEntry {
            name: "evil_link",
            method: 0,
            ext_attr: 0o120777 << 16,
            declared_comp: 3,
            declared_uncomp: 3,
            raw_data: b"foo",
        }],
    );
    let mut sym_file = File::open(&sym_zip).expect("open sym zip");
    let sym_eocd = read_zip_eocd(&mut sym_file).expect("sym eocd");
    assert!(read_zip_central_directory(&mut sym_file, &sym_eocd).is_err());
}

#[test]
fn rejects_zip_bomb_and_forged_sizes_without_oom() {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    let dir = test_temp_dir("zip_bomb_");
    let bomb_zip = dir.path().join("bomb.zip");
    let dest = dir.path().join("out");

    // 512 KiB of zeros compressed to a tiny deflate stream, claiming only 64 uncompressed bytes.
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&vec![0u8; 512 * 1024]).expect("compress");
    let compressed = enc.finish().expect("finish deflate");
    write_synthetic_zip(
        &bomb_zip,
        &[SyntheticZipEntry {
            name: "bomb.bin",
            method: 8,
            ext_attr: 0o100644 << 16,
            declared_comp: compressed.len() as u32,
            declared_uncomp: 64,
            raw_data: &compressed,
        }],
    );
    let err = extract_zip_standard(&bomb_zip, &dest).expect_err("zip bomb must fail");
    assert!(matches!(err, FractalError::CorruptStore(_)));

    // Forged 4 GiB uncompressed_size / compressed_size must be rejected without OOM.
    let oom_zip = dir.path().join("forged_oom.zip");
    write_synthetic_zip(
        &oom_zip,
        &[SyntheticZipEntry {
            name: "huge.bin",
            method: 8,
            ext_attr: 0o100644 << 16,
            declared_comp: u32::MAX,
            declared_uncomp: u32::MAX,
            raw_data: b"abc",
        }],
    );
    assert!(extract_zip_standard(&oom_zip, &dest).is_err());
}

#[test]
fn rejects_symlink_traversal_under_dest() {
    let dir = test_temp_dir("zip_symlink_");
    let outside = dir.path().join("outside");
    let dest = dir.path().join("dest");
    fs::create_dir_all(&outside).expect("create outside");
    fs::create_dir_all(&dest).expect("create dest");
    let zip_path = dir.path().join("payload.zip");

    let mut writer = ZipWriter::new(File::create(&zip_path).expect("create zip"));
    writer
        .append_file("sub/pwn.txt", 0o644, 1_700_000_000, b"escape")
        .expect("append");
    let mut finished = writer.finish().expect("finish");
    finished.flush().expect("flush");
    drop(finished);

    let link_path = dest.join("sub");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link_path).expect("create dir symlink");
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

    let err = extract_zip_standard(&zip_path, &dest)
        .expect_err("extracting through symlinked parent dir must fail");
    assert!(matches!(err, FractalError::PolicyViolation(_)));
    assert!(!outside.join("pwn.txt").exists());
}
