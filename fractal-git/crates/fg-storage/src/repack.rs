//! Module: fg-storage::repack — Object Repack & Packfile Consolidation Engine
//! File Path: crates/fg-storage/src/repack.rs
//! Architecture Role: Consolidates loose Git objects into high-density Git Packfile v2 streams with
//!   sliding-window delta compression and generates canonical Index v2 files.
//! Dependencies & Triggers: Consumed by Taxis CLI `repack` command and background async workers.
//! Responsibilities: Scan loose objects, coordinate delta compression, atomically publish .pack and .idx,
//!   and safely purge redundant loose objects.
//! Exit Semantics & Design Rationale:
//!   - Atomic write-and-rename prevents partial pack visibility during generation.
//!   - Verification pass ensures every packed object decodes before loose objects are deleted.
//!   - Background async spawning allows zero-blocking auto-repack triggers.
//!   - Zero-transient allocation: extraction helpers hoist allocation outside directory loops.
//!
//! Domain Governance Rules: FGT-STO-001, FGT-COR-001, FGT-PRF-001.

use flate2::{Decompress, FlushDecompress, Status};
use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use fg_algorithms::pack::{
    find_pack_deltas, PackDeltaChain, PackDeltaItem, DEFAULT_DELTA_WINDOW, MAX_DELTA_DEPTH,
};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{parse_loose_header, ObjectKind, Oid};

use crate::backends::idx_file::PackIndex;
use crate::backends::idx_writer::IdxWriter;
use crate::backends::pack_file::{DeltaBaseSource, PackFile};
use crate::backends::pack_writer::{PackEntryMeta, PackWriter};

/// Configuration options controlling object consolidation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepackOptions {
    /// Window size for sliding-window delta compression (default: 10).
    pub window_size: usize,
    /// Maximum allowed delta chain depth (default: 50).
    pub max_depth: usize,
    /// Whether to preserve loose objects after packing (default: false).
    pub keep_loose: bool,
    /// Minimum count of loose objects required to trigger an automatic repack (default: 128).
    pub auto_repack_threshold: usize,
    /// Enable low-disk pack slicing mode (default: false).
    pub low_disk: bool,
    /// Maximum byte size of a pack slice in low-disk mode (default: 64MB).
    pub max_pack_bytes: u64,
}

impl Default for RepackOptions {
    fn default() -> Self {
        Self {
            window_size: DEFAULT_DELTA_WINDOW,
            max_depth: MAX_DELTA_DEPTH,
            keep_loose: false,
            auto_repack_threshold: 128,
            low_disk: false,
            max_pack_bytes: 64 * 1024 * 1024,
        }
    }
}

/// One published packfile/Index pair produced by a repack run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepackArtifact {
    /// OID of the published packfile.
    pub pack_oid: Oid,
    /// OID of the published Index v2 file.
    pub idx_oid: Oid,
    /// Published packfile size in bytes.
    pub pack_bytes: u64,
    /// Number of objects stored in the packfile.
    pub objects_packed: usize,
}

/// Execution summary returned upon successful repack completion.
///
/// Low-disk mode publishes one artifact per micro-pack slice, so the aggregate counters
/// ([`Self::objects_packed`], [`Self::objects_verified`], [`Self::total_pack_bytes`]) cover every
/// published pack while the single-pack projection fields describe the *first* published pack and
/// kept in lockstep with `artifacts[0]` for existing callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepackReport {
    /// OID of the first published packfile (equals `artifacts[0].pack_oid`).
    pub pack_oid: Oid,
    /// OID of the first published Index v2 file (equals `artifacts[0].idx_oid`).
    pub idx_oid: Oid,
    /// Aggregate number of objects packed across every published packfile.
    pub objects_packed: usize,
    /// Entries decoded from the freshly written packs and matched against their recorded ids.
    pub objects_verified: usize,
    /// Size of the first published packfile (equals `artifacts[0].pack_bytes`).
    pub pack_bytes: u64,
    /// Aggregate packfile bytes across every published pack (equals `pack_bytes` for one pack).
    pub total_pack_bytes: u64,
    /// Every published pack/idx pair in publication order.
    pub artifacts: Vec<RepackArtifact>,
    pub loose_pruned: usize,
    pub duration_ms: u64,
}

/// Marker emitted when a freshly written pack fails replay verification.
pub const REPACK_BLOCKED_MARKER: &str = "[REPACK_BLOCKED]";

