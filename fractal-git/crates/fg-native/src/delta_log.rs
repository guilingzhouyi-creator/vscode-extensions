//! Module: fg-native::delta_log — TAXD v1 Append-Only Hot-Section Delta Log
//! File Path: crates/fg-native/src/delta_log.rs
//! Architecture Role: Avoids full `repo.txc` container rewrites when transactions mutate only small
//!   hot sections (`HEAD`, `REFS`, `OPLG`, `WKTR`, `WKFL`, `IDMP`). Appends CRC32C-verified frames
//!   to `.taxis/repo.txd` bound to `base_txc_crc` and transparently folds back once size or frame
//!   ceilings are reached.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::constants::TRAILER_LEN;
use crate::container::{tag_slot, SECTION_SLOT_COUNT};
use crate::error::{NativeError, NativeResult};
use crate::section_tag::SectionTag;

#[path = "delta_log_codec.rs"]
mod codec;

pub use codec::{
    append_delta_frame, decode_delta_overlays_from_bytes, encode_delta_frame, DeltaAppendParams,
};

/// Magic header for TAXD incremental delta frames.
pub const TAXD_MAGIC: [u8; 4] = *b"TAXD";
/// Current on-disk TAXD frame format version.
pub const TAXD_FORMAT_VERSION: u16 = 1;
/// Fixed byte width of each TAXD frame header.
pub const TAXD_HEADER_LEN: usize = 24;
/// Fixed byte width of the trailing frame CRC32C word.
pub const TAXD_TRAILER_LEN: usize = 4;
/// Byte ceiling above which `.txd` folds back into `repo.txc`.
pub const DELTA_COMPACT_MAX_BYTES: u64 = 256 * 1024;
/// Frame ceiling above which `.txd` folds back into `repo.txc`.
pub const DELTA_COMPACT_MAX_FRAMES: usize = 64;

const DELTA_LOG_TAG: &str = "TAXD";

/// Summarized valid overlay state recovered from a `.txd` delta log file.
#[derive(Debug, Clone, Default)]
pub struct DeltaOverlayState {
    /// Latest CRC-verified override payload for each [`SectionTag`] slot.
    pub(crate) slots: [Option<Vec<u8>>; SECTION_SLOT_COUNT],
    /// Number of valid frames replayed matching `base_txc_crc`.
    pub frame_count: usize,
    /// Valid byte length up to the end of the last verified frame (before any torn tail).
    pub valid_bytes: u64,
    /// Last validated frame sequence number.
    pub last_seq: u64,
    /// On-disk byte length of the `.txd` file.
    pub file_bytes: u64,
    /// Number of trailing partial/torn bytes ignored at the end of the file.
    pub torn_tail_bytes: usize,
    /// True when the sidecar belonged to an older `base_txc_crc` and was ignored.
    pub stale_base_ignored: bool,
}

impl DeltaOverlayState {
    /// Returns the latest override payload for `tag`, if present in `.txd`.
    #[must_use]
    pub fn section_payload(&self, tag: SectionTag) -> Option<&[u8]> {
        self.slots[tag_slot(tag)].as_deref()
    }

    /// Consumes and takes the latest override payload for `tag`.
    pub fn take_section_payload(&mut self, tag: SectionTag) -> Option<Vec<u8>> {
        self.slots[tag_slot(tag)].take()
    }

    /// Reports whether any live override section was loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Reports whether appending another frame should trigger compaction into `repo.txc`.
    #[must_use]
    pub const fn should_compact(&self) -> bool {
        self.frame_count >= DELTA_COMPACT_MAX_FRAMES || self.file_bytes >= DELTA_COMPACT_MAX_BYTES
    }

    /// Extracts all non-empty override sections as `(SectionTag, Vec<u8>)` pairs.
    #[must_use]
    pub fn drain_pairs(&mut self) -> Vec<(SectionTag, Vec<u8>)> {
        let mut out = Vec::new();
        for tag in SectionTag::ALL {
            if let Some(bytes) = self.slots[tag_slot(tag)].take() {
                out.push((tag, bytes));
            }
        }
        out
    }
}

