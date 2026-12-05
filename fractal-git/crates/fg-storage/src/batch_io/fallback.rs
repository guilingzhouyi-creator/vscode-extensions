//! Module: fg-storage::batch_io::fallback — Safe Bounded-Parallel Positioned Read Fallback
//! File Path: crates/fg-storage/src/batch_io/fallback.rs

use std::fs::File;
#[cfg(unix)]
use std::os::unix::fs::FileExt as _;
#[cfg(windows)]
use std::os::windows::fs::FileExt as _;

use fg_core::error::{FractalError, FractalResult};
use fg_pools::{try_run_morsel_parallel, DEFAULT_MAX_WORKERS};

use super::{BatchIoStats, ReadRange};

fn read_exact_positioned(file: &File, offset: u64, dst: &mut [u8]) -> FractalResult<()> {
    let mut filled = 0usize;
    while filled < dst.len() {
        #[cfg(windows)]
        let n = file.seek_read(&mut dst[filled..], offset + filled as u64)?;
        #[cfg(unix)]
        let n = file.read_at(&mut dst[filled..], offset + filled as u64)?;
        #[cfg(not(any(windows, unix)))]
        let n = {
            let _ = (file, offset, filled);
            0usize
        };
        if n == 0 {
            return Err(FractalError::CorruptStore(
                "BatchFileIo encountered unexpected EOF during positioned read".to_owned(),
            ));
        }
        filled += n;
    }
    Ok(())
}

/// Executes positioned file reads across a bounded morsel pool and populates `out`.
pub(super) fn read_ranges_fallback(
    file: &File,
    ranges: &[ReadRange],
    out: &mut [Vec<u8>],
) -> FractalResult<BatchIoStats> {
    if ranges.len() < 8 {
        let mut total_bytes = 0u64;
        for (range, buf) in ranges.iter().zip(out.iter_mut()) {
            if !buf.is_empty() {
                read_exact_positioned(file, range.offset, buf)?;
                total_bytes += buf.len() as u64;
            }
        }
        return Ok(BatchIoStats {
            submitted: ranges.len(),
            completed: ranges.len(),
            bytes_read: total_bytes,
            used_native_completion: false,
        });
    }

    let indices: Vec<usize> = (0..ranges.len()).collect();
    let chunks = try_run_morsel_parallel(&indices, 16, DEFAULT_MAX_WORKERS, |_, sub| {
        sub.iter()
            .map(|&idx| read_single_range_item(file, idx, ranges[idx]))
            .collect()
    })
    .map_err(|msg| FractalError::Io(std::io::Error::other(msg)))?;

    let mut total_bytes = 0u64;
    for (idx, item) in chunks {
        let buf = item?;
        total_bytes += buf.len() as u64;
        out[idx] = buf;
    }

    Ok(BatchIoStats {
        submitted: ranges.len(),
        completed: ranges.len(),
        bytes_read: total_bytes,
        used_native_completion: false,
    })
}

fn read_single_range_item(
    file: &File,
    idx: usize,
    range: ReadRange,
) -> (usize, FractalResult<Vec<u8>>) {
    if range.len == 0 {
        return (idx, Ok(Vec::new()));
    }
    let mut buf = vec![0u8; range.len];
    let read_outcome = read_exact_positioned(file, range.offset, &mut buf);
    (idx, read_outcome.map(|()| buf))
}