/// Byte count of a Git pack v2 header: magic, version, and object count.
const PACK_HEADER_LEN: usize = 12;

/// Byte count of one SHA-1 digest.
const SHA1_LEN: usize = 20;

/// Byte count of the pack-sha plus index-sha trailer of an Index v2 file.
const IDX_TRAILER_LEN: usize = SHA1_LEN * 2;

/// Replay facts proving a written pack and index agree with the objects they replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackReplayReport {
    /// Number of entries decoded from the pack and matched against their recorded ids.
    pub objects_verified: usize,
}

/// Turns a replay finding into a store error carrying [`REPACK_BLOCKED_MARKER`].
fn blocked_repack(detail: impl std::fmt::Display) -> FractalError {
    FractalError::CorruptStore(format!("{REPACK_BLOCKED_MARKER} {detail}"))
}

/// Resolver that refuses `REF_DELTA` bases outside a pack written by this run.
///
/// [`PackWriter`] only emits `OBJ_OFS_DELTA`, so any external-base request means the written pack
/// is not self-contained; consulting another store would validate an object this pack cannot
/// reconstruct on its own.
struct PackOnlyBase;

impl DeltaBaseSource for PackOnlyBase {
    fn read_base(&self, oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
        Err(blocked_repack(format!(
            "newly written pack entry references external base {}",
            oid.to_hex()
        )))
    }
}

/// Verifies pack and index SHA-1 trailers and cross-file pack-sha linkage, returning `(pack_bytes, pack_payload_end, idx_bytes)`.
fn verify_pack_and_idx_trailers(
    pack_path: &Path,
    idx_path: &Path,
) -> FractalResult<(Vec<u8>, usize, Vec<u8>)> {
    let pack_bytes = fs::read(pack_path)?;
    if pack_bytes.len() < PACK_HEADER_LEN + SHA1_LEN {
        return Err(blocked_repack(format!(
            "pack '{}' is {} bytes, shorter than a header plus trailer",
            pack_path.display(),
            pack_bytes.len()
        )));
    }
    let pack_payload_end = pack_bytes.len() - SHA1_LEN;
    let pack_trailer = &pack_bytes[pack_payload_end..];
    let pack_digest = Sha1::digest(&pack_bytes[..pack_payload_end]);
    if pack_trailer != pack_digest.as_slice() {
        return Err(blocked_repack(format!(
            "pack '{}' trailer does not match its SHA-1",
            pack_path.display()
        )));
    }

    let idx_bytes = fs::read(idx_path)?;
    if idx_bytes.len() < IDX_TRAILER_LEN {
        return Err(blocked_repack(format!(
            "index '{}' is {} bytes, shorter than its two-SHA-1 trailer",
            idx_path.display(),
            idx_bytes.len()
        )));
    }
    let idx_payload_end = idx_bytes.len() - SHA1_LEN;
    let idx_digest = Sha1::digest(&idx_bytes[..idx_payload_end]);
    if &idx_bytes[idx_payload_end..] != idx_digest.as_slice() {
        return Err(blocked_repack(format!(
            "index '{}' trailer does not match its SHA-1",
            idx_path.display()
        )));
    }
    let idx_pack_sha_start = idx_payload_end - SHA1_LEN;
    if &idx_bytes[idx_pack_sha_start..idx_payload_end] != pack_trailer {
        return Err(blocked_repack(format!(
            "index '{}' does not name pack '{}'",
            idx_path.display(),
            pack_path.display()
        )));
    }

    Ok((pack_bytes, pack_payload_end, idx_bytes))
}

