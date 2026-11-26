//! Module: fg-storage — Reusable Packfile Inflate Scratch & Bounded Delta Cache
//! File Path: crates/fg-storage/src/backends/pack_inflate_cache.rs
//! Architecture Role: Provides thread-local reusable `flate2::Decompress` state, scratch
//!   buffers, and bounded delta-base cache types for `PackFile`.
//! Dependencies & Triggers: Consumed by `crate::backends::pack_file`.
//! Responsibilities: Eliminate per-object zlib state and buffer allocations during pack reads
//!   and sequential pack indexing while enforcing declared-size bounds.
//!
//! Domain Governance Rules: FGT-STO-001 (pack reader safety), FGT-PRF-001 (bounded memory).

use std::cell::RefCell;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use flate2::{Decompress, FlushDecompress, Status};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FastOidMap, ObjectKind, Oid};
use fg_pools::ShardedSieveCache;

use crate::backends::pack_file::{DeltaBaseSource, PackBuffer, PackFile, MAX_CHAIN_DEPTH};

/// Ceiling on initial `Vec::with_capacity` preallocation from untrusted pack headers.
pub(crate) const MAX_PREALLOC_BYTES: usize = 64 * 1024;

/// Maximum retained `out_buf` capacity in thread-local [`InflateScratch`] across calls (2 MiB).
pub(crate) const MAX_RETAINED_PACK_SCRATCH: usize = 2 * 1024 * 1024;

/// Bounded per-pack cache budget (64 MiB) for `index_objects` base lookup.
pub(crate) const INDEX_CACHE_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Bounded per-pack delta-base cache budget (32 MiB) for `read_at_depth`.
pub(crate) const DELTA_BASE_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Maximum single resolved delta-base object cached in `delta_cache` (8 MiB).
pub(crate) const MAX_CACHED_DELTA_BASE_BYTES: usize = 8 * 1024 * 1024;

/// Cached resolved delta-base object along with the chain depth consumed to build it.
#[derive(Clone)]
pub(crate) struct CachedDeltaEntry {
    pub(crate) kind: ObjectKind,
    pub(crate) payload: Arc<[u8]>,
    pub(crate) depth_used: usize,
}

/// Reusable decompression state and I/O scratch buffers (`FGT-PRF-001`).
pub(crate) struct InflateScratch {
    pub(crate) decomp: Decompress,
    pub(crate) in_buf: Vec<u8>,
    pub(crate) out_buf: Vec<u8>,
}

impl InflateScratch {
    pub(crate) fn new() -> Self {
        Self {
            decomp: Decompress::new(true),
            in_buf: vec![0u8; 16 * 1024],
            out_buf: Vec::with_capacity(MAX_PREALLOC_BYTES),
        }
    }
}

thread_local! {
    static PACK_SCRATCH: RefCell<InflateScratch> = RefCell::new(InflateScratch::new());
}

/// Constructs a bounded scan-resistant delta-base SIEVE cache for a `PackFile`.
pub(crate) fn new_delta_cache() -> ShardedSieveCache<u64, CachedDeltaEntry> {
    ShardedSieveCache::new(DELTA_BASE_CACHE_BYTES)
}

/// Runs `op` with a thread-local reusable [`InflateScratch`], falling back on re-entrancy.
pub(crate) fn with_pack_scratch<T>(
    op: impl FnOnce(&mut InflateScratch) -> FractalResult<T>,
) -> FractalResult<T> {
    PACK_SCRATCH.with(|cell| {
        let mut fallback;
        let mut borrowed = cell.try_borrow_mut();
        let scratch = match borrowed {
            Ok(ref mut guard) => &mut **guard,
            Err(_) => {
                fallback = InflateScratch::new();
                &mut fallback
            }
        };
        let outcome = op(scratch);
        if scratch.out_buf.capacity() > MAX_RETAINED_PACK_SCRATCH {
            scratch.out_buf.clear();
            scratch.out_buf.shrink_to(MAX_PREALLOC_BYTES);
        }
        outcome
    })
}

