//! Unit tests for streaming SHA-1 object hashing, mode selection, and binary census.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    buffer_looks_binary, compute_object_oid_from_reader, hash_worktree_file_streaming,
    hash_worktree_file_streaming_with_mode, write_header_u64, StreamCrlfMode, BINARY_SNIFF_BYTES,
    STREAM_HASH_BUF_BYTES,
};
use crate::models::git_object_id::{compute_object_oid, ObjectKind};

fn temp_test_path(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "fg_stream_hash_{tag}_{}_{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ))
}

fn normalize_crlf_reference(raw: &[u8]) -> Vec<u8> {
    let mut expected = Vec::with_capacity(raw.len());
    let mut idx = 0usize;
    while idx < raw.len() {
        if raw[idx] == b'\r' && raw.get(idx + 1) == Some(&b'\n') {
            expected.push(b'\n');
            idx += 2;
        } else {
            expected.push(raw[idx]);
            idx += 1;
        }
    }
    expected
}

#[test]
fn empty_file_matches_well_known_blob_oid() {
    let path = temp_test_path("empty");
    std::fs::write(&path, b"").expect("write empty");
    let oid_raw = hash_worktree_file_streaming(&path, false).expect("hash raw");
    let oid_norm = hash_worktree_file_streaming(&path, true).expect("hash norm");
    let oid_force =
        hash_worktree_file_streaming_with_mode(&path, StreamCrlfMode::ForceCrlfToLf, || Ok(true))
            .expect("hash force");
    let expected = compute_object_oid(ObjectKind::Blob, b"");
    assert_eq!(oid_raw, expected);
    assert_eq!(oid_norm, expected);
    assert_eq!(oid_force, expected);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reader_matches_compute_object_oid_and_validates_u64_length() {
    let payload = b"hello streaming world\n";
    let mut cursor = Cursor::new(payload.as_slice());
    let streamed =
        compute_object_oid_from_reader(ObjectKind::Blob, payload.len() as u64, &mut cursor)
            .expect("stream");
    assert_eq!(streamed, compute_object_oid(ObjectKind::Blob, payload));

    let mut mismatch_cursor = Cursor::new(payload.as_slice());
    assert!(compute_object_oid_from_reader(
        ObjectKind::Blob,
        (payload.len() + 1) as u64,
        &mut mismatch_cursor
    )
    .is_err());

    struct ZeroReader(u64);
    impl std::io::Read for ZeroReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let take = (self.0.min(buf.len() as u64)) as usize;
            buf[..take].fill(0);
            self.0 -= take as u64;
            Ok(take)
        }
    }
    let mut hdr = [0u8; 32];
    let hdr_len = write_header_u64(ObjectKind::Blob, 5_000_000_000u64, &mut hdr);
    assert_eq!(&hdr[..hdr_len], b"blob 5000000000\0");
    let mut tiny = ZeroReader(10);
    assert!(compute_object_oid_from_reader(ObjectKind::Blob, 10, &mut tiny).is_ok());
}

#[test]
fn auto_mode_sniffs_nul_at_7999_and_8001_while_force_mode_converts_both() {
    let mut bin_inside = vec![b'a'; 8100];
    bin_inside[BINARY_SNIFF_BYTES - 1] = 0; // byte 7999
    bin_inside[10] = b'\r';
    bin_inside[11] = b'\n';
    assert!(buffer_looks_binary(&bin_inside));

    let mut bin_outside = vec![b'a'; 8100];
    bin_outside[BINARY_SNIFF_BYTES + 1] = 0; // byte 8001
    bin_outside[10] = b'\r';
    bin_outside[11] = b'\n';
    assert!(!buffer_looks_binary(&bin_outside));

    let path_in = temp_test_path("bin_7999");
    let path_out = temp_test_path("bin_8001");
    std::fs::write(&path_in, &bin_inside).expect("write 7999");
    std::fs::write(&path_out, &bin_outside).expect("write 8001");

    // Full-file AutoCrlfToLf treats BOTH NUL-at-7999 and NUL-at-8001 as binary without calling ODB.
    let cb_called = AtomicBool::new(false);
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_in, StreamCrlfMode::AutoCrlfToLf, || {
            cb_called.store(true, Ordering::SeqCst);
            Ok(false)
        })
        .expect("auto 7999"),
        compute_object_oid(ObjectKind::Blob, &bin_inside)
    );
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_out, StreamCrlfMode::AutoCrlfToLf, || {
            cb_called.store(true, Ordering::SeqCst);
            Ok(false)
        })
        .expect("auto 8001"),
        compute_object_oid(ObjectKind::Blob, &bin_outside)
    );
    assert!(!cb_called.load(Ordering::SeqCst));

    // ForceCrlfToLf never sniffs binary and normalizes CRLF even when NUL bytes exist.
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_in, StreamCrlfMode::ForceCrlfToLf, || {
            Ok(true)
        })
        .expect("force 7999"),
        compute_object_oid(ObjectKind::Blob, &normalize_crlf_reference(&bin_inside))
    );
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_out, StreamCrlfMode::ForceCrlfToLf, || {
            Ok(true)
        })
        .expect("force 8001"),
        compute_object_oid(ObjectKind::Blob, &normalize_crlf_reference(&bin_outside))
    );

    let _ = std::fs::remove_file(&path_in);
    let _ = std::fs::remove_file(&path_out);
}

