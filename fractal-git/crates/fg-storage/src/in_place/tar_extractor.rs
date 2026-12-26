//! Module: fg-storage — In-Place TAR & TAR.GZ Extractor
//! File Path: crates/fg-storage/src/in_place/tar_extractor.rs
//! Architecture Role: Implements reverse tail-truncation for uncompressed Tar and forward
//!   stream hole-punching for Gzip-compressed Tar (.tar.gz).
//!   Also exposes non-destructive standard extraction for read-only callers.
//! Dependencies & Triggers: Invoked by `taxis unarchive` and bundle consumers during low-disk archive ingestion.
//! Responsibilities: Parse UStar 512-byte headers, enforce Path Jail sanitization, record WAL entries
//!   strictly prior to archive truncation, and reclaim consumed storage extents.
//! Exit Semantics & Design Rationale: Any WAL append or `sync_all` error aborts immediately before
//!   `TailTruncator::truncate_to` executes so an aborted run remains replayable (`FGT-STO-001`).
//!
//! Domain Governance Rules: FGT-STO-001, FGT-PRF-001, FGT-COR-001.

use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use fg_algorithms::space_plan::{
    simulate_space_plan, ExtractionUnit, SpacePlanConfig, SpacePlanReport,
};
use fg_core::error::{FractalError, FractalResult};
use flate2::read::GzDecoder;

use crate::in_place::hole_puncher::HolePuncher;
use crate::in_place::journal::{InPlaceJournal, InPlaceLogEntry};
use crate::in_place::tail_truncator::TailTruncator;
use crate::in_place::tar_header::{parse_tar_header_block, TAR_BLOCK_SIZE};
pub use crate::in_place::tar_header::{parse_tar_octal, TarMember};
use crate::in_place::zip_extractor::{
    ensure_no_symlinks_under_dest, sanitize_relative_path, InPlaceExtractionReport,
};

/// Maximum untrusted tar member payload size permitted for extraction (256 MiB).
const MAX_TAR_MEMBER_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum decompressed byte stream accepted from a gzip-compressed tar archive (256 MiB).
const MAX_TAR_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// Ceiling on initial `Vec::with_capacity` / streaming buffer size for tar payloads.
const MAX_TAR_PREALLOC_BYTES: usize = 64 * 1024;

/// Gzip stream magic bytes (0x1f, 0x8b) used for suffix-independent format detection.
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Indexes an uncompressed tar archive to prepare for reverse tail extraction.
pub fn index_tar_archive(file: &mut File) -> FractalResult<Vec<TarMember>> {
    file.seek(SeekFrom::Start(0)).map_err(FractalError::Io)?;
    let mut members = Vec::new();
    let file_len = file.metadata().map_err(FractalError::Io)?.len();

    let mut current_offset: u64 = 0;
    let mut header = [0u8; 512];

    while current_offset + 512 <= file_len {
        file.seek(SeekFrom::Start(current_offset))
            .map_err(FractalError::Io)?;
        file.read_exact(&mut header).map_err(FractalError::Io)?;

        // End of archive marker: two consecutive 512-byte blocks filled with zeros
        if header.iter().all(|&b| b == 0) {
            break;
        }

        let fields = parse_tar_header_block(&header)?;
        let data_start = current_offset
            .checked_add(TAR_BLOCK_SIZE as u64)
            .ok_or_else(|| FractalError::CorruptStore("tar member offset overflow".into()))?;
        let remaining_bytes = file_len.saturating_sub(data_start);
        if fields.size > remaining_bytes {
            return Err(FractalError::CorruptStore(format!(
                "tar member '{}' declares {} bytes, exceeding {} remaining archive bytes",
                fields.name, fields.size, remaining_bytes
            )));
        }
        let padded_size = fields
            .size
            .div_ceil(TAR_BLOCK_SIZE as u64)
            .checked_mul(TAR_BLOCK_SIZE as u64)
            .ok_or_else(|| FractalError::CorruptStore("tar member padded size overflow".into()))?;
        let total_span = (TAR_BLOCK_SIZE as u64)
            .checked_add(padded_size)
            .ok_or_else(|| FractalError::CorruptStore("tar member span overflow".into()))?;

        if !fields.name.is_empty() {
            members.push(TarMember {
                name: fields.name,
                header_offset: current_offset,
                size: fields.size,
                total_span,
                mode: fields.mode,
                mtime: fields.mtime,
                is_dir: fields.is_dir,
            });
        }

        current_offset = current_offset
            .checked_add(total_span)
            .ok_or_else(|| FractalError::CorruptStore("tar archive offset overflow".into()))?;
    }

    Ok(members)
}

