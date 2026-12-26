//! Module: fg-storage — Segmented Packfile Window Reader
//! File Path: crates/fg-storage/src/backends/pack_window.rs
//! Architecture Role: Provides segmented, windowed, on-demand read-only access to packfiles,
//!   avoiding whole-file heap allocations for multi-hundred-megabyte archives.
//! Dependencies & Triggers: Consumed by `PackFile` when file size exceeds `PACK_WINDOW_THRESHOLD`.
//! Responsibilities: Maintain file handle, sliding byte window cache, and streaming decompression reader.
//! Exit Semantics & Design Rationale:
//!   - Sliding window caches up to `window_size` bytes to amortize seek/read syscalls.
//!   - Thread-safe interior mutability using `std::sync::Mutex`, released around disk I/O.
//!   - Evicted slot buffers are recycled in-place and shrunk when oversized to bound memory.
//!
//! Domain Governance Rules: FGT-STO-001 (pack reader safety), FGT-PRF-001 (bounded memory).

use std::fs::File;
#[cfg(not(any(windows, unix)))]
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fg_core::error::{FractalError, FractalResult};

/// Default sliding window cache size (64 KiB).
pub const DEFAULT_PACK_WINDOW_SIZE: usize = 64 * 1024;

/// Number of 64 KiB slots in the multi-slot window cache so interleaved delta reads avoid thrashing.
const WINDOW_CACHE_SLOTS: usize = 16;

/// Data-oriented SoA multi-slot LRU window cache with contiguous metadata and sparse buffer reuse.
#[derive(Debug)]
struct WindowCache {
    offsets: [u64; WINDOW_CACHE_SLOTS],
    last_used: [u64; WINDOW_CACHE_SLOTS],
    occupied: u16,
    buffers: [Vec<u8>; WINDOW_CACHE_SLOTS],
    spare_buffers: Vec<Vec<u8>>,
    clock: u64,
}

impl WindowCache {
    fn new() -> Self {
        Self {
            offsets: [0u64; WINDOW_CACHE_SLOTS],
            last_used: [0u64; WINDOW_CACHE_SLOTS],
            occupied: 0,
            buffers: std::array::from_fn(|_| Vec::new()),
            spare_buffers: Vec::with_capacity(WINDOW_CACHE_SLOTS),
            clock: 0,
        }
    }

    #[inline]
    fn find_covering_slot(&self, offset: u64) -> Option<usize> {
        let mut mask = self.occupied;
        while mask != 0 {
            let idx = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let start = self.offsets[idx];
            let len = self.buffers[idx].len() as u64;
            if offset >= start && offset < start + len {
                return Some(idx);
            }
        }
        None
    }

    #[inline]
    fn copy_from_slot(&mut self, idx: usize, offset: u64, dst: &mut [u8]) -> usize {
        self.clock = self.clock.wrapping_add(1);
        self.last_used[idx] = self.clock;
        copy_from_bytes((self.offsets[idx], &self.buffers[idx]), offset, dst)
    }

    fn alloc_or_evict_slot(&mut self) -> (usize, Option<Vec<u8>>) {
        let free_mask = (!self.occupied) & (((1u32 << WINDOW_CACHE_SLOTS) - 1) as u16);
        if free_mask != 0 {
            let free_idx = free_mask.trailing_zeros() as usize;
            return (free_idx, self.spare_buffers.pop());
        }
        let lru_idx = (1..WINDOW_CACHE_SLOTS)
            .min_by_key(|&idx| self.last_used[idx])
            .map_or(0, |best| {
                if self.last_used[0] <= self.last_used[best] {
                    0
                } else {
                    best
                }
            });
        self.occupied &= !(1u16 << lru_idx);
        let evicted = std::mem::take(&mut self.buffers[lru_idx]);
        (lru_idx, Some(evicted))
    }

    fn insert_slot(&mut self, win_start: u64, buffer: Vec<u8>, max_window_size: usize) -> usize {
        let (target_idx, previous) = self.alloc_or_evict_slot();
        if let Some(buf) = previous {
            recycle_spare_buffer(&mut self.spare_buffers, buf, max_window_size);
        }
        self.offsets[target_idx] = win_start;
        self.buffers[target_idx] = buffer;
        self.last_used[target_idx] = self.clock;
        self.occupied |= 1u16 << target_idx;
        target_idx
    }
}

#[cold]
fn err_window(msg: &str) -> FractalError {
    FractalError::CorruptStore(msg.to_owned())
}

fn copy_from_bytes(window: (u64, &[u8]), offset: u64, dst: &mut [u8]) -> usize {
    let (win_start, data) = window;
    let rel = (offset - win_start) as usize;
    let to_copy = dst.len().min(data.len() - rel);
    dst[..to_copy].copy_from_slice(&data[rel..rel + to_copy]);
    to_copy
}

fn prepare_window_buffer(buf: &mut Vec<u8>, fetch_size: usize, max_window_size: usize) {
    if buf.capacity() > max_window_size {
        buf.clear();
        buf.shrink_to(max_window_size);
    }
    buf.resize(fetch_size, 0);
}