/// Verifies contiguous entry offsets and index lookup fidelity, returning entries sorted in
/// pack-offset order. Per-entry IEEE CRC32 is verified once during `PackFile::index_objects`.
fn verify_pack_extent_contiguity<'a>(
    paths: (&Path, &Path),
    idx_and_end: (Vec<u8>, usize),
    entries: &'a [PackEntryMeta],
) -> FractalResult<Vec<&'a PackEntryMeta>> {
    let (pack_path, idx_path) = paths;
    let (idx_bytes, pack_payload_end) = idx_and_end;
    let index = PackIndex::parse(idx_path.to_path_buf(), idx_bytes)?;
    if index.object_count() != entries.len() {
        return Err(blocked_repack(format!(
            "index '{}' lists {} objects but the pack contains {}",
            idx_path.display(),
            index.object_count(),
            entries.len()
        )));
    }

    let mut ordered: Vec<&PackEntryMeta> = entries.iter().collect();
    ordered.sort_by_key(|entry| entry.offset);
    let mut expected_offset = PACK_HEADER_LEN as u64;
    for (position, entry) in ordered.iter().enumerate() {
        if entry.offset != expected_offset {
            return Err(blocked_repack(format!(
                "entry at offset {} is not contiguous with the extent ending at {}",
                entry.offset, expected_offset
            )));
        }
        if index.lookup(&entry.oid) != Some(entry.offset) {
            return Err(blocked_repack(format!(
                "index '{}' does not map object {} to offset {}",
                idx_path.display(),
                entry.oid.to_hex(),
                entry.offset
            )));
        }
        let entry_end = ordered
            .get(position + 1)
            .map_or(pack_payload_end as u64, |next| next.offset);
        if entry_end <= entry.offset || entry_end > pack_payload_end as u64 {
            let oid_hex = entry.oid.to_hex();
            let start = entry.offset;
            return Err(blocked_repack(format!(
                "verify pack entry: entry {oid_hex} has invalid extent {start}..{entry_end}"
            )));
        }
        expected_offset = entry_end;
    }
    if expected_offset != pack_payload_end as u64 {
        let path = pack_path.display();
        let trailing_bytes = pack_payload_end as u64 - expected_offset;
        return Err(blocked_repack(format!(
            "verify pack file: pack '{path}' leaves {trailing_bytes} unreferenced bytes after the last object"
        )));
    }

    Ok(ordered)
}

/// Verifies a freshly written pack and index by replaying every object once with cached delta bases.
///
/// # Errors
///
/// Returns [`FractalError::Io`] when either file cannot be read, and
/// [`FractalError::CorruptStore`] whose message starts with [`REPACK_BLOCKED_MARKER`] when the pack
/// trailer, the index trailer, an index offset or CRC, the entry layout, or any decoded object id
/// disagrees with what the writer reported.
pub fn verify_written_pack(
    pack_path: &Path,
    idx_path: &Path,
    entries: &[PackEntryMeta],
) -> FractalResult<PackReplayReport> {
    let (pack_bytes, pack_payload_end, idx_bytes) =
        verify_pack_and_idx_trailers(pack_path, idx_path)?;
    let ordered = verify_pack_extent_contiguity(
        (pack_path, idx_path),
        (idx_bytes, pack_payload_end),
        entries,
    )?;

    let pack = PackFile::parse(pack_path.to_path_buf(), pack_bytes)?;
    if pack.object_count() as usize != entries.len() {
        let path = pack_path.display();
        let declared = pack.object_count();
        let actual = entries.len();
        return Err(blocked_repack(format!(
            "verify pack header: pack '{path}' header declares {declared} objects but the writer reported {actual}"
        )));
    }

    let (_, indexed_entries) = pack.index_objects(&PackOnlyBase).map_err(|error| {
        blocked_repack(format!(
            "verify pack replay: pack '{}' cannot be replayed: {error}",
            pack_path.display()
        ))
    })?;
    if indexed_entries.len() != ordered.len() {
        return Err(blocked_repack(format!(
            "verify pack replay: indexed {} entries, expected {}",
            indexed_entries.len(),
            ordered.len()
        )));
    }
    for (actual, expected) in indexed_entries.iter().zip(ordered.iter()) {
        if actual.offset != expected.offset || actual.crc32 != expected.crc32 {
            return Err(blocked_repack(format!(
                "verify pack replay: layout mismatch at offset {} vs expected {}",
                actual.offset, expected.offset
            )));
        }
        if actual.oid != expected.oid {
            let offset = expected.offset;
            let actual_hex = actual.oid.to_hex();
            let expected_hex = expected.oid.to_hex();
            return Err(blocked_repack(format!(
                "verify pack payload: pack entry at offset {offset} decodes to {actual_hex} instead of expected {expected_hex}"
            )));
        }
    }

    Ok(PackReplayReport {
        objects_verified: entries.len(),
    })
}