/// Preflight planning for in-place uncompressed TAR extraction.
pub fn plan_tar_in_place(
    initial_free_space: u64,
    members: &[TarMember],
    config: &SpacePlanConfig,
) -> SpacePlanReport {
    let mut sorted_members: Vec<&TarMember> = members.iter().collect();
    sorted_members.sort_by_key(|member| std::cmp::Reverse(member.header_offset));

    let units: Vec<ExtractionUnit> = sorted_members
        .iter()
        .map(|member| {
            ExtractionUnit::new(
                &member.name,
                member.size,
                member.total_span,
                member.header_offset,
            )
        })
        .collect();

    simulate_space_plan(initial_free_space, &units, config)
}

/// Extracts an uncompressed Tar archive in reverse (tail-first) order with in-place tail truncation.
pub fn extract_tar_in_place<P: AsRef<Path>, D: AsRef<Path>>(
    archive_path: P,
    dest_dir: D,
    config: &SpacePlanConfig,
) -> FractalResult<InPlaceExtractionReport> {
    extract_tar_in_place_with_journal(archive_path, dest_dir, config, None, None)
}

/// Extracts or resumes a single non-directory tar member during reverse in-place extraction.
fn extract_single_tar_member_in_place(
    truncator: &mut TailTruncator,
    dest: &Path,
    member: &TarMember,
    journal: &mut Option<&mut InPlaceJournal>,
    already_extracted: Option<&std::collections::HashSet<String>>,
) -> FractalResult<u64> {
    let rel_path = sanitize_relative_path(&member.name)?;
    let target_path = ensure_no_symlinks_under_dest(dest, &rel_path)?;

    let is_already_done =
        already_extracted.is_some_and(|set| set.contains(&member.name)) && target_path.exists();
    if is_already_done {
        return Ok(target_path
            .metadata()
            .map(|m| m.len())
            .unwrap_or(member.size));
    }

    let data_offset = member
        .header_offset
        .checked_add(TAR_BLOCK_SIZE as u64)
        .ok_or_else(|| FractalError::CorruptStore("tar member data offset overflow".into()))?;
    let remaining = truncator.current_len().saturating_sub(data_offset);
    if member.size > remaining || member.size > MAX_TAR_MEMBER_BYTES {
        return Err(FractalError::CorruptStore(format!(
            "tar member '{}' declares unsafe payload size {} (remaining {}, cap {})",
            member.name, member.size, remaining, MAX_TAR_MEMBER_BYTES
        )));
    }
    let payload_len = usize::try_from(member.size).map_err(|_| {
        FractalError::CorruptStore(format!(
            "tar member '{}' size {} exceeds platform address space",
            member.name, member.size
        ))
    })?;

    truncator
        .file_mut()
        .seek(SeekFrom::Start(data_offset))
        .map_err(FractalError::Io)?;
    let mut payload = Vec::with_capacity(payload_len.min(MAX_TAR_PREALLOC_BYTES));
    truncator
        .file_mut()
        .take(member.size)
        .read_to_end(&mut payload)
        .map_err(FractalError::Io)?;
    if payload.len() != payload_len {
        return Err(FractalError::CorruptStore(format!(
            "tar member '{}' truncated: expected {} bytes, read {}",
            member.name,
            payload_len,
            payload.len()
        )));
    }

    write_tar_member(&target_path, &payload, member.mode)?;

    if let Some(j) = journal.as_mut() {
        j.append_unbuffered(&InPlaceLogEntry::MemberExtracted {
            name: member.name.clone(),
            extracted_bytes: payload.len() as u64,
            local_header_offset: member.header_offset,
            crc32: 0,
        })?;
    }
    Ok(payload.len() as u64)
}