fn recycle_spare_buffer(spares: &mut Vec<Vec<u8>>, mut buf: Vec<u8>, max_window_size: usize) {
    if spares.len() >= WINDOW_CACHE_SLOTS || buf.capacity() == 0 {
        return;
    }
    buf.clear();
    if buf.capacity() > max_window_size {
        buf.shrink_to(max_window_size);
    }
    spares.push(buf);
}

#[cfg(windows)]
fn read_at_offset(file: &File, offset: u64, dst: &mut [u8]) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_read(dst, offset)
}

#[cfg(unix)]
fn read_at_offset(file: &File, offset: u64, dst: &mut [u8]) -> std::io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(dst, offset)
}

#[cfg(not(any(windows, unix)))]
fn read_at_offset(file: &Mutex<File>, offset: u64, dst: &mut [u8]) -> std::io::Result<usize> {
    let mut guard = file
        .lock()
        .map_err(|_| std::io::Error::other("Pack file lock poisoned"))?;
    guard.seek(SeekFrom::Start(offset))?;
    guard.read(dst)
}

/// Thread-safe windowed packfile reader.
#[derive(Debug)]
pub struct PackWindowReader {
    path: PathBuf,
    #[cfg(any(windows, unix))]
    file: File,
    #[cfg(not(any(windows, unix)))]
    file: Mutex<File>,
    total_len: u64,
    window_size: usize,
    cached_windows: Mutex<WindowCache>,
}

impl PackWindowReader {
    /// Opens a packfile for windowed read-only access.
    pub fn open(path: impl Into<PathBuf>, window_size: usize) -> FractalResult<Self> {
        let path = path.into();
        let file = File::open(&path)?;
        let total_len = file.metadata()?.len();
        Ok(Self {
            path,
            #[cfg(any(windows, unix))]
            file,
            #[cfg(not(any(windows, unix)))]
            file: Mutex::new(file),
            total_len,
            window_size: window_size.max(4096),
            cached_windows: Mutex::new(WindowCache::new()),
        })
    }

    /// Path to the underlying packfile on disk.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Total byte length of the packfile.
    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    fn read_exact_raw(&self, mut offset: u64, mut dst: &mut [u8]) -> FractalResult<()> {
        while !dst.is_empty() {
            let bytes_read = read_at_offset(&self.file, offset, dst)?;
            if bytes_read == 0 {
                return Err(err_window("Unexpected EOF while reading pack window"));
            }
            offset += bytes_read as u64;
            dst = &mut dst[bytes_read..];
        }
        Ok(())
    }

    fn copy_from_windows(&self, offset: u64, dst: &mut [u8]) -> FractalResult<usize> {
        let taken_buffer = {
            let mut cache = self
                .cached_windows
                .lock()
                .map_err(|_| err_window("Pack window lock poisoned"))?;
            if let Some(idx) = cache.find_covering_slot(offset) {
                return Ok(cache.copy_from_slot(idx, offset, dst));
            }
            cache.spare_buffers.pop()
        };

        let ws = self.window_size as u64;
        let win_start = (offset / ws) * ws;
        let fetch_size = self
            .window_size
            .min((self.total_len - win_start).min(usize::MAX as u64) as usize);
        let mut buffer = taken_buffer.unwrap_or_else(|| Vec::with_capacity(self.window_size));
        prepare_window_buffer(&mut buffer, fetch_size, self.window_size);

        if let Err(read_err) = self.read_exact_raw(win_start, &mut buffer) {
            if let Ok(mut cache) = self.cached_windows.lock() {
                recycle_spare_buffer(&mut cache.spare_buffers, buffer, self.window_size);
            }
            return Err(read_err);
        }

        let mut cache = self
            .cached_windows
            .lock()
            .map_err(|_| err_window("Pack window lock poisoned"))?;
        cache.clock = cache.clock.wrapping_add(1);
        if let Some(idx) = cache.find_covering_slot(offset) {
            let copied = cache.copy_from_slot(idx, offset, dst);
            recycle_spare_buffer(&mut cache.spare_buffers, buffer, self.window_size);
            return Ok(copied);
        }

        let to_copy = copy_from_bytes((win_start, &buffer), offset, dst);
        cache.insert_slot(win_start, buffer, self.window_size);
        Ok(to_copy)
    }

    /// Reads up to `dst.len()` bytes starting at `offset` directly into `dst` with zero heap allocation.
    pub fn read_into_at(&self, offset: u64, dst: &mut [u8]) -> FractalResult<usize> {
        if dst.is_empty() || offset >= self.total_len {
            return Ok(0);
        }
        let remaining = (self.total_len - offset).min(dst.len() as u64) as usize;
        let target = &mut dst[..remaining];
        if remaining > self.window_size {
            self.read_exact_raw(offset, target)?;
            return Ok(remaining);
        }
        let mut copied = 0usize;
        while copied < remaining {
            let chunk = self.copy_from_windows(offset + copied as u64, &mut target[copied..])?;
            if chunk == 0 {
                break;
            }
            copied += chunk;
        }
        Ok(copied)
    }