/// Makes directory-entry changes durable on platforms that expose directory handles.
#[cfg(unix)]
fn sync_directory(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

/// Directory handles are not syncable through the Windows standard library.
#[cfg(not(unix))]
fn sync_directory(_dir: &Path) {}

/// Lightweight metadata for one loose object discovered before lazy inflation.
struct LooseMeta {
    oid: Oid,
    path: PathBuf,
    compressed_len: u64,
}

/// Inflates `compressed` into `out` reusing `decompressor`.
fn inflate_with_reused_decomp(
    decompressor: &mut Decompress,
    compressed: &[u8],
    out: &mut Vec<u8>,
) -> Option<()> {
    decompressor.reset(true);
    out.clear();
    let cap = compressed.len().saturating_mul(2).clamp(256, 64 * 1024);
    if out.capacity() < cap {
        out.reserve(cap - out.capacity());
    }
    let mut in_offset = 0usize;
    loop {
        if out.len() == out.capacity() {
            out.reserve(4096);
        }
        let before_in = decompressor.total_in() as usize;
        let before_out = out.len();
        let status = decompressor
            .decompress_vec(&compressed[in_offset..], out, FlushDecompress::None)
            .ok()?;
        let consumed = (decompressor.total_in() as usize).saturating_sub(before_in);
        in_offset += consumed;
        if status == Status::StreamEnd {
            return Some(());
        }
        if consumed == 0 && out.len() == before_out && out.len() < out.capacity() {
            return None;
        }
    }
}

/// Inflates one loose object from disk reusing caller buffers without `Vec::drain` shifts.
fn inflate_loose_file(
    decompressor: &mut Decompress,
    compressed_buf: &mut Vec<u8>,
    inflate_buf: &mut Vec<u8>,
    meta: &LooseMeta,
) -> FractalResult<(Oid, ObjectKind, Vec<u8>)> {
    compressed_buf.clear();
    let mut file = File::open(&meta.path)?;
    if let Ok(len) = usize::try_from(meta.compressed_len) {
        compressed_buf.reserve(len);
    }
    file.read_to_end(compressed_buf)?;
    inflate_with_reused_decomp(decompressor, compressed_buf, inflate_buf).ok_or_else(|| {
        FractalError::CorruptStore(format!(
            "loose object '{}' failed zlib inflation",
            meta.path.display()
        ))
    })?;
    let (kind, payload) = parse_loose_header(inflate_buf)?;
    Ok((meta.oid, kind, payload.to_vec()))
}

/// Scans loose object metadata `(Oid, PathBuf, compressed_len)` lazily without inflating payloads.
fn scan_loose_metadata(git_dir: &Path) -> FractalResult<Vec<LooseMeta>> {
    let objects_dir = git_dir.join("objects");
    if !objects_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut found = Vec::new();
    let mut hex_buf = String::with_capacity(40);
    for entry_res in fs::read_dir(&objects_dir)? {
        let entry = entry_res?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir_name = entry.file_name();
        let dir_str = dir_name.to_string_lossy();
        if dir_str.len() != 2 || !dir_str.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        for sub_res in fs::read_dir(entry.path())? {
            let sub = sub_res?;
            if !sub.file_type()?.is_file() {
                continue;
            }
            let file_name = sub.file_name();
            let Some(file_str) = file_name.to_str() else {
                continue;
            };
            if file_str.len() != 38 || !file_str.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            hex_buf.clear();
            hex_buf.push_str(&dir_str);
            hex_buf.push_str(file_str);
            let Ok(oid) = Oid::from_hex(&hex_buf) else {
                continue;
            };
            let compressed_len = sub.metadata().map(|meta| meta.len()).unwrap_or(0);
            found.push(LooseMeta {
                oid,
                path: sub.path(),
                compressed_len,
            });
        }
    }
    Ok(found)
}

/// Entry count threshold at or above which `scan_loose_objects` fans out across worker threads.
const PARALLEL_SCAN_THRESHOLD: usize = 64;

/// Inflates a slice of loose object metadata sequentially while reusing one zlib state and buffers.
fn inflate_loose_chunk(entries: &[LooseMeta]) -> FractalResult<Vec<(Oid, ObjectKind, Vec<u8>)>> {
    let mut decompressor = Decompress::new(true);
    let mut compressed_buf = Vec::new();
    let mut inflate_buf = Vec::new();
    let mut found = Vec::with_capacity(entries.len());
    for meta in entries {
        found.push(inflate_loose_file(
            &mut decompressor,
            &mut compressed_buf,
            &mut inflate_buf,
            meta,
        )?);
    }
    Ok(found)
}

/// Scans and loads loose objects from `.git/objects/??/*`.
pub fn scan_loose_objects(git_dir: &Path) -> FractalResult<Vec<(Oid, ObjectKind, Vec<u8>)>> {
    let entries = scan_loose_metadata(git_dir)?;
    if entries.len() < PARALLEL_SCAN_THRESHOLD {
        return inflate_loose_chunk(&entries);
    }

    let worker_count = thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(1))
        .clamp(1, 8)
        .min(entries.len());
    if worker_count <= 1 {
        return inflate_loose_chunk(&entries);
    }

    let chunk_size = entries.len().div_ceil(worker_count);
    let chunk_results = thread::scope(|scope| -> FractalResult<Vec<_>> {
        let mut handles = Vec::with_capacity(worker_count);
        for chunk in entries.chunks(chunk_size) {
            handles.push(scope.spawn(move || inflate_loose_chunk(chunk)));
        }
        let mut collected = Vec::with_capacity(handles.len());
        for handle in handles {
            let chunk_out = handle.join().map_err(|_| {
                FractalError::CorruptStore("loose object inflate worker panicked".to_owned())
            })??;
            collected.push(chunk_out);
        }
        Ok(collected)
    })?;
    let total: usize = chunk_results.iter().map(Vec::len).sum();
    let mut found = Vec::with_capacity(total);
    for chunk_out in chunk_results {
        found.extend(chunk_out);
    }
    Ok(found)
}

