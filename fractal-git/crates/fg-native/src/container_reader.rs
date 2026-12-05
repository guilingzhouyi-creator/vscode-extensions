//! Module: fg-native — TAXC Selective Seek-and-Read Container Reader
//! File Path: crates/fg-native/src/container_reader.rs
//! Architecture Role: Streaming/seek-based TAXC container reader that validates the header,
//!   section table, table CRC, layout invariants, and alignment padding without reading untouched
//!   section payloads into memory.
//! Dependencies & Triggers: Reuses validation primitives from `container.rs`; consumed by
//!   selective section loaders in `document_patch.rs`.
//! Responsibilities: Open a TAXC container file, validate metadata/table integrity with bounded
//!   header+table reads, and seek-read individual sections with per-section CRC32C verification.
//! Exit Semantics & Design Rationale:
//!   - Validation order matches [`crate::container::ContainerView::parse`] 1:1 so `taxis doctor`
//!     and selective loaders report identical [`NativeError`] variants on damaged containers.
//!   - Untouched sections (such as a multi-megabyte `INDX`) are never read when loading `META`,
//!     `HEAD`, `REFS`, `CONF`, `OPLG`, `PROM`, `WKTR`, or `WKFL`.
//!   - Zero panic: every integer conversion and slice bound is checked with typed `NativeError`.
//!
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::checksum::crc32c;
use crate::constants::{
    HEADER_LEN, MAX_SECTION_COUNT, MAX_SECTION_PAYLOAD_LEN, MIN_CONTAINER_LEN, SECTION_ENTRY_LEN,
    TRAILER_LEN,
};
use crate::container::{
    tag_slot, ContainerHeader, ContainerView, SectionEntry, SECTION_SLOT_COUNT,
};
use crate::delta_log::{base_crc_from_trailer, read_valid_delta_overlays, DeltaOverlayState};
use crate::error::{NativeError, NativeResult};
use crate::section_tag::SectionTag;

/// Stack buffer capacity for `HEADER_LEN + MAX_SECTION_COUNT * SECTION_ENTRY_LEN` (1816 bytes).
const MAX_HEADER_AND_TABLE_BYTES: usize =
    HEADER_LEN + (MAX_SECTION_COUNT as usize) * SECTION_ENTRY_LEN;

/// Verification strictness applied when opening a TAXC container for selective reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerVerifyMode {
    /// Verifies zero-fill inside every inter-section alignment gap (used by diagnostics/tests).
    Strict,
    /// Skips gap zero-padding seeks on open while keeping full header, table CRC, bounds, and
    /// per-section payload CRC32C verification intact.
    Fast,
}

/// Seek-based TAXC container reader that loads only requested section payloads.
#[derive(Debug)]
pub struct ContainerReader {
    file: File,
    file_len: u64,
    mtime_nanos: Option<(u64, u32)>,
    trailer: [u8; TRAILER_LEN],
    header: ContainerHeader,
    entries: [Option<SectionEntry>; SECTION_SLOT_COUNT],
    section_count: usize,
    overlays: DeltaOverlayState,
}

impl ContainerReader {
    /// Opens `path` in [`ContainerVerifyMode::Strict`] and validates the TAXC header, section
    /// table, table CRC, trailer magic, non-overlapping section layout, zero padding, and
    /// mandatory sections without reading any section payload bytes.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] on filesystem failure or the exact structural [`NativeError`]
    /// variant matching [`crate::container::ContainerView::parse`].
    pub fn open(path: &Path) -> NativeResult<Self> {
        Self::open_with_mode(path, ContainerVerifyMode::Strict)
    }

    /// Opens `path` in [`ContainerVerifyMode::Fast`], validating header, table CRC, layout bounds,
    /// and mandatory sections while skipping inter-section alignment gap zero-padding seeks.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] or structural [`NativeError`] variants on damaged containers.
    pub fn open_fast(path: &Path) -> NativeResult<Self> {
        Self::open_with_mode(path, ContainerVerifyMode::Fast)
    }

