//! Unit tests for cross-platform fast directory enumeration and Windows reparse safety.

use super::{for_each_dir_entry_fast, read_dir_fast, FastDirEntry};
use std::fs;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_workspace(label: &str) -> PathBuf {
    let base = std::env::temp_dir().join("fg_index_fs_enum_tests");
    let _ = fs::create_dir_all(&base);
    let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base.join(format!("{label}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn enumerates_files_and_subdirs_matching_std_metadata() {
    let root = temp_workspace("enum_basic");
    let file_path = root.join("alpha.bin");
    fs::write(&file_path, b"hello-fractal-git").expect("write file");
    fs::create_dir_all(root.join("subdir")).expect("create subdir");

    let std_meta = fs::metadata(&file_path).expect("std metadata");
    let expected_mtime_secs = std_meta
        .modified()
        .expect("modified")
        .duration_since(UNIX_EPOCH)
        .expect("after epoch")
        .as_secs() as i64;

    let entries = read_dir_fast(&root).expect("read_dir_fast");
    assert_eq!(entries.len(), 2);

    let file_entry = entries
        .iter()
        .find(|e| e.name == "alpha.bin")
        .expect("alpha.bin");
    assert!(!file_entry.is_dir);
    assert!(!file_entry.is_symlink);
    assert_eq!(file_entry.size, 17);
    assert_eq!(file_entry.mtime_secs, expected_mtime_secs);

    let dir_entry = entries.iter().find(|e| e.name == "subdir").expect("subdir");
    assert!(dir_entry.is_dir);
    assert!(!dir_entry.is_symlink);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn supports_early_exit_with_control_flow_break() {
    let root = temp_workspace("early_exit");
    fs::write(root.join("one.txt"), b"1").expect("w1");
    fs::write(root.join("two.txt"), b"2").expect("w2");
    fs::write(root.join("three.txt"), b"3").expect("w3");

    let mut seen: Vec<FastDirEntry> = Vec::new();
    for_each_dir_entry_fast(&root, |entry| {
        seen.push(entry);
        ControlFlow::Break(())
    })
    .expect("for_each");
    assert_eq!(seen.len(), 1);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn nonexistent_directory_returns_err() {
    let missing = std::env::temp_dir().join(format!(
        "fg_index_missing_dir_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    assert!(read_dir_fast(&missing).is_err());
}

#[cfg(windows)]
#[test]
fn windows_reparse_classification_and_long_path_enumeration() {
    use crate::fs_enum_win::{
        build_search_pattern_wide, classify_find_attributes, filetime_to_unix,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, IO_REPARSE_TAG_MOUNT_POINT,
        IO_REPARSE_TAG_SYMLINK,
    };

    assert_eq!(
        classify_find_attributes(
            FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT,
            IO_REPARSE_TAG_SYMLINK,
        ),
        (false, true)
    );
    assert_eq!(
        classify_find_attributes(
            FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT,
            IO_REPARSE_TAG_MOUNT_POINT,
        ),
        (false, true)
    );
    assert_eq!(
        classify_find_attributes(
            FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT,
            0xA000_001D,
        ),
        (false, true)
    );
    assert_eq!(
        classify_find_attributes(
            FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT,
            0x9000_001A,
        ),
        (true, false)
    );
    assert_eq!(
        classify_find_attributes(FILE_ATTRIBUTE_DIRECTORY, 0),
        (true, false)
    );
    assert_eq!(filetime_to_unix(0xD53E_8000, 0x019D_B1DE), (0, 0));

    let nul_err = build_search_pattern_wide(std::path::Path::new("C:\\bad\0path"))
        .expect_err("interior NUL rejected");
    assert_eq!(nul_err.kind(), std::io::ErrorKind::InvalidInput);

    let long_abs = PathBuf::from(format!(
        "C:/{}/./drop_me/../keep_tail",
        "segment_1234567890/".repeat(14).trim_end_matches('/')
    ));
    let wide = build_search_pattern_wide(&long_abs).expect("long pattern");
    let rendered = String::from_utf16_lossy(&wide[..wide.len() - 1]);
    assert!(rendered.starts_with(r"\\?\C:\"));
    assert!(rendered.ends_with(r"\keep_tail\*"));
    assert!(!rendered.contains("drop_me"));
    assert!(!rendered.contains(r"\.\"));
    assert!(!rendered.contains(r"\..\"));

    let root = temp_workspace("win_junction");
    let target = root.join("real_target");
    let junction = root.join("link_junction");
    fs::create_dir_all(&target).expect("target dir");
    let status = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &junction.to_string_lossy(),
            &target.to_string_lossy(),
        ])
        .output();
    if let Ok(output) = status {
        if output.status.success() {
            let entries = read_dir_fast(&root).expect("enum junction parent");
            let j_entry = entries
                .iter()
                .find(|e| e.name == "link_junction")
                .expect("junction entry");
            assert!(j_entry.is_symlink);
            assert!(!j_entry.is_dir);
        }
    }
    let _ = fs::remove_dir_all(&root);
}