/// Stages, verifies, atomically publishes, and optionally prunes loose objects for one delta slice.
fn finalize_and_publish_slice(
    git_dir: &Path,
    pack_dir: &Path,
    chains: &[PackDeltaChain],
    staging_tag: &str,
    keep_loose: bool,
    replay_context: &str,
) -> FractalResult<(RepackArtifact, usize, usize)> {
    let staging_pack_path = pack_dir.join(format!("staging_pack_{staging_tag}.tmp"));
    let staging_idx_path = pack_dir.join(format!("staging_idx_{staging_tag}.tmp"));

    let (pack_oid, entries, pack_bytes) = {
        let pack_file = File::create(&staging_pack_path)?;
        let (pack_oid, entries) = PackWriter::write_pack(chains, &pack_file)?;
        pack_file.sync_all()?;
        let pack_bytes = pack_file.metadata()?.len();
        (pack_oid, entries, pack_bytes)
    };

    let idx_oid = {
        let idx_file = File::create(&staging_idx_path)?;
        let idx_oid = IdxWriter::write_idx(entries.clone(), &pack_oid, &idx_file)?;
        idx_file.sync_all()?;
        idx_oid
    };

    let replay = match verify_written_pack(&staging_pack_path, &staging_idx_path, &entries) {
        Ok(report) => report,
        Err(error) => {
            let _ = fs::remove_file(&staging_pack_path);
            let _ = fs::remove_file(&staging_idx_path);
            return Err(blocked_repack(format!("{replay_context}: {error}")));
        }
    };

    let pack_hex = pack_oid.to_hex();
    let final_pack_path = pack_dir.join(format!("pack-{pack_hex}.pack"));
    let final_idx_path = pack_dir.join(format!("pack-{pack_hex}.idx"));

    fs::rename(&staging_pack_path, &final_pack_path)?;
    fs::rename(&staging_idx_path, &final_idx_path)?;
    sync_directory(pack_dir);

    let mut loose_pruned = 0;
    if !keep_loose {
        let objects_root = git_dir.join("objects");
        for chain in chains {
            let hex = chain.oid.to_hex();
            let (dir_prefix, file_suffix) = hex.split_at(2);
            let loose_path = objects_root.join(dir_prefix).join(file_suffix);
            if loose_path.is_file() && fs::remove_file(&loose_path).is_ok() {
                loose_pruned += 1;
            }
        }
    }

    let artifact = RepackArtifact {
        pack_oid,
        idx_oid,
        pack_bytes,
        objects_packed: chains.len(),
    };
    Ok((artifact, replay.objects_verified, loose_pruned))
}

/// Primary repack engine entry point.
pub struct RepackEngine;