/// Inflates a single zlib stream at `start` into `scratch.out_buf`, returning bytes consumed.
pub(crate) fn inflate_pack_stream(
    buffer: &PackBuffer,
    path: &Path,
    start: usize,
    declared_size: usize,
    offset: u64,
    scratch: &mut InflateScratch,
) -> FractalResult<usize> {
    let InflateScratch {
        decomp,
        in_buf,
        out_buf,
    } = scratch;
    decomp.reset(true);
    out_buf.clear();
    let target_cap = declared_size.min(MAX_PREALLOC_BYTES);
    if out_buf.capacity() < target_cap {
        out_buf.reserve(target_cap - out_buf.capacity());
    }
    let mut file_cursor = start as u64;
    let mut buf_pos = 0usize;
    let mut buf_len = 0usize;
    loop {
        let input: &[u8] = match buffer {
            PackBuffer::Memory(bytes) => {
                let tail = bytes
                    .get(start..)
                    .ok_or_else(|| corrupt_pack(path, offset, "no payload region"))?;
                &tail[decomp.total_in() as usize..]
            }
            PackBuffer::Windowed(reader) => {
                if buf_pos == buf_len {
                    buf_len = reader.read_into_at(file_cursor, in_buf)?;
                    buf_pos = 0;
                    if buf_len == 0 {
                        return Err(corrupt_pack(path, offset, "truncated zlib stream"));
                    }
                    file_cursor += buf_len as u64;
                }
                &in_buf[buf_pos..buf_len]
            }
        };
        if out_buf.len() == out_buf.capacity() {
            let step = declared_size
                .saturating_sub(out_buf.len())
                .clamp(4096, 64 * 1024);
            out_buf.reserve(step);
        }
        let before_in = decomp.total_in();
        let before_out = out_buf.len();
        let status = decomp
            .decompress_vec(input, out_buf, FlushDecompress::None)
            .map_err(|err| corrupt_pack(path, offset, err))?;
        let used = (decomp.total_in() - before_in) as usize;
        buf_pos += used;
        if out_buf.len() > declared_size {
            return Err(corrupt_pack(path, offset, "inflated past declared size"));
        }
        if status == Status::StreamEnd {
            break;
        }
        if used == 0 && out_buf.len() == before_out && out_buf.len() < out_buf.capacity() {
            return Err(corrupt_pack(path, offset, "truncated zlib stream"));
        }
    }
    if out_buf.len() != declared_size {
        return Err(corrupt_pack(path, offset, "inflated length mismatch"));
    }
    Ok(decomp.total_in() as usize)
}

/// Location parameters for [`inflate_pack_prefix`].
pub(crate) struct PackPrefixQuery<'a> {
    pub(crate) path: &'a Path,
    pub(crate) start: usize,
    pub(crate) offset: u64,
}

/// Inflates at most 32 uncompressed header bytes of a zlib stream into a fixed stack buffer.
pub(crate) fn inflate_pack_prefix(
    buffer: &PackBuffer,
    query: PackPrefixQuery<'_>,
    scratch: &mut InflateScratch,
) -> FractalResult<(usize, [u8; 32])> {
    const PREFIX_CAP: usize = 32;
    let InflateScratch { decomp, in_buf, .. } = scratch;
    decomp.reset(true);
    let mut out_prefix = [0u8; PREFIX_CAP];
    let mut out_len = 0usize;
    let mut file_cursor = query.start as u64;
    let mut buf_pos = 0usize;
    let mut buf_len = 0usize;
    loop {
        let input: &[u8] = match buffer {
            PackBuffer::Memory(bytes) => {
                let tail = bytes
                    .get(query.start..)
                    .ok_or_else(|| corrupt_pack(query.path, query.offset, "no payload region"))?;
                &tail[decomp.total_in() as usize..]
            }
            PackBuffer::Windowed(reader) => {
                if buf_pos == buf_len {
                    buf_len = reader.read_into_at(file_cursor, in_buf)?;
                    buf_pos = 0;
                    if buf_len == 0 {
                        return Err(corrupt_pack(
                            query.path,
                            query.offset,
                            "truncated zlib stream",
                        ));
                    }
                    file_cursor += buf_len as u64;
                }
                &in_buf[buf_pos..buf_len]
            }
        };
        let before_in = decomp.total_in();
        let before_out = decomp.total_out();
        let status = decomp
            .decompress(input, &mut out_prefix[out_len..], FlushDecompress::None)
            .map_err(|err| corrupt_pack(query.path, query.offset, err))?;
        let used = (decomp.total_in() - before_in) as usize;
        let produced = (decomp.total_out() - before_out) as usize;
        buf_pos += used;
        out_len += produced;
        if status == Status::StreamEnd || out_len == PREFIX_CAP {
            break;
        }
        if used == 0 && produced == 0 {
            return Err(corrupt_pack(
                query.path,
                query.offset,
                "truncated zlib stream",
            ));
        }
    }
    Ok((out_len, out_prefix))
}

/// Resolves evicted intra-pack `REF_DELTA` bases via indexed offset before hitting external stores.
pub(crate) struct IndexDeltaSource<'a> {
    pub(crate) pack: &'a PackFile,
    pub(crate) resolver: &'a dyn DeltaBaseSource,
    pub(crate) by_offset: &'a ShardedSieveCache<u64, (ObjectKind, Arc<[u8]>)>,
    pub(crate) oid_to_offset: &'a FastOidMap<u64>,
}

impl DeltaBaseSource for IndexDeltaSource<'_> {
    fn read_base(&self, oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
        self.read_base_with_depth(oid, MAX_CHAIN_DEPTH)
    }

    fn read_base_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<(ObjectKind, Vec<u8>)> {
        if let Some(&base_offset) = self.oid_to_offset.get(oid) {
            if let Some((kind, payload)) = self.by_offset.get(&base_offset) {
                return Ok((kind, payload.as_ref().to_vec()));
            }
            let mut budget = remaining_depth;
            let (base, _) = self
                .pack
                .read_at_depth(base_offset, self, &mut budget, true)?;
            return Ok((base.kind, base.payload));
        }
        self.resolver.read_base_with_depth(oid, remaining_depth)
    }
}

#[cold]
pub(crate) fn corrupt_pack(path: &Path, offset: u64, detail: impl fmt::Display) -> FractalError {
    FractalError::CorruptStore(format!(
        "packfile '{}' object at offset {offset}: {detail}",
        path.display()
    ))
}