    /// Reads exactly `len` bytes starting at `offset` using the multi-slot sliding window cache.
    pub fn read_exact_at(&self, offset: u64, len: usize) -> FractalResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let end = offset.checked_add(len as u64).ok_or_else(|| {
            FractalError::CorruptStore(format!("Offset overflow: {offset} + {len}"))
        })?;
        if end > self.total_len {
            return Err(FractalError::CorruptStore(format!(
                "Read out of bounds in '{}': offset {offset} + len {len} > total {}",
                self.path.display(),
                self.total_len
            )));
        }
        let mut buffer = vec![0u8; len];
        if self.read_into_at(offset, &mut buffer)? != len {
            return Err(err_window("Unexpected EOF while reading pack window"));
        }
        Ok(buffer)
    }

    /// Reads a single byte at `offset` without heap allocation.
    pub fn read_byte_at(&self, offset: u64) -> FractalResult<u8> {
        if offset >= self.total_len {
            return Err(err_window("Read out of bounds in pack window"));
        }
        let mut byte = [0u8; 1];
        if self.read_into_at(offset, &mut byte)? == 0 {
            return Err(err_window("Unexpected EOF while reading pack window"));
        }
        Ok(byte[0])
    }

    /// Reads multiple disjoint/overlapping ranges concurrently via OS completion I/O.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] on out-of-bounds ranges or propagates I/O errors.
    pub fn read_ranges_batch(
        &self,
        ranges: &[crate::batch_io::ReadRange],
    ) -> FractalResult<Vec<Vec<u8>>> {
        if ranges.len() < 4 {
            let mut out = Vec::with_capacity(ranges.len());
            for range in ranges {
                out.push(self.read_exact_at(range.offset, range.len)?);
            }
            return Ok(out);
        }
        let batch = crate::batch_io::BatchFileIo::open(&self.path)?;
        batch.read_ranges_batch(ranges)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn write_pattern_file(label: &str, total_len: usize) -> PathBuf {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp")
            .join("fg-pack-window");
        let _ = fs_create_dir_all(&base);
        let path = base.join(format!("{label}_{}.bin", std::process::id()));
        let bytes: Vec<u8> = (0..total_len).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, bytes).expect("write pattern file");
        path
    }

    fn fs_create_dir_all(path: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    #[test]
    fn evicts_reuses_and_shrinks_oversized_buffers_within_bounds() {
        let win_size = 4096usize;
        let path = write_pattern_file("reuse", win_size * 24 + 123);
        let reader = PackWindowReader::open(&path, win_size).expect("open window reader");

        // Inject an oversized spare buffer to verify shrink_to bounds on reuse.
        {
            let mut cache = reader.cached_windows.lock().expect("lock");
            cache.spare_buffers.push(Vec::with_capacity(win_size * 8));
        }

        let mut dst = [0u8; 64];
        for slot_idx in 0..24u64 {
            let offset = slot_idx * win_size as u64 + 17;
            let n = reader.read_into_at(offset, &mut dst).expect("read window");
            assert_eq!(n, 64);
            for (k, &byte) in dst.iter().enumerate() {
                assert_eq!(byte, ((offset as usize + k) % 251) as u8);
            }
        }

        let cache = reader.cached_windows.lock().expect("lock");
        assert!(cache.occupied.count_ones() as usize <= WINDOW_CACHE_SLOTS);
        assert!(cache.spare_buffers.len() <= WINDOW_CACHE_SLOTS);
        for buf in &cache.buffers {
            assert!(buf.capacity() <= win_size);
        }
        for spare in &cache.spare_buffers {
            assert!(spare.capacity() <= win_size);
        }
        drop(cache);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn concurrent_reads_across_windows_preserve_exact_bytes_and_bounds() {
        let win_size = 4096usize;
        let total = win_size * 24;
        let path = write_pattern_file("concurrent", total);
        let reader = Arc::new(PackWindowReader::open(&path, win_size).expect("open"));

        let mut handles = Vec::new();
        for tid in 0..6usize {
            let shared = Arc::clone(&reader);
            handles.push(std::thread::spawn(move || {
                let mut buf = [0u8; 128];
                for step in 0..60usize {
                    let window_idx = (tid * 7 + step) % 24;
                    let offset = (window_idx * win_size + (step * 13) % (win_size - 128)) as u64;
                    let read = shared.read_into_at(offset, &mut buf).expect("read");
                    assert_eq!(read, 128);
                    for (k, &byte) in buf.iter().enumerate() {
                        assert_eq!(byte, ((offset as usize + k) % 251) as u8);
                    }
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker joined");
        }

        let cache = reader.cached_windows.lock().expect("lock");
        assert!(cache.occupied.count_ones() as usize <= WINDOW_CACHE_SLOTS);
        assert!(cache.spare_buffers.len() <= WINDOW_CACHE_SLOTS);
        drop(cache);
        let _ = std::fs::remove_file(&path);
    }
}