    /// Opens `path` under the specified [`ContainerVerifyMode`].
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] or structural [`NativeError`] variants on damaged containers.
    pub fn open_with_mode(path: &Path, mode: ContainerVerifyMode) -> NativeResult<Self> {
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        let file_len = meta.len();
        let mtime_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()));
        let total_usize = usize::try_from(file_len).map_err(|_| NativeError::IntegerOverflow {
            context: "container file length",
        })?;
        ContainerView::<'_>::check_total_length_len(total_usize)?;

        let mut header_buf = [0u8; HEADER_LEN];
        file.read_exact(&mut header_buf)?;
        let header = ContainerView::<'_>::decode_header(&header_buf)?;
        ContainerView::<'_>::check_body_length_len(file_len, &header)?;

        let table_len = usize::try_from(header.section_count)
            .ok()
            .and_then(|cnt| cnt.checked_mul(SECTION_ENTRY_LEN))
            .ok_or(NativeError::IntegerOverflow {
                context: "section table length",
            })?;
        let table_end = HEADER_LEN
            .checked_add(table_len)
            .ok_or(NativeError::IntegerOverflow {
                context: "section table end",
            })?;

        let mut table_buf = [0u8; MAX_HEADER_AND_TABLE_BYTES];
        table_buf[..HEADER_LEN].copy_from_slice(&header_buf);
        if table_len > 0 {
            let table_dest = table_buf.get_mut(HEADER_LEN..table_end).ok_or(
                NativeError::SectionCountExceeded {
                    declared: header.section_count,
                    ceiling: MAX_SECTION_COUNT,
                },
            )?;
            file.read_exact(table_dest)?;
        }

        let trailer_offset =
            total_usize
                .checked_sub(TRAILER_LEN)
                .ok_or(NativeError::FileTooShort {
                    actual: total_usize,
                    minimum: MIN_CONTAINER_LEN,
                })?;
        let trailer_offset_u64 =
            u64::try_from(trailer_offset).map_err(|_| NativeError::IntegerOverflow {
                context: "trailer offset u64",
            })?;
        file.seek(SeekFrom::Start(trailer_offset_u64))?;
        let mut trailer_buf = [0u8; TRAILER_LEN];
        file.read_exact(&mut trailer_buf)?;

        let table_slice = table_buf
            .get(..table_end)
            .ok_or(NativeError::SectionCountExceeded {
                declared: header.section_count,
                ceiling: MAX_SECTION_COUNT,
            })?;
        ContainerView::<'_>::check_table_crc_parts(table_slice, &trailer_buf, trailer_offset)?;
        ContainerView::<'_>::check_header_flags(&header)?;

        let (entries, section_count) =
            ContainerView::<'_>::decode_section_table_with_len(table_slice, file_len, &header)?;
        match mode {
            ContainerVerifyMode::Strict => {
                ContainerView::<'_>::check_section_layout_with_gap_checker(
                    total_usize,
                    &header,
                    &entries,
                    |start, end| check_file_zero_padding(&mut file, start, end),
                )?;
            }
            ContainerVerifyMode::Fast => {
                ContainerView::<'_>::check_section_layout_with_gap_checker(
                    total_usize,
                    &header,
                    &entries,
                    |_, _| Ok(()),
                )?;
            }
        }
        ContainerView::<'_>::check_mandatory_sections(&entries)?;
        let overlays = read_valid_delta_overlays(path, base_crc_from_trailer(&trailer_buf))?;

        Ok(Self {
            file,
            file_len,
            mtime_nanos,
            trailer: trailer_buf,
            header,
            entries,
            section_count,
            overlays,
        })
    }

    /// Returns the total byte length of the open container file.
    pub const fn file_len(&self) -> u64 {
        self.file_len
    }

    /// Returns the validated 8-byte trailer (`table_crc || magic`) read on open.
    pub const fn trailer_bytes(&self) -> [u8; TRAILER_LEN] {
        self.trailer
    }

    /// Returns the container modification timestamp `(secs, nanos)` captured on open.
    pub const fn file_mtime_nanos(&self) -> Option<(u64, u32)> {
        self.mtime_nanos
    }

    /// Returns the decoded header.
    pub const fn header(&self) -> &ContainerHeader {
        &self.header
    }

    /// Returns the number of sections present.
    pub const fn section_count(&self) -> usize {
        self.section_count
    }

    /// Returns every section entry in ascending tag order.
    pub fn entries(&self) -> impl Iterator<Item = &SectionEntry> {
        self.entries.iter().flatten()
    }

    /// Reports whether a section is present in the base section table or `.txd` overlay.
    pub fn has_section(&self, tag: SectionTag) -> bool {
        self.overlays.section_payload(tag).is_some() || self.entries[tag_slot(tag)].is_some()
    }

    /// Reads the payload for `tag`, checking any valid `.txd` delta overlay before seeking into the
    /// base container and verifying CRC32C against the section table.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::MissingSection`] when absent, [`NativeError::SectionPayloadExceeded`]
    /// or [`NativeError::SectionOutOfBounds`] on invalid bounds, [`NativeError::SectionCrcMismatch`]
    /// when the payload bytes disagree with the recorded CRC, or [`NativeError::Io`] on read error.
    pub fn read_section(&mut self, tag: SectionTag) -> NativeResult<Vec<u8>> {
        if let Some(overlay) = self.overlays.section_payload(tag) {
            return Ok(overlay.to_vec());
        }
        let entry =
            self.entries[tag_slot(tag)].ok_or(NativeError::MissingSection { tag: tag.as_str() })?;
        if entry.length > MAX_SECTION_PAYLOAD_LEN {
            return Err(NativeError::SectionPayloadExceeded {
                tag: entry.tag.as_str(),
                length: entry.length,
                ceiling: MAX_SECTION_PAYLOAD_LEN,
            });
        }
        let body_len = self.file_len.saturating_sub(TRAILER_LEN as u64);
        let len = usize::try_from(entry.length).map_err(|_| NativeError::SectionOutOfBounds {
            tag: entry.tag.as_str(),
            offset: entry.offset,
            length: entry.length,
            body_len,
        })?;

        let mut buf = vec![0u8; len];
        if len > 0 {
            self.file.seek(SeekFrom::Start(entry.offset))?;
            self.file.read_exact(&mut buf)?;
        }

        let computed = crc32c(&buf);
        if computed != entry.crc32c {
            return Err(NativeError::SectionCrcMismatch {
                tag: entry.tag.as_str(),
                offset: entry.offset,
                expected: entry.crc32c,
                computed,
            });
        }
        Ok(buf)
    }

    /// Reads and CRC-verifies an optional section, returning `Ok(None)` when absent.
    ///
    /// # Errors
    ///
    /// Propagates CRC mismatches, bounds violations, and I/O errors for a present section.
    pub fn read_optional_section(&mut self, tag: SectionTag) -> NativeResult<Option<Vec<u8>>> {
        if !self.has_section(tag) {
            return Ok(None);
        }
        self.read_section(tag).map(Some)
    }
}

/// Verifies every byte in `file[start..end]` is zero without reading section payload bytes.
fn check_file_zero_padding(file: &mut File, start: usize, end: usize) -> NativeResult<()> {
    if start >= end {
        return Ok(());
    }
    let start_u64 = u64::try_from(start).map_err(|_| NativeError::IntegerOverflow {
        context: "padding start u64",
    })?;
    file.seek(SeekFrom::Start(start_u64))?;
    let mut remaining = end - start;
    let mut offset = start;
    let mut buf = [0u8; 4096];
    while remaining > 0 {
        let chunk_len = remaining.min(buf.len());
        file.read_exact(&mut buf[..chunk_len])?;
        if let Some((rel, &found)) = buf[..chunk_len]
            .iter()
            .enumerate()
            .find(|(_, &byte)| byte != 0)
        {
            return Err(NativeError::NonZeroPadding {
                offset: offset + rel,
                found,
            });
        }
        offset += chunk_len;
        remaining -= chunk_len;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/container_reader.rs"]
mod tests;