/// Extracts an uncompressed Tar archive in reverse (tail-first) order with write-ahead logging (WAL),
/// tail truncation, and optional skip set for auto-resume.
pub fn extract_tar_in_place_with_journal<P: AsRef<Path>, D: AsRef<Path>>(
    archive_path: P,
    dest_dir: D,
    config: &SpacePlanConfig,
    mut journal: Option<&mut InPlaceJournal>,
    already_extracted: Option<&std::collections::HashSet<String>>,
) -> FractalResult<InPlaceExtractionReport> {
    let dest = dest_dir.as_ref();
    fs::create_dir_all(dest).map_err(FractalError::Io)?;

    let mut truncator = TailTruncator::open_read_write(archive_path.as_ref())?;
    let mut members = index_tar_archive(truncator.file_mut())?;

    // Sort descending by header offset (tail-first)
    members.sort_by_key(|a| std::cmp::Reverse(a.header_offset));

    let mut files_extracted = 0;
    let mut total_extracted_bytes: u64 = 0;
    let mut accumulated_reclaim: u64 = 0;
    let total_members = members.len();

    for (idx, member) in members.iter().enumerate() {
        if member.is_dir {
            let rel_path = sanitize_relative_path(&member.name)?;
            let dir_path = ensure_no_symlinks_under_dest(dest, &rel_path)?;
            fs::create_dir_all(dir_path).map_err(FractalError::Io)?;
            continue;
        }

        let payload_len = extract_single_tar_member_in_place(
            &mut truncator,
            dest,
            member,
            &mut journal,
            already_extracted,
        )?;

        files_extracted += 1;
        total_extracted_bytes = total_extracted_bytes.saturating_add(payload_len);
        accumulated_reclaim = accumulated_reclaim.saturating_add(member.total_span);

        let is_last = idx + 1 == total_members;
        if (accumulated_reclaim >= config.batch_window_bytes || is_last)
            && member.header_offset < truncator.current_len()
        {
            if let Some(j) = journal.as_mut() {
                j.append(&InPlaceLogEntry::BatchTruncated {
                    new_len: member.header_offset,
                    freed_bytes: accumulated_reclaim,
                })?;
            }
            truncator.truncate_to(member.header_offset)?;
            accumulated_reclaim = 0;
        }
    }

    if truncator.current_len() > 0 {
        truncator.truncate_to(0)?;
    }
    if let Some(j) = journal.as_mut() {
        j.append(&InPlaceLogEntry::SessionCompleted)?;
    }

    Ok(InPlaceExtractionReport {
        files_extracted,
        total_extracted_bytes,
        total_truncated_bytes: truncator.total_truncated_bytes(),
        final_archive_len: truncator.current_len(),
    })
}

/// Extracts a .tar or .tar.gz archive while leaving the source archive intact.
///
/// The archive is opened read-only and is never truncated or rewritten. Plain tar members are
/// streamed straight from disk, while gzip-compressed streams are inflated in memory and walked
/// in 512-byte tar blocks. The report therefore carries zero truncated bytes and the unmodified
/// source length in final_archive_len.
///
/// # Errors
///
/// Returns FractalError::Io for filesystem failures, FractalError::CorruptStore for malformed or
/// truncated tar/gzip streams, and FractalError::PolicyViolation for path traversal attempts.
pub fn extract_tar_standard<P: AsRef<Path>, D: AsRef<Path>>(
    archive_path: P,
    dest_dir: D,
) -> FractalResult<InPlaceExtractionReport> {
    let archive_path = archive_path.as_ref();
    let dest = dest_dir.as_ref();
    fs::create_dir_all(dest).map_err(FractalError::Io)?;

    let mut file = File::open(archive_path).map_err(FractalError::Io)?;
    let source_len = file.metadata().map_err(FractalError::Io)?.len();

    let mut magic = [0u8; GZIP_MAGIC.len()];
    let magic_read = file.read(&mut magic).map_err(FractalError::Io)?;
    let is_gzip = is_gzip_tar(archive_path, &magic[..magic_read]);

    let (files_extracted, total_extracted_bytes) = if is_gzip {
        extract_gzip_tar_standard(&mut file, dest)?
    } else {
        extract_plain_tar_standard(&mut file, dest)?
    };

    Ok(InPlaceExtractionReport {
        files_extracted,
        total_extracted_bytes,
        total_truncated_bytes: 0,
        final_archive_len: source_len,
    })
}

/// Detects gzip compression by filename suffix or by gzip magic bytes.
fn is_gzip_tar(archive_path: &Path, magic: &[u8]) -> bool {
    let file_name = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    file_name.ends_with(".tar.gz") || file_name.ends_with(".tgz") || magic.starts_with(&GZIP_MAGIC)
}

