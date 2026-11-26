//! Module: fg-core — Streaming Git Blob Hashing & Binary Sniff
//! File Path: crates/fg-core/src/models/streaming_hash.rs
//! Architecture Role: Provides constant-memory (O(1) RAM) streaming SHA-1 Git object hashing
//!   and Git-compatible text/binary census for arbitrarily large worktree files.
//! Dependencies & Triggers: Consumed by status, add, and ODB streaming ingest paths.
//! Responsibilities: Hash arbitrary `Read` streams with 64-bit length headers, sniff binary
//!   prefixes in 8,000 bytes, and hash worktree files under explicit CRLF normalization modes.
//! Exit Semantics & Design Rationale:
//!   - A single fixed 64 KiB stack buffer keeps peak memory constant across Pass 1 and Pass 2.
//!   - `AutoCrlfToLf` mirrors Git's full-file `gather_stats` binary census and defers to raw bytes
//!     when the file looks binary or the staged blob already contains CRLF.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;

use sha1::{Digest, Sha1};

use crate::error::{FractalError, FractalResult};
use crate::models::git_object_id::ObjectKind;
use crate::models::oid::Oid;

/// Maximum prefix bytes inspected when sniffing for binary NUL (`0u8`) bytes (matches Git).
pub const BINARY_SNIFF_BYTES: usize = 8_000;

/// Fixed 64 KiB stack buffer size used by streaming object hashing passes.
pub const STREAM_HASH_BUF_BYTES: usize = 65_536;

/// Stack buffer width for `<type> <u64_len>\0`.
const STREAM_HEADER_BUF_LEN: usize = 32;

/// Controls CRLF->LF normalization behavior during streaming worktree blob hashing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamCrlfMode {
    /// Hash raw file bytes in a single pass with no CRLF conversion.
    Raw,
    /// Normalize `\r\n` to `\n` unconditionally without binary sniffing (matches `CrlfAction::Text`).
    ForceCrlfToLf,
    /// Normalize `\r\n` to `\n` only when the file is non-binary text and the staged blob lacks CRLF
    /// (matches `CrlfAction::Auto`).
    AutoCrlfToLf,
}

#[path = "streaming_hash_stats.rs"]
mod stats;

use self::stats::StreamTextStats;

/// Formats `<kind> <payload_len>\0` into `buffer` and returns the written byte count.
pub(super) fn write_header_u64(
    kind: ObjectKind,
    payload_len: u64,
    buffer: &mut [u8; STREAM_HEADER_BUF_LEN],
) -> usize {
    let mut cursor = std::io::Cursor::new(&mut buffer[..]);
    let _ = write!(cursor, "{} {}\0", kind.as_str(), payload_len);
    cursor.position() as usize
}

/// Fills `buf` from `reader` until full or EOF, retrying `ErrorKind::Interrupted`.
fn read_chunk_resilient<R: Read>(reader: &mut R, buf: &mut [u8]) -> FractalResult<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(read_bytes) => filled += read_bytes,
            Err(io_err) if io_err.kind() == ErrorKind::Interrupted => continue,
            Err(io_err) => return Err(FractalError::Io(io_err)),
        }
    }
    Ok(filled)
}

/// Returns `true` if `prefix` contains a NUL (`0u8`) byte within the first [`BINARY_SNIFF_BYTES`].
pub fn buffer_looks_binary(prefix: &[u8]) -> bool {
    let sniff_len = prefix.len().min(BINARY_SNIFF_BYTES);
    crate::simd::contains_zero_byte_simd(&prefix[..sniff_len])
}

/// Initializes a `Sha1` hasher seeded with the canonical `<kind> <payload_len>\0` Git header.
fn begin_object_hasher(kind: ObjectKind, payload_len: u64) -> Sha1 {
    let mut header = [0u8; STREAM_HEADER_BUF_LEN];
    let header_len = write_header_u64(kind, payload_len, &mut header);
    let mut hasher = Sha1::new();
    hasher.update(&header[..header_len]);
    hasher
}

/// Streams `reader` through `chunk_buf` into `Sha1`, optionally updating `stats`.
fn stream_raw_pass<R: Read>(
    header: (ObjectKind, u64),
    reader: &mut R,
    state: (
        &mut [u8; STREAM_HASH_BUF_BYTES],
        Option<&mut StreamTextStats>,
    ),
) -> FractalResult<Oid> {
    let (kind, declared_len) = header;
    let (chunk_buf, mut stats_opt) = state;
    let mut hasher = begin_object_hasher(kind, declared_len);
    let mut total_read = 0u64;
    loop {
        let read_len = read_chunk_resilient(reader, chunk_buf)?;
        if read_len == 0 {
            break;
        }
        let slice = &chunk_buf[..read_len];
        total_read = total_read.saturating_add(read_len as u64);
        hasher.update(slice);
        if let Some(stats) = stats_opt.as_deref_mut() {
            stats.feed(slice);
        }
    }
    if let Some(stats) = stats_opt {
        stats.finish();
    }
    if total_read != declared_len {
        return Err(FractalError::ObjectCodec(format!(
            "streamed object length mismatch: declared {declared_len} bytes, read {total_read}"
        )));
    }
    Ok(Oid::from_bytes(hasher.finalize().into()))
}

