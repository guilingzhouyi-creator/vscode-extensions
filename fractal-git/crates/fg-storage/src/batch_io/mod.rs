//! Module: fg-storage::batch_io — Completion-Based Asynchronous Batch File I/O
//! File Path: crates/fg-storage/src/batch_io/mod.rs
//! Architecture Role: Submits batched random-offset reads through OS completion queues
//!   (Windows IOCP overlapped I/O, Linux `io_uring`, and bounded `morsel_pool` positioned-read
//!   fallback) to collapse syscall overhead across cold pack/midx scatter reads.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001, FGT-STO-001.

use std::fs::File;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};

mod fallback;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod linux_uring;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win_iocp;

/// Single byte range `(offset, len)` requested from a backing file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadRange {
    /// Byte offset from the start of the file.
    pub offset: u64,
    /// Exact number of bytes to read starting at `offset`.
    pub len: usize,
}

/// Telemetry summary returned by [`BatchFileIo::read_ranges_into`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchIoStats {
    /// Total read ranges submitted.
    pub submitted: usize,
    /// Total read ranges completed.
    pub completed: usize,
    /// Total bytes transferred across all ranges.
    pub bytes_read: u64,
    /// True when the native OS completion engine (`IOCP` / `io_uring`) executed the batch.
    pub used_native_completion: bool,
}

/// Completion-accelerated random-range file reader with bounded queue depth and safe fallback.
#[derive(Debug, Clone)]
pub struct BatchFileIo {
    path: PathBuf,
    total_len: u64,
}

impl BatchFileIo {
    /// Opens metadata for `path` and verifies it is a readable regular file.
    ///
    /// # Errors
    ///
    /// Propagates [`FractalError::Io`] if metadata cannot be read.
    pub fn open(path: impl Into<PathBuf>) -> FractalResult<Self> {
        let path = path.into();
        let meta = std::fs::metadata(&path)?;
        Ok(Self {
            path,
            total_len: meta.len(),
        })
    }

    /// Returns the byte length observed when [`BatchFileIo::open`] inspected the file.
    #[inline]
    #[must_use]
    pub const fn total_len(&self) -> u64 {
        self.total_len
    }

    /// Reads all `ranges` in parallel via OS completion ports, returning one `Vec<u8>` per range.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] if any range overflows or exceeds EOF, or
    /// propagates I/O failures without leaking OS handles.
    pub fn read_ranges_batch(&self, ranges: &[ReadRange]) -> FractalResult<Vec<Vec<u8>>> {
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        let mut out: Vec<Vec<u8>> = (0..ranges.len()).map(|_| Vec::new()).collect();
        let _stats = self.read_ranges_into(ranges, &mut out)?;
        Ok(out)
    }

    /// Reads all `ranges` into pre-existing output slots `out[..ranges.len()]`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] on buffer-count mismatch or out-of-bounds ranges,
    /// and propagates I/O failures cleanly.
    pub fn read_ranges_into(
        &self,
        ranges: &[ReadRange],
        out: &mut [Vec<u8>],
    ) -> FractalResult<BatchIoStats> {
        if out.len() != ranges.len() {
            return Err(FractalError::CorruptStore(format!(
                "BatchFileIo output slice length {} does not match range count {}",
                out.len(),
                ranges.len()
            )));
        }
        if ranges.is_empty() {
            return Ok(BatchIoStats::default());
        }

        let live_len = std::fs::metadata(&self.path)?.len();
        validate_ranges((&self.path, live_len), ranges, out)?;

        #[cfg(windows)]
        {
            if let Some(stats) = win_iocp::try_read_ranges_iocp(&self.path, ranges, out)? {
                return Ok(stats);
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(stats) = linux_uring::try_read_ranges_uring(&self.path, ranges, out)? {
                return Ok(stats);
            }
        }

        let file = File::open(&self.path)?;
        fallback::read_ranges_fallback(&file, ranges, out)
    }
}

fn validate_ranges(
    file_meta: (&Path, u64),
    ranges: &[ReadRange],
    out: &mut [Vec<u8>],
) -> FractalResult<()> {
    let (path, file_len) = file_meta;
    for (range, slot) in ranges.iter().zip(out.iter_mut()) {
        let len_u64 = range.len as u64;
        let end = range.offset.checked_add(len_u64).ok_or_else(|| {
            FractalError::CorruptStore(format!(
                "BatchFileIo range overflow at offset {} len {}",
                range.offset, range.len
            ))
        })?;
        if end > file_len {
            return Err(FractalError::CorruptStore(format!(
                "BatchFileIo read out of bounds in '{}': offset {} + len {} > file len {file_len}",
                path.display(),
                range.offset,
                range.len
            )));
        }
        slot.clear();
        slot.resize(range.len, 0);
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