/// Extracts an uncompressed tar archive in archived order, streaming payloads from disk.
fn extract_plain_tar_standard(file: &mut File, dest: &Path) -> FractalResult<(usize, u64)> {
    let file_len = file.metadata().map_err(FractalError::Io)?.len();
    let members = index_tar_archive(file)?;
    let mut files_extracted = 0usize;
    let mut total_extracted_bytes: u64 = 0;

    for member in &members {
        let rel_path = sanitize_relative_path(&member.name)?;
        let target_path = ensure_no_symlinks_under_dest(dest, &rel_path)?;

        if member.is_dir {
            fs::create_dir_all(&target_path).map_err(FractalError::Io)?;
            continue;
        }

        let data_offset = member
            .header_offset
            .checked_add(TAR_BLOCK_SIZE as u64)
            .ok_or_else(|| FractalError::CorruptStore("tar member data offset overflow".into()))?;
        let remaining = file_len.saturating_sub(data_offset);
        if member.size > remaining || member.size > MAX_TAR_MEMBER_BYTES {
            return Err(FractalError::CorruptStore(format!(
                "extract tar: member '{}' declares unsafe size {} (remaining {}, cap {})",
                member.name, member.size, remaining, MAX_TAR_MEMBER_BYTES
            )));
        }

        file.seek(SeekFrom::Start(data_offset))
            .map_err(FractalError::Io)?;
        let payload_len = usize::try_from(member.size).map_err(|_| {
            FractalError::CorruptStore(format!(
                "extract tar: member '{}' declares a payload larger than the address space",
                member.name
            ))
        })?;
        let mut payload = Vec::with_capacity(payload_len.min(MAX_TAR_PREALLOC_BYTES));
        file.take(member.size)
            .read_to_end(&mut payload)
            .map_err(FractalError::Io)?;
        if payload.len() != payload_len {
            return Err(FractalError::CorruptStore(format!(
                "extract tar: member '{}' payload truncated ({} < {})",
                member.name,
                payload.len(),
                payload_len
            )));
        }

        write_tar_member(&target_path, &payload, member.mode)?;
        files_extracted += 1;
        total_extracted_bytes = total_extracted_bytes.saturating_add(member.size);
    }

    Ok((files_extracted, total_extracted_bytes))
}

/// Extracts a gzip-compressed tar archive in streaming mode with a hard decompression ceiling.
fn extract_gzip_tar_standard(file: &mut File, dest: &Path) -> FractalResult<(usize, u64)> {
    file.seek(SeekFrom::Start(0)).map_err(FractalError::Io)?;
    let decoder = GzDecoder::new(BufReader::new(file));
    let mut bounded = BoundedReader::new(decoder, MAX_TAR_ARCHIVE_BYTES);
    let mut files_extracted = 0usize;
    let mut total_extracted_bytes: u64 = 0;
    let mut header_buf = [0u8; TAR_BLOCK_SIZE];
    let mut io_buf = [0u8; MAX_TAR_PREALLOC_BYTES];

    while let Some(member_outcome) =
        extract_next_tar_stream_member(&mut bounded, dest, &mut header_buf, &mut io_buf, true)?
    {
        if let Some(size) = member_outcome {
            files_extracted += 1;
            total_extracted_bytes = total_extracted_bytes.saturating_add(size);
        }
    }

    Ok((files_extracted, total_extracted_bytes))
}

/// Bounds a reader to a hard maximum byte budget so decompression bombs fail before OOM.
struct BoundedReader<R> {
    inner: R,
    remaining: u64,
}

impl<R> BoundedReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            remaining: limit,
        }
    }

    fn inner_ref(&self) -> &R {
        &self.inner
    }

    fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            let mut probe = [0u8; 1];
            if self.inner.read(&mut probe)? > 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "decompressed tar.gz stream exceeds archive byte limit",
                ));
            }
            return Ok(0);
        }
        let want = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let count = self.inner.read(&mut buf[..want])?;
        self.remaining -= count as u64;
        Ok(count)
    }
}

/// Maps bounded stream I/O errors into typed `FractalError` variants.
fn map_tar_stream_io_error(err: std::io::Error) -> FractalError {
    if err.kind() == std::io::ErrorKind::InvalidData {
        FractalError::CorruptStore(err.to_string())
    } else {
        FractalError::Io(err)
    }
}

