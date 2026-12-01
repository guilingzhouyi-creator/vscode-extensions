//! Module: fg-storage — Loose Object Decompression & Header Codec
//! File Path: crates/fg-storage/src/backends/odb_loose_codec.rs
//! Architecture Role: Helper submodule for `OdbRouter` encapsulating thread-local zlib loose
//!   object inflation, header prefix probing, and loose header validation.
//! Dependencies & Triggers: Internal submodule of `crates/fg-storage/src/backends`.
//! Responsibilities: Reuse thread-local flate2 decompressor state to inflate loose Git objects and
//!   parse `<kind> <len>\0` headers without hot-path state reallocations.
//! Exit Semantics & Design Rationale:
//!   - Preserves `OdbRouter`'s corrupt-store vs codec error separation while keeping `odb_router.rs`
//!     under the workspace ELOC budget.
//!
//! Domain Governance Rules: FGT-STO-001 (storage hierarchy), FGT-PRF-001.

use std::cell::RefCell;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::{Decompress, FlushDecompress, Status};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{parse_loose_header, ObjectKind, Oid};

thread_local! {
    pub(super) static LOOSE_DECOMPRESSOR: RefCell<Decompress> = RefCell::new(Decompress::new(true));
}

pub(super) fn inflate_loose_into(raw: &[u8], out: &mut Vec<u8>, path: &Path) -> FractalResult<()> {
    LOOSE_DECOMPRESSOR.with(|cell| {
        if let Ok(mut decomp) = cell.try_borrow_mut() {
            run_loose_inflate(&mut decomp, raw, out, path)
        } else {
            let mut decomp = Decompress::new(true);
            run_loose_inflate(&mut decomp, raw, out, path)
        }
    })
}

fn run_loose_inflate(
    decomp: &mut Decompress,
    raw: &[u8],
    out: &mut Vec<u8>,
    path: &Path,
) -> FractalResult<()> {
    decomp.reset(true);
    out.clear();
    let mut in_pos = 0usize;
    loop {
        if out.len() == out.capacity() {
            out.reserve(64 * 1024);
        }
        let before_in = decomp.total_in();
        let before_out = out.len();
        let status = decomp
            .decompress_vec(&raw[in_pos..], out, FlushDecompress::None)
            .map_err(|io_err| err_loose_inflate(path, &io_err.to_string()))?;
        let used = (decomp.total_in() - before_in) as usize;
        in_pos += used;
        if status == Status::StreamEnd {
            return Ok(());
        }
        if used == 0 && out.len() == before_out && out.len() < out.capacity() {
            return Err(err_loose_inflate(path, "truncated zlib stream"));
        }
    }
}

#[cold]
fn err_loose_inflate(path: &Path, reason: &str) -> FractalError {
    FractalError::CorruptStore(format!(
        "loose object '{}' failed to inflate: {reason}",
        path.display()
    ))
}

#[cold]
fn err_loose_header(path: &Path, reason: impl fmt::Display) -> FractalError {
    FractalError::ObjectCodec(format!(
        "loose object '{}' failed to decode header: {reason}",
        path.display()
    ))
}

pub(super) fn inflate_loose_header(
    decomp: &mut Decompress,
    file: &mut fs::File,
    path: &Path,
) -> FractalResult<Option<(usize, [u8; 64])>> {
    decomp.reset(true);
    let mut in_buf = [0u8; 256];
    let mut out_buf = [0u8; 64];
    let mut out_len = 0usize;
    loop {
        let read_len = file.read(&mut in_buf)?;
        if read_len == 0 {
            if let Some(nul_pos) = out_buf[..out_len].iter().position(|&byte| byte == 0) {
                return Ok(Some((nul_pos, out_buf)));
            }
            return Err(err_loose_header(path, "truncated zlib stream"));
        }
        let mut in_pos = 0usize;
        while in_pos < read_len {
            let before_in = decomp.total_in();
            let before_out = decomp.total_out();
            let status = decomp
                .decompress(
                    &in_buf[in_pos..read_len],
                    &mut out_buf[out_len..],
                    FlushDecompress::None,
                )
                .map_err(|err| err_loose_header(path, err))?;
            let used = (decomp.total_in() - before_in) as usize;
            let produced = (decomp.total_out() - before_out) as usize;
            in_pos += used;
            out_len += produced;
            if let Some(nul_pos) = out_buf[..out_len].iter().position(|&byte| byte == 0) {
                return Ok(Some((nul_pos, out_buf)));
            }
            if status == Status::StreamEnd {
                return Err(FractalError::ObjectCodec(
                    "missing NUL delimiter in loose object header".into(),
                ));
            }
            if out_len == out_buf.len() {
                return Ok(None);
            }
            if used == 0 && produced == 0 {
                return Err(err_loose_header(path, "truncated zlib stream"));
            }
        }
    }
}

pub(super) fn parse_loose_header_prefix(header_bytes: &[u8], oid: &Oid) -> FractalResult<u64> {
    let header = std::str::from_utf8(header_bytes).map_err(|_| {
        FractalError::ObjectCodec(format!(
            "loose object {}: invalid UTF-8 header",
            oid.to_hex()
        ))
    })?;
    let (type_str, len_str) = header.split_once(' ').ok_or_else(|| {
        FractalError::ObjectCodec(format!(
            "loose object {}: missing space in header",
            oid.to_hex()
        ))
    })?;
    if ObjectKind::from_header_name(type_str).is_none() {
        return Err(FractalError::ObjectCodec(format!(
            "loose object {}: unknown object type '{type_str}'",
            oid.to_hex()
        )));
    }
    len_str.parse::<u64>().map_err(|_| {
        FractalError::ObjectCodec(format!(
            "loose object {}: invalid header length '{len_str}'",
            oid.to_hex()
        ))
    })
}

/// Splits `"<type> <len>\0"` from a loose object's uncompressed bytes.
///
/// # Errors
///
/// Returns [`FractalError::ObjectCodec`] when the header is absent, names an unknown type, declares a
/// length that disagrees with the payload, or is not NUL-terminated.
pub(super) fn split_object_header(raw: &[u8], oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
    let (kind, payload) = parse_loose_header(raw).map_err(|err| {
        FractalError::ObjectCodec(format!("loose object {}: {err}", oid.to_hex()))
    })?;
    Ok((kind, payload.to_vec()))
}