/// Computes the companion `.txd` delta log path for container `txc_path`.
#[must_use]
pub fn delta_log_path(txc_path: &Path) -> PathBuf {
    let mut name = txc_path
        .file_name()
        .map_or_else(|| "repo".to_owned(), |n| n.to_string_lossy().into_owned());
    if let Some(stem) = name.strip_suffix(".txc") {
        name = format!("{stem}.txd");
    } else {
        name.push_str(".txd");
    }
    match txc_path.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Reports whether `tag` is eligible for fast TAXD incremental append without rewriting `repo.txc`.
#[must_use]
pub const fn is_hot_delta_tag(tag: SectionTag) -> bool {
    matches!(
        tag,
        SectionTag::Head
            | SectionTag::Refs
            | SectionTag::OpLog
            | SectionTag::Wktr
            | SectionTag::Wkfl
            | SectionTag::Idmp
    )
}

/// Extracts the 4-byte `base_txc_crc` binding word from an 8-byte TAXC container trailer.
#[must_use]
pub const fn base_crc_from_trailer(trailer: &[u8; TRAILER_LEN]) -> u32 {
    u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]])
}

/// Extracts the 4-byte `base_txc_crc` binding word from raw valid TAXC container bytes.
#[must_use]
pub fn base_crc_from_container_bytes(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < TRAILER_LEN {
        return None;
    }
    let start = bytes.len() - TRAILER_LEN;
    Some(u32::from_le_bytes([
        bytes[start],
        bytes[start + 1],
        bytes[start + 2],
        bytes[start + 3],
    ]))
}

/// Removes any orphaned or folded `.txd` delta file beside `txc_path`.
pub fn remove_delta_log_if_exists(txc_path: &Path) -> NativeResult<()> {
    let txd_path = delta_log_path(txc_path);
    match fs::remove_file(txd_path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(NativeError::Io(err)),
    }
}

/// Returns a lightweight `(byte_len, tail_word_le)` cache stamp for the companion `.txd` file,
/// or `None` when no `.txd` file exists. Used by in-memory ref caches to detect external hot appends
/// without full-container re-reads.
#[must_use]
pub fn delta_log_stamp(txc_path: &Path) -> Option<(u64, u32)> {
    let txd_path = delta_log_path(txc_path);
    let mut file = File::open(txd_path).ok()?;
    let len = file.metadata().ok()?.len();
    if len < TAXD_TRAILER_LEN as u64 {
        return Some((len, 0));
    }
    file.seek(SeekFrom::Start(len - TAXD_TRAILER_LEN as u64))
        .ok()?;
    let mut tail = [0u8; 4];
    file.read_exact(&mut tail).ok()?;
    Some((len, u32::from_le_bytes(tail)))
}

/// Reads and validates all TAXD frames alongside `txc_path` bound to `expected_base_crc`.
///
/// Missing files yield an empty [`DeltaOverlayState`]. Files bound to a different `base_txc_crc`
/// are marked `stale_base_ignored = true` and yield empty slots. Trailing partial frames are
/// cleanly discarded via `torn_tail_bytes`; complete frames whose CRC fails Fail-Closed with error.
///
/// # Errors
///
/// Returns [`NativeError`] on I/O errors or interior CRC/header corruption inside a complete frame.
pub fn read_valid_delta_overlays(
    txc_path: &Path,
    expected_base_crc: u32,
) -> NativeResult<DeltaOverlayState> {
    let txd_path = delta_log_path(txc_path);
    let raw = match fs::read(&txd_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(DeltaOverlayState::default());
        }
        Err(err) => return Err(NativeError::Io(err)),
    };
    decode_delta_overlays_from_bytes(&raw, expected_base_crc)
}

#[cfg(test)]
#[path = "delta_log_tests.rs"]
mod tests;