/// Writes tar member payload bytes and applies the executable bits from the archived mode.
fn write_tar_member(target_path: &Path, payload: &[u8], mode: u32) -> FractalResult<()> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(FractalError::Io)?;
    }
    fs::write(target_path, payload).map_err(FractalError::Io)?;
    apply_tar_executable_bits(target_path, mode)
}

/// Applies the archived executable bits on Unix targets; other platforms carry no POSIX mode.
#[cfg_attr(not(unix), allow(unused_variables))]
fn apply_tar_executable_bits(target_path: &Path, mode: u32) -> FractalResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let permission_bits = 0o644 | (mode & 0o111);
        fs::set_permissions(target_path, fs::Permissions::from_mode(permission_bits))
            .map_err(FractalError::Io)?;
    }

    Ok(())
}

/// Helper wrapper tracking total bytes read from the underlying stream.
struct CountingReader<R> {
    inner: R,
    bytes_read: u64,
}

impl<R: Read> CountingReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            bytes_read: 0,
        }
    }

    fn bytes_read(&self) -> u64 {
        self.bytes_read
    }
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buf)?;
        self.bytes_read = self.bytes_read.saturating_add(count as u64);
        Ok(count)
    }
}

/// Measured outcome of forward-streaming in-place `.tar.gz` extraction.
///
/// Hole punching and tail truncation are distinct primitives: punching converts already-consumed
/// archive regions into sparse extents while keeping the logical file length, tail truncation
/// physically removes bytes from the end. The forward `.tar.gz` path only punches, therefore
/// [`Self::total_truncated_bytes`] stays zero and [`Self::final_archive_len`] is the measured
/// on-disk length after the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TarGzInPlaceReport {
    /// Number of extracted members.
    pub files_extracted: usize,
    /// Total uncompressed payload bytes written for those members.
    pub total_extracted_bytes: u64,
    /// Bytes whose storage was released by hole punching (sparse extents).
    pub hole_punched_bytes: u64,
    /// Bytes physically removed via tail truncation (always zero: this path punches only).
    pub total_truncated_bytes: u64,
    /// Measured archive length in bytes after the extraction finished.
    pub final_archive_len: u64,
}

impl TarGzInPlaceReport {
    /// Projects this report onto the shared extraction report consumed by reporting callers.
    pub fn into_extraction_report(self) -> InPlaceExtractionReport {
        InPlaceExtractionReport {
            files_extracted: self.files_extracted,
            total_extracted_bytes: self.total_extracted_bytes,
            total_truncated_bytes: self.total_truncated_bytes,
            final_archive_len: self.final_archive_len,
        }
    }
}

/// Extracts a compressed `.tar.gz` archive using forward streaming and hole punching.
///
/// Because the whole archive is consumed front-to-back, the completed run releases the storage of
/// every consumed byte as a sparse hole instead of truncating the tail: the archive keeps its
/// logical length. Punching failures propagate to the caller and the returned report carries
/// measured counters rather than hardcoded zeroes.
pub fn extract_targz_forward_hole_punch<P: AsRef<Path>, D: AsRef<Path>>(
    archive_path: P,
    dest_dir: D,
    punch_batch_bytes: u64,
) -> FractalResult<TarGzInPlaceReport> {
    let dest = dest_dir.as_ref();
    fs::create_dir_all(dest).map_err(FractalError::Io)?;

    let mut hole_puncher = HolePuncher::open_read_write(archive_path.as_ref())?;
    let file = File::open(archive_path.as_ref()).map_err(FractalError::Io)?;
    let counting_reader = CountingReader::new(file);
    let mut gz = BoundedReader::new(GzDecoder::new(counting_reader), MAX_TAR_ARCHIVE_BYTES);

    let mut files_extracted = 0;
    let mut total_extracted_bytes: u64 = 0;
    let mut last_punched_offset: u64 = 0;
    let mut header_buf = [0u8; TAR_BLOCK_SIZE];
    let mut io_buf = [0u8; MAX_TAR_PREALLOC_BYTES];

    while let Some(member_outcome) =
        extract_next_tar_stream_member(&mut gz, dest, &mut header_buf, &mut io_buf, false)?
    {
        if let Some(size) = member_outcome {
            files_extracted += 1;
            total_extracted_bytes = total_extracted_bytes.saturating_add(size);
        }

        // Periodically punch holes in the consumed raw compressed file
        let current_consumed = gz.inner_ref().get_ref().bytes_read();
        if current_consumed.saturating_sub(last_punched_offset) >= punch_batch_bytes {
            let punch_len = current_consumed - last_punched_offset;
            hole_puncher.punch_hole(last_punched_offset, punch_len)?;
            last_punched_offset = current_consumed;
        }
    }

    drop(gz.into_inner());

    // The gzip trailer (and any trailing padding) may remain unconsumed by the decoder, so punch
    // the whole remainder up to the real end of file before reporting. Punching folds the region
    // into sparse extents and leaves the logical length untouched.
    let archive_len = hole_puncher
        .file()
        .metadata()
        .map_err(FractalError::Io)?
        .len();
    if archive_len > last_punched_offset {
        hole_puncher.punch_hole(last_punched_offset, archive_len - last_punched_offset)?;
    }
    hole_puncher.sync()?;

    Ok(TarGzInPlaceReport {
        files_extracted,
        total_extracted_bytes,
        hole_punched_bytes: hole_puncher.total_punched_bytes(),
        total_truncated_bytes: 0,
        final_archive_len: archive_len,
    })
}