impl RepackEngine {
    /// Consolidates all loose objects in `git_dir` into a single new Packfile and Index v2.
    pub fn repack_repository(
        git_dir: &Path,
        options: &RepackOptions,
    ) -> FractalResult<Option<RepackReport>> {
        if options.low_disk {
            return Self::repack_repository_low_disk(git_dir, options);
        }

        let start_time = Instant::now();
        let loose_objects = scan_loose_objects(git_dir)?;
        if loose_objects.is_empty() {
            return Ok(None);
        }

        let count = loose_objects.len();
        let delta_items: Vec<PackDeltaItem> = loose_objects
            .into_iter()
            .map(|(oid, kind, payload)| PackDeltaItem::new(oid, kind, payload))
            .collect();
        let chains = find_pack_deltas(delta_items, options.window_size, options.max_depth);

        let pack_dir = git_dir.join("objects").join("pack");
        fs::create_dir_all(&pack_dir)?;

        let staging_tag = std::process::id().to_string();
        let (artifact, objects_verified, loose_pruned) = finalize_and_publish_slice(
            git_dir,
            &pack_dir,
            &chains,
            &staging_tag,
            options.keep_loose,
            "repack replay failed before publishing",
        )?;

        let duration_ms = start_time.elapsed().as_millis() as u64;

        Ok(Some(RepackReport {
            pack_oid: artifact.pack_oid,
            idx_oid: artifact.idx_oid,
            objects_packed: count,
            objects_verified,
            pack_bytes: artifact.pack_bytes,
            total_pack_bytes: artifact.pack_bytes,
            artifacts: vec![artifact],
            loose_pruned,
            duration_ms,
        }))
    }

    /// Progressively repacks loose objects in pack slices (default 64MB, see
    /// [`RepackOptions::max_pack_bytes`]), immediately purging each slice's loose objects upon
    /// verification to prevent low-disk deadlocks. Every published slice is recorded in
    /// [`RepackReport::artifacts`]; the aggregate bytes are reported in
    /// [`RepackReport::total_pack_bytes`].
    pub fn repack_repository_low_disk(
        git_dir: &Path,
        options: &RepackOptions,
    ) -> FractalResult<Option<RepackReport>> {
        use std::fmt::Write as _;

        let start_time = Instant::now();
        let loose_meta = scan_loose_metadata(git_dir)?;
        if loose_meta.is_empty() {
            return Ok(None);
        }

        let pack_dir = git_dir.join("objects").join("pack");
        fs::create_dir_all(&pack_dir)?;

        // Inflate and pack one bounded slice at a time so low-disk mode never buffers every
        // uncompressed loose object in RAM simultaneously.
        let slice_limit = options.max_pack_bytes.max(1024 * 1024);
        let mut total_packed = 0;
        let mut total_verified = 0;
        let mut total_pack_bytes = 0;
        let mut total_pruned = 0;
        let mut artifacts: Vec<RepackArtifact> = Vec::new();
        let mut decompressor = Decompress::new(true);
        let mut compressed_buf = Vec::new();
        let mut inflate_buf = Vec::new();
        let mut delta_items: Vec<PackDeltaItem> = Vec::new();
        let mut current_slice_bytes: u64 = 0;
        let mut slice_idx = 0usize;

        let process_id = std::process::id();
        let mut staging_tag = String::with_capacity(32);
        let mut replay_ctx = String::with_capacity(64);

        for meta in &loose_meta {
            let (oid, kind, payload) = inflate_loose_file(
                &mut decompressor,
                &mut compressed_buf,
                &mut inflate_buf,
                meta,
            )?;
            let item_len = payload.len() as u64;
            if current_slice_bytes.saturating_add(item_len) > slice_limit && !delta_items.is_empty()
            {
                let batch = std::mem::take(&mut delta_items);
                let chains = find_pack_deltas(batch, options.window_size, options.max_depth);
                staging_tag.clear();
                let _ = write!(staging_tag, "{process_id}_{slice_idx}");
                replay_ctx.clear();
                let _ = write!(
                    replay_ctx,
                    "repack replay failed in micro-pack slice {slice_idx}"
                );
                let (artifact, verified, slice_pruned) = finalize_and_publish_slice(
                    git_dir,
                    &pack_dir,
                    &chains,
                    &staging_tag,
                    options.keep_loose,
                    &replay_ctx,
                )?;
                total_packed += artifact.objects_packed;
                total_verified += verified;
                total_pack_bytes += artifact.pack_bytes;
                total_pruned += slice_pruned;
                artifacts.push(artifact);
                slice_idx += 1;
                current_slice_bytes = 0;
            }
            current_slice_bytes = current_slice_bytes.saturating_add(item_len);
            delta_items.push(PackDeltaItem::new(oid, kind, payload));
        }

        if !delta_items.is_empty() {
            let chains = find_pack_deltas(delta_items, options.window_size, options.max_depth);
            staging_tag.clear();
            let _ = write!(staging_tag, "{process_id}_{slice_idx}");
            replay_ctx.clear();
            let _ = write!(
                replay_ctx,
                "repack replay failed in micro-pack slice {slice_idx}"
            );
            let (artifact, verified, slice_pruned) = finalize_and_publish_slice(
                git_dir,
                &pack_dir,
                &chains,
                &staging_tag,
                options.keep_loose,
                &replay_ctx,
            )?;
            total_packed += artifact.objects_packed;
            total_verified += verified;
            total_pack_bytes += artifact.pack_bytes;
            total_pruned += slice_pruned;
            artifacts.push(artifact);
        }

        if artifacts.is_empty() {
            return Ok(None);
        }

        let duration_ms = start_time.elapsed().as_millis() as u64;

        let (pack_oid, idx_oid, pack_bytes) = match artifacts.first() {
            Some(first) => (first.pack_oid, first.idx_oid, first.pack_bytes),
            None => (Oid::ZERO, Oid::ZERO, 0),
        };

        Ok(Some(RepackReport {
            pack_oid,
            idx_oid,
            objects_packed: total_packed,
            objects_verified: total_verified,
            pack_bytes,
            total_pack_bytes,
            artifacts,
            loose_pruned: total_pruned,
            duration_ms,
        }))
    }