#[test]
fn auto_mode_handles_lone_cr_staged_crlf_and_mixed_lf_and_dos_eof() {
    let path_lone = temp_test_path("lone_cr");
    let lone_cr_payload = b"hello\r\nworld\rtrailing";
    std::fs::write(&path_lone, lone_cr_payload).expect("write lone cr");
    let cb_called = AtomicBool::new(false);
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_lone, StreamCrlfMode::AutoCrlfToLf, || {
            cb_called.store(true, Ordering::SeqCst);
            Ok(false)
        })
        .expect("auto lone cr"),
        compute_object_oid(ObjectKind::Blob, lone_cr_payload)
    );
    assert!(!cb_called.load(Ordering::SeqCst));
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_lone, StreamCrlfMode::ForceCrlfToLf, || {
            Ok(true)
        })
        .expect("force lone cr"),
        compute_object_oid(ObjectKind::Blob, b"hello\nworld\rtrailing")
    );
    let _ = std::fs::remove_file(&path_lone);

    let path_text = temp_test_path("staged_crlf");
    let mixed_with_eof = b"line1\nline2\r\nline3\r\n\x1a";
    std::fs::write(&path_text, mixed_with_eof).expect("write mixed");
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_text, StreamCrlfMode::AutoCrlfToLf, || {
            Ok(true)
        })
        .expect("auto staged crlf true"),
        compute_object_oid(ObjectKind::Blob, mixed_with_eof)
    );
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_text, StreamCrlfMode::AutoCrlfToLf, || {
            Ok(false)
        })
        .expect("auto staged crlf false"),
        compute_object_oid(ObjectKind::Blob, b"line1\nline2\nline3\n\x1a")
    );
    let _ = std::fs::remove_file(&path_text);
}

#[test]
fn lf_only_and_crlf_spanning_64k_boundary() {
    let lf_bytes = b"line one\nline two\nline three\n";
    let path_lf = temp_test_path("lf_only");
    std::fs::write(&path_lf, lf_bytes).expect("write lf");
    assert_eq!(
        hash_worktree_file_streaming(&path_lf, true).expect("lf"),
        compute_object_oid(ObjectKind::Blob, lf_bytes)
    );
    let _ = std::fs::remove_file(&path_lf);

    let mut clean_crlf = vec![b'x'; STREAM_HASH_BUF_BYTES + 128];
    clean_crlf[100] = b'\r';
    clean_crlf[101] = b'\n';
    clean_crlf[STREAM_HASH_BUF_BYTES - 1] = b'\r';
    clean_crlf[STREAM_HASH_BUF_BYTES] = b'\n';

    let path_clean = temp_test_path("crlf_64k_clean");
    std::fs::write(&path_clean, &clean_crlf).expect("write clean span");
    assert_eq!(
        hash_worktree_file_streaming(&path_clean, true).expect("auto span"),
        compute_object_oid(ObjectKind::Blob, &normalize_crlf_reference(&clean_crlf))
    );
    assert_eq!(
        hash_worktree_file_streaming(&path_clean, false).expect("raw span"),
        compute_object_oid(ObjectKind::Blob, &clean_crlf)
    );
    let _ = std::fs::remove_file(&path_clean);

    // With a lone CR past the 64 KiB boundary: Auto keeps raw, Force normalizes CRLF only.
    let mut with_lone_cr = clean_crlf;
    with_lone_cr[STREAM_HASH_BUF_BYTES + 10] = b'\r';
    with_lone_cr[STREAM_HASH_BUF_BYTES + 11] = b'z';
    let path_lone = temp_test_path("crlf_64k_lone");
    std::fs::write(&path_lone, &with_lone_cr).expect("write lone span");
    assert_eq!(
        hash_worktree_file_streaming(&path_lone, true).expect("auto lone span"),
        compute_object_oid(ObjectKind::Blob, &with_lone_cr)
    );
    assert_eq!(
        hash_worktree_file_streaming_with_mode(&path_lone, StreamCrlfMode::ForceCrlfToLf, || {
            Ok(false)
        })
        .expect("force lone span"),
        compute_object_oid(ObjectKind::Blob, &normalize_crlf_reference(&with_lone_cr))
    );
    let _ = std::fs::remove_file(&path_lone);
}