/// Reads and materializes the next tar member from a streaming reader in bounded 64 KiB chunks.
///
/// Returns `Ok(None)` at end-of-archive, `Ok(Some(None))` for a directory entry,
/// and `Ok(Some(Some(size)))` for a materialized file entry.
fn extract_next_tar_stream_member<R: Read>(
    stream: &mut R,
    dest: &Path,
    header_buf: &mut [u8; TAR_BLOCK_SIZE],
    io_buf: &mut [u8],
    apply_permissions: bool,
) -> FractalResult<Option<Option<u64>>> {
    match stream.read_exact(header_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(map_tar_stream_io_error(e)),
    }

    if header_buf.iter().all(|&b| b == 0) {
        return Ok(None);
    }

    let fields = parse_tar_header_block(header_buf)?;
    if fields.size > MAX_TAR_MEMBER_BYTES {
        return Err(FractalError::CorruptStore(format!(
            "extract tar.gz: member '{}' declares payload size {} exceeding cap {}",
            fields.name, fields.size, MAX_TAR_MEMBER_BYTES
        )));
    }
    let padded_size = fields
        .size
        .div_ceil(TAR_BLOCK_SIZE as u64)
        .checked_mul(TAR_BLOCK_SIZE as u64)
        .ok_or_else(|| FractalError::CorruptStore("extract tar.gz: padded size overflow".into()))?;
    let rel_path = sanitize_relative_path(&fields.name)?;
    let target_path = ensure_no_symlinks_under_dest(dest, &rel_path)?;

    if fields.is_dir {
        fs::create_dir_all(&target_path).map_err(FractalError::Io)?;
        return Ok(Some(None));
    }

    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(FractalError::Io)?;
    }
    let mut out_file = File::create(&target_path).map_err(FractalError::Io)?;
    let mut remaining = fields.size;
    while remaining > 0 {
        let want = remaining.min(io_buf.len() as u64) as usize;
        let read = stream
            .read(&mut io_buf[..want])
            .map_err(map_tar_stream_io_error)?;
        if read == 0 {
            return Err(FractalError::CorruptStore(format!(
                "extract tar.gz: member '{}' payload truncated ({} < {})",
                fields.name,
                fields.size - remaining,
                fields.size
            )));
        }
        out_file
            .write_all(&io_buf[..read])
            .map_err(FractalError::Io)?;
        remaining -= read as u64;
    }
    out_file.flush().map_err(FractalError::Io)?;
    drop(out_file);
    if apply_permissions {
        apply_tar_executable_bits(&target_path, fields.mode)?;
    }

    let padding_bytes = (padded_size - fields.size) as usize;
    if padding_bytes > 0 {
        let mut pad_buf = [0u8; TAR_BLOCK_SIZE];
        stream
            .read_exact(&mut pad_buf[..padding_bytes])
            .map_err(map_tar_stream_io_error)?;
    }

    Ok(Some(Some(fields.size)))
}

#[cfg(test)]
#[path = "tar_extractor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tar_extractor_security_tests.rs"]
mod security_tests;