    /// Spawns a background thread to execute asynchronous repack.
    pub fn trigger_async_repack(
        git_dir: PathBuf,
        options: RepackOptions,
    ) -> thread::JoinHandle<FractalResult<Option<RepackReport>>> {
        thread::spawn(move || Self::repack_repository(&git_dir, &options))
    }

    /// Checks if loose object count exceeds auto-repack threshold.
    pub fn should_auto_repack(git_dir: &Path, threshold: usize) -> bool {
        let objects_dir = git_dir.join("objects");
        let Ok(entries) = fs::read_dir(&objects_dir) else {
            return false;
        };

        let mut count = 0usize;
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let dir_str = name.to_string_lossy();
            if dir_str.len() != 2 || !dir_str.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let Ok(subs) = fs::read_dir(entry.path()) else {
                continue;
            };
            count += subs.flatten().count();
            if count >= threshold {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_temp_dir(prefix: &str) -> tempfile::TempDir {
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

    fn write_test_loose(git_dir: &Path, content: &[u8]) -> Oid {
        use fg_core::models::compute_object_oid;
        let oid = compute_object_oid(ObjectKind::Blob, content);
        let header = format!("blob {}\0", content.len());
        let mut raw = header.into_bytes();
        raw.extend_from_slice(content);
        crate::loose::LooseOdb::write_loose_object_raw(git_dir, &oid, &raw).expect("write loose");
        oid
    }

    #[test]
    fn test_low_disk_pack_slicing() {
        let dir = test_temp_dir("repack_low_");
        let git_dir = dir.path().join("test_repo.git");
        let objects_dir = git_dir.join("objects");
        fs::create_dir_all(&objects_dir).expect("create objects");

        // Write 4 loose objects
        let _o1 = write_test_loose(&git_dir, b"Payload object 1");
        let _o2 = write_test_loose(&git_dir, b"Payload object 2");
        let _o3 = write_test_loose(&git_dir, b"Payload object 3");
        let _o4 = write_test_loose(&git_dir, b"Payload object 4");

        let initial_loose = scan_loose_objects(&git_dir).expect("scan loose");
        assert_eq!(initial_loose.len(), 4);

        // Run progressive low-disk repack with 1MB slice limit
        let options = RepackOptions {
            low_disk: true,
            max_pack_bytes: 1024,
            keep_loose: false,
            ..Default::default()
        };

        let report_opt =
            RepackEngine::repack_repository(&git_dir, &options).expect("repack low disk");
        let report = report_opt.expect("report present");

        assert_eq!(report.objects_packed, 4);
        assert_eq!(report.objects_verified, 4);
        assert_eq!(report.loose_pruned, 4);

        // All four tiny objects fit into a single slice: scalar pack fields must describe it and
        // the aggregate byte counter must agree with the per-artifact accounting.
        assert_eq!(report.artifacts.len(), 1);
        assert_eq!(report.total_pack_bytes, report.pack_bytes);
        assert_eq!(report.artifacts[0].pack_oid, report.pack_oid);
        assert_eq!(report.artifacts[0].idx_oid, report.idx_oid);
        assert_eq!(report.artifacts[0].pack_bytes, report.pack_bytes);
        assert_eq!(report.artifacts[0].objects_packed, 4);

        // Assert all loose objects have been pruned
        let after_loose = scan_loose_objects(&git_dir).expect("scan after");
        assert!(after_loose.is_empty(), "all loose objects should be pruned");

        // Assert packfiles exist in objects/pack/
        let pack_dir = objects_dir.join("pack");
        let pack_entries: Vec<_> = fs::read_dir(&pack_dir)
            .expect("read pack dir")
            .flatten()
            .collect();
        assert!(!pack_entries.is_empty());
    }

    #[test]
    fn test_low_disk_multi_pack_report_is_self_consistent() {
        let dir = test_temp_dir("repack_multi_");
        let git_dir = dir.path().join("test_repo.git");
        let objects_dir = git_dir.join("objects");
        fs::create_dir_all(&objects_dir).expect("create objects");

        // Four ~600KB payloads exceed the 1MB slice floor in pairs, forcing several slices.
        let chunk = vec![0x5Au8; 600 * 1024];
        for index in 0..4u8 {
            let mut content = chunk.clone();
            content[0] = index;
            write_test_loose(&git_dir, &content);
        }

        let options = RepackOptions {
            low_disk: true,
            max_pack_bytes: 1024,
            keep_loose: false,
            ..Default::default()
        };

        let report = RepackEngine::repack_repository(&git_dir, &options)
            .expect("repack low disk")
            .expect("report present");

        assert!(
            report.artifacts.len() >= 2,
            "600KB objects must not fit into one 1MB slice: {}",
            report.artifacts.len()
        );
        assert_eq!(report.objects_packed, 4);
        assert_eq!(
            report
                .artifacts
                .iter()
                .map(|artifact| artifact.objects_packed)
                .sum::<usize>(),
            report.objects_packed,
            "per-artifact object counts must add up to the aggregate counter"
        );
        assert_eq!(
            report
                .artifacts
                .iter()
                .map(|artifact| artifact.pack_bytes)
                .sum::<u64>(),
            report.total_pack_bytes,
            "per-artifact pack bytes must add up to the aggregate counter"
        );
        assert_eq!(report.artifacts[0].pack_oid, report.pack_oid);
        assert_eq!(report.artifacts[0].idx_oid, report.idx_oid);
        assert_eq!(report.artifacts[0].pack_bytes, report.pack_bytes);
        let last = report.artifacts.last().expect("last artifact");
        assert_ne!(
            last.pack_oid, report.pack_oid,
            "scalar pack fields describe the first published pack"
        );
        assert_eq!(scan_loose_objects(&git_dir).expect("scan after").len(), 0);
    }

    #[test]
    fn test_parallel_scan_loose_objects_matches_expected_payloads() {
        let dir = test_temp_dir("repack_parallel_scan_");
        let git_dir = dir.path().join("test_repo.git");
        fs::create_dir_all(git_dir.join("objects")).expect("create objects");

        let mut expected = std::collections::BTreeMap::new();
        for idx in 0..80usize {
            let payload = format!(
                "parallel-loose-object-payload-{idx:03}-{}",
                "x".repeat(idx * 17)
            )
            .into_bytes();
            let oid = write_test_loose(&git_dir, &payload);
            expected.insert(oid, payload);
        }

        let scanned = scan_loose_objects(&git_dir).expect("parallel scan loose");
        assert_eq!(scanned.len(), 80);
        for (oid, kind, payload) in &scanned {
            assert_eq!(*kind, ObjectKind::Blob);
            assert_eq!(
                expected.get(oid).map(Vec::as_slice),
                Some(payload.as_slice())
            );
        }

        let report = RepackEngine::repack_repository(&git_dir, &RepackOptions::default())
            .expect("repack")
            .expect("report");
        assert_eq!(report.objects_packed, 80);
        assert_eq!(report.objects_verified, 80);
        assert_eq!(report.loose_pruned, 80);
        assert!(scan_loose_objects(&git_dir).expect("scan after").is_empty());
    }
}
