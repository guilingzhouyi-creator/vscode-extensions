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
#[cfg(any(windows, unix))]
use std::io::Read;
#[cfg(not(any(windows, unix)))]
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fg_core::error::{FractalError, FractalResult};

/// Default sliding window cache size (64 KiB).
pub const DEFAULT_PACK_WINDOW_SIZE: usize = 64 * 1024;

/// Number of 64 KiB slots in the multi-slot window cache so interleaved delta reads avoid thrashing.
const WINDOW_CACHE_SLOTS: usize = 16;

/// Cached sliding window.
#[derive(Debug, Clone)]
struct WindowSlot {
    offset: u64,
    data: Vec<u8>,
    last_used: u64,
}

/// Multi-slot LRU window cache with bounded spare buffer reuse.
#[derive(Debug)]
struct WindowCache {
    slots: Vec<WindowSlot>,
    spare_buffers: Vec<Vec<u8>>,
    clock: u64,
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

fn copy_from_slot(slot: &mut WindowSlot, read: (u64, u64), dst: &mut [u8]) -> usize {
    let (offset, clock) = read;
    slot.last_used = clock;
    copy_from_bytes((slot.offset, &slot.data), offset, dst)
}

fn find_covering_slot(slots: &[WindowSlot], offset: u64) -> Option<usize> {
    slots
        .iter()
        .position(|slot| offset >= slot.offset && offset < slot.offset + slot.data.len() as u64)
}

fn prepare_window_buffer(buf: &mut Vec<u8>, fetch_size: usize, max_window_size: usize) {
    if buf.capacity() > max_window_size {
        buf.clear();
        buf.shrink_to(max_window_size);
    }
    buf.resize(fetch_size, 0);
}

fn recycle_spare_buffer(spares: &mut Vec<Vec<u8>>, mut buf: Vec<u8>, max_window_size: usize) {
    if spares.len() >= WINDOW_CACHE_SLOTS {
        return;
    }
    buf.clear();
    if buf.capacity() > max_window_size {
        buf.shrink_to(max_window_size);
    }
    spares.push(buf);
}

fn lru_slot_index(slots: &[WindowSlot]) -> Option<usize> {
    slots
        .iter()
        .enumerate()
        .min_by_key(|(_, slot)| slot.last_used)
        .map(|(idx, _)| idx)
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
            cached_windows: Mutex::new(WindowCache {
                slots: Vec::with_capacity(WINDOW_CACHE_SLOTS),
                spare_buffers: Vec::with_capacity(WINDOW_CACHE_SLOTS),
                clock: 0,
            }),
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
            if let Some(idx) = find_covering_slot(&cache.slots, offset) {
                cache.clock = cache.clock.wrapping_add(1);
                let clock = cache.clock;
                return Ok(copy_from_slot(&mut cache.slots[idx], (offset, clock), dst));
            }
            if let Some(spare) = cache.spare_buffers.pop() {
                Some(spare)
            } else if cache.slots.len() >= WINDOW_CACHE_SLOTS {
                lru_slot_index(&cache.slots).map(|idx| cache.slots.swap_remove(idx).data)
            } else {
                None
            }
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
        let clock = cache.clock;
        if let Some(idx) = find_covering_slot(&cache.slots, offset) {
            let copied = copy_from_slot(&mut cache.slots[idx], (offset, clock), dst);
            recycle_spare_buffer(&mut cache.spare_buffers, buffer, self.window_size);
            return Ok(copied);
        }

        let to_copy = copy_from_bytes((win_start, &buffer), offset, dst);
        let new_slot = WindowSlot {
            offset: win_start,
            data: buffer,
            last_used: clock,
        };
        if cache.slots.len() < WINDOW_CACHE_SLOTS {
            cache.slots.push(new_slot);
        } else if let Some(lru_idx) = lru_slot_index(&cache.slots) {
            let displaced = std::mem::replace(&mut cache.slots[lru_idx], new_slot);
            recycle_spare_buffer(&mut cache.spare_buffers, displaced.data, self.window_size);
        }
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

    /// Reads up to 16 header bytes starting at `offset` onto the stack without heap allocation.
    pub fn read_header_at(&self, offset: u64) -> FractalResult<([u8; 16], usize)> {
        let mut buf = [0u8; 16];
        let read = self.read_into_at(offset, &mut buf)?;
        Ok((buf, read))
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
}

/// Read-only streaming slice over a PackWindowReader for streaming decompression.
pub struct PackWindowStream<'a> {
    reader: &'a PackWindowReader,
    cursor: u64,
    end: u64,
}

impl<'a> PackWindowStream<'a> {
    /// Creates a bounded streaming view spanning `[start, end)` over `reader`.
    pub fn new(reader: &'a PackWindowReader, start: u64, end: u64) -> Self {
        Self {
            reader,
            cursor: start,
            end: end.min(reader.total_len()),
        }
    }
}

impl<'a> Read for PackWindowStream<'a> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cursor >= self.end || buf.is_empty() {
            return Ok(0);
        }
        let available = (self.end - self.cursor).min(buf.len() as u64) as usize;
        let read = self
            .reader
            .read_into_at(self.cursor, &mut buf[..available])
            .map_err(|err| std::io::Error::other(err.to_string()))?;
        self.cursor += read as u64;
        Ok(read)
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
        assert!(cache.slots.len() <= WINDOW_CACHE_SLOTS);
        assert!(cache.spare_buffers.len() <= WINDOW_CACHE_SLOTS);
        for slot in &cache.slots {
            assert!(slot.data.capacity() <= win_size);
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
        assert!(cache.slots.len() <= WINDOW_CACHE_SLOTS);
        assert!(cache.spare_buffers.len() <= WINDOW_CACHE_SLOTS);
        drop(cache);
        let _ = std::fs::remove_file(&path);
    }
}