/// Computes a canonical Git [`Oid`] by streaming `reader` in fixed 64 KiB chunks.
///
/// # Errors
/// Returns [`FractalError::Io`] on read errors or [`FractalError::ObjectCodec`] if the number
/// of bytes read from `reader` does not equal `payload_len`.
pub fn compute_object_oid_from_reader<R: Read>(
    kind: ObjectKind,
    payload_len: u64,
    reader: &mut R,
) -> FractalResult<Oid> {
    let mut chunk_buf = [0u8; STREAM_HASH_BUF_BYTES];
    stream_raw_pass((kind, payload_len), reader, (&mut chunk_buf, None))
}

/// Streams one payload slice into `hasher` and advances `total_emitted`.
fn feed_emitted(hasher: &mut Sha1, total_emitted: &mut u64, bytes: &[u8]) {
    if !bytes.is_empty() {
        hasher.update(bytes);
        *total_emitted = total_emitted.saturating_add(bytes.len() as u64);
    }
}

/// Pass 2 for files with `\r\n`: streams CRLF->LF normalized bytes into `Sha1`.
fn hash_crlf_pass2(
    lens: (u64, u64),
    file: &mut File,
    chunk_buf: &mut [u8; STREAM_HASH_BUF_BYTES],
) -> FractalResult<Oid> {
    let (raw_len, normalized_len) = lens;
    let mut hasher = begin_object_hasher(ObjectKind::Blob, normalized_len);

    let (mut total_read, mut total_emitted, mut pending_cr) = (0u64, 0u64, false);
    loop {
        let read_len = read_chunk_resilient(file, chunk_buf)?;
        if read_len == 0 {
            break;
        }
        let slice = &chunk_buf[..read_len];
        total_read = total_read.saturating_add(read_len as u64);
        if pending_cr {
            if slice[0] != b'\n' {
                feed_emitted(&mut hasher, &mut total_emitted, b"\r");
            }
            pending_cr = false;
        }
        let mut span_start = 0usize;
        for (idx, &byte) in slice.iter().enumerate() {
            if byte != b'\r' {
                continue;
            }
            if idx + 1 == slice.len() {
                feed_emitted(&mut hasher, &mut total_emitted, &slice[span_start..idx]);
                span_start = slice.len();
                pending_cr = true;
            } else if slice[idx + 1] == b'\n' {
                feed_emitted(&mut hasher, &mut total_emitted, &slice[span_start..idx]);
                span_start = idx + 1;
            }
        }
        feed_emitted(&mut hasher, &mut total_emitted, &slice[span_start..]);
    }
    if pending_cr {
        feed_emitted(&mut hasher, &mut total_emitted, b"\r");
    }
    if total_read != raw_len || total_emitted != normalized_len {
        return Err(FractalError::ObjectCodec(format!(
            "worktree changed during CRLF normalization: expected raw={raw_len}/norm={normalized_len}, got raw={total_read}/norm={total_emitted}"
        )));
    }
    Ok(Oid::from_bytes(hasher.finalize().into()))
}

/// Hashes a worktree file at `path` as a Git blob in constant O(1) RAM under `mode`.
///
/// Under [`StreamCrlfMode::AutoCrlfToLf`], `staged_has_crlf` is invoked lazily only when the file
/// contains `\r\n` and passes Git's full-file text census; returning `Ok(true)` preserves raw CRLF.
///
/// # Errors
/// Returns [`FractalError::Io`] on open/read/seek failure, propagates errors from `staged_has_crlf`,
/// or returns [`FractalError::ObjectCodec`] if the file changes while streaming.
pub fn hash_worktree_file_streaming_with_mode<F>(
    path: &Path,
    mode: StreamCrlfMode,
    staged_has_crlf: F,
) -> FractalResult<Oid>
where
    F: FnOnce() -> FractalResult<bool>,
{
    let mut file = File::open(path)?;
    let raw_len = file.metadata()?.len();
    if mode == StreamCrlfMode::Raw {
        return compute_object_oid_from_reader(ObjectKind::Blob, raw_len, &mut file);
    }

    let mut chunk_buf = [0u8; STREAM_HASH_BUF_BYTES];
    let mut stats = StreamTextStats::default();
    let raw_oid = stream_raw_pass(
        (ObjectKind::Blob, raw_len),
        &mut file,
        (&mut chunk_buf, Some(&mut stats)),
    )?;
    if stats.crlf == 0
        || (mode == StreamCrlfMode::AutoCrlfToLf && (stats.looks_binary() || staged_has_crlf()?))
    {
        return Ok(raw_oid);
    }

    let normalized_len = raw_len
        .checked_sub(stats.crlf)
        .ok_or_else(|| FractalError::ObjectCodec("normalized length underflow".to_owned()))?;
    file.seek(SeekFrom::Start(0))?;
    hash_crlf_pass2((raw_len, normalized_len), &mut file, &mut chunk_buf)
}

/// Convenience wrapper hashing a worktree file with [`StreamCrlfMode::AutoCrlfToLf`] when
/// `crlf_normalize` is `true` (assuming no staged CRLF) or [`StreamCrlfMode::Raw`] when `false`.
///
/// # Errors
/// Propagates any error returned by [`hash_worktree_file_streaming_with_mode`].
pub fn hash_worktree_file_streaming(path: &Path, crlf_normalize: bool) -> FractalResult<Oid> {
    let mode = if crlf_normalize {
        StreamCrlfMode::AutoCrlfToLf
    } else {
        StreamCrlfMode::Raw
    };
    hash_worktree_file_streaming_with_mode(path, mode, || Ok(false))
}

#[cfg(test)]
#[path = "streaming_hash_tests.rs"]
mod tests;
