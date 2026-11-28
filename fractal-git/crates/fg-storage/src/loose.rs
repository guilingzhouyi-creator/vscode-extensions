//! Module: fg-storage — Loose Git Object Database Store
//! File Path: crates/fg-storage/src/loose.rs
//! Architecture Role: Implements `OdbStore` for standard on-disk Git loose object storage
//!   (`.git/objects/xx/yyyy...`) with zlib compression, pooled staging buffers, and atomic writes.
//! Dependencies & Triggers: Consumed by commit materialization, CAS bridge, projection, and CLI reads.
//! Responsibilities: Persist canonical `<type> <len>\0<payload>` loose objects atomically with zlib
//!   level-1 framing, decompress loose objects through thread-cached `PageBufferPool` guards without
//!   draining pool capacity, and serve hot reads from an `Arc<[u8]>` byte-budgeted sharded SIEVE cache.
//! Exit Semantics & Design Rationale:
//!   - `ShardedSieveCache` stores `Arc<[u8]>` and uses shared read-lock `AtomicBool` hit marking so
//!     concurrent readers bump an atomic refcount without contending on a write lock (`FGT-PRF-001`).
//!   - `PooledBuffer` is borrowed as `&[u8]` rather than `take()`n so buffers return to the pool warm.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-STO-001`: Storage layer crash safety guard
//! - `FGT-PRF-001`: Zero transient heap allocation guard in hot paths
//! - `FGT-POL-001`: Memory pool capacity retention guard

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use sha1::{Digest, Sha1};
use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{ObjectKind, Oid};
use fg_core::traits::OdbStore;
use fg_core::write_file_atomic;
use fg_pools::{BufferSizeClass, PageBufferPool, ShardedSieveCache};

/// Default in-memory object cache capacity for LooseOdb (32 MiB).
pub const DEFAULT_ODB_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Maximum scratch capacity retained in thread-local loose compression buffers (2 MiB).
const MAX_RETAINED_LOOSE_SCRATCH: usize = 2 * 1024 * 1024;

/// Durability synchronization mode for loose object writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LooseWriteSyncMode {
    /// Flushes OS buffers with `sync_all()` on every written loose object.
    #[default]
    PerObjectSync,
    /// Skips per-object `sync_all()` during bulk ingestion; callers sync at batch end.
    BatchNoSync,
}

/// Reusable compression state and scratch buffers for zero-churn bulk loose-object writes (`FGT-PRF-001`).
pub struct LooseWriteScratch {
    compressor: Compress,
    compressed: Vec<u8>,
    framed: Vec<u8>,
}

impl Default for LooseWriteScratch {
    fn default() -> Self {
        Self {
            compressor: Compress::new(Compression::new(1), true),
            compressed: Vec::with_capacity(64 * 1024),
            framed: Vec::with_capacity(64 * 1024),
        }
    }
}

impl LooseWriteScratch {
    /// Creates a reusable loose-object compression scratch pad initialized at zlib level 1.
    pub fn new() -> Self {
        Self {
            compressor: Compress::new(Compression::new(1), true),
            compressed: Vec::with_capacity(64 * 1024),
            framed: Vec::with_capacity(64 * 1024),
        }
    }

    /// Formats `<type> <len>\0<payload>` into the reusable `framed` buffer and returns a slice.
    pub fn frame_object(&mut self, kind: ObjectKind, payload: &[u8]) -> &[u8] {
        frame_object_into(&mut self.framed, kind, payload);
        &self.framed
    }

    /// Releases excess capacity after unusually large objects so thread-local storage stays bounded.
    fn trim_excess_capacity(&mut self) {
        if self.compressed.capacity() > MAX_RETAINED_LOOSE_SCRATCH {
            self.compressed.clear();
            self.compressed.shrink_to(64 * 1024);
        }
        if self.framed.capacity() > MAX_RETAINED_LOOSE_SCRATCH {
            self.framed.clear();
            self.framed.shrink_to(64 * 1024);
        }
    }
}

/// Writes `<kind> <len>\0<payload>` into `framed` after clearing it.
fn frame_object_into(framed: &mut Vec<u8>, kind: ObjectKind, payload: &[u8]) {
    framed.clear();
    framed.reserve(32 + payload.len());
    let _ = write!(framed, "{} {}\0", kind.as_str(), payload.len());
    framed.extend_from_slice(payload);
}

/// Compresses `input` at zlib level 1 using a caller-owned `Compress` state and output `Vec`.
fn compress_with_reused_state(
    compressor: &mut Compress,
    compressed: &mut Vec<u8>,
    input: &[u8],
) -> FractalResult<()> {
    compressor.reset();
    compressed.clear();
    let initial_comp_cap = (input.len() / 2 + 64).max(256);
    compressed.reserve(initial_comp_cap);

    let mut input_offset = 0usize;
    loop {
        if compressed.len() == compressed.capacity() {
            compressed.reserve(4096);
        }
        let before_in = compressor.total_in() as usize;
        let status = compressor
            .compress_vec(&input[input_offset..], compressed, FlushCompress::Finish)
            .map_err(|compress_err| FractalError::Io(std::io::Error::other(compress_err)))?;
        let consumed = (compressor.total_in() as usize).saturating_sub(before_in);
        input_offset += consumed;
        match status {
            Status::StreamEnd => break,
            Status::Ok | Status::BufError => {
                if compressed.len() == compressed.capacity()
                    || (consumed == 0 && input_offset >= input.len())
                {
                    compressed.reserve(4096);
                }
            }
        }
    }
    Ok(())
}

thread_local! {
    static LOOSE_WRITE_SCRATCH: RefCell<LooseWriteScratch> = RefCell::new(LooseWriteScratch::new());
    static LOOSE_DECOMPRESS: RefCell<Decompress> = RefCell::new(Decompress::new(true));
}

/// Inflates a complete loose-object zlib stream into `out` reusing `decompressor`.
fn inflate_loose_with_state(
    decompressor: &mut Decompress,
    compressed: &[u8],
    out: &mut Vec<u8>,
) -> FractalResult<()> {
    decompressor.reset(true);
    out.clear();
    let initial_cap = compressed.len().saturating_mul(2).clamp(256, 64 * 1024);
    if out.capacity() < initial_cap {
        out.reserve(initial_cap - out.capacity());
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
            .map_err(|decomp_err| FractalError::Io(std::io::Error::other(decomp_err)))?;
        let consumed = (decompressor.total_in() as usize).saturating_sub(before_in);
        in_offset += consumed;
        if status == Status::StreamEnd {
            return Ok(());
        }
        if consumed == 0 && out.len() == before_out && out.len() < out.capacity() {
            return Err(FractalError::CorruptStore(
                "truncated loose object zlib stream".to_owned(),
            ));
        }
    }
}

/// Encodes `oid` as lowercase hexadecimal into a stack-allocated 64-byte buffer without heap allocation.
fn encode_oid_hex_stack<'a>(oid: &Oid, out: &'a mut [u8; 64]) -> &'a str {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let raw = oid.as_slice();
    let mut pos = 0;
    for &byte in raw {
        out[pos] = DIGITS[usize::from(byte >> 4)];
        out[pos + 1] = DIGITS[usize::from(byte & 0x0f)];
        pos += 2;
    }
    std::str::from_utf8(&out[..pos]).unwrap_or("")
}

/// On-disk loose object database backend with integrated byte-budgeted sharded SIEVE cache.
pub struct LooseOdb {
    git_dir: PathBuf,
    cache: Option<ShardedSieveCache<Oid, Arc<[u8]>>>,
    pool: PageBufferPool,
}

impl LooseOdb {
    /// Creates a loose object database handle for target `.git` repository directory
    /// with default 32 MiB cache.
    pub fn new(git_dir: impl Into<PathBuf>) -> Self {
        Self::with_cache_budget(git_dir, DEFAULT_ODB_CACHE_BYTES)
    }

    /// Creates a loose object database handle with a custom byte-budgeted sharded SIEVE cache.
    pub fn with_cache_budget(git_dir: impl Into<PathBuf>, max_bytes: usize) -> Self {
        let common_dir = fg_native::PolicyVaultStore::resolve_common_repo_dir(&git_dir.into());
        Self {
            git_dir: common_dir,
            cache: if max_bytes > 0 {
                Some(ShardedSieveCache::new(max_bytes))
            } else {
                None
            },
            pool: PageBufferPool::default(),
        }
    }

    /// Creates a loose object database handle without in-memory caching.
    pub fn without_cache(git_dir: impl Into<PathBuf>) -> Self {
        let common_dir = fg_native::PolicyVaultStore::resolve_common_repo_dir(&git_dir.into());
        Self {
            git_dir: common_dir,
            cache: None,
            pool: PageBufferPool::default(),
        }
    }

    /// Returns the current memory usage of the cache in bytes.
    pub fn cache_bytes(&self) -> usize {
        self.cache
            .as_ref()
            .map(|object_cache| object_cache.current_bytes())
            .unwrap_or(0)
    }

    /// Returns the number of cached objects.
    pub fn cache_len(&self) -> usize {
        self.cache
            .as_ref()
            .map(|object_cache| object_cache.len())
            .unwrap_or(0)
    }

    /// Computes the disk path for a loose object by its OID without heap hex-string allocation.
    pub fn object_path(git_dir: &Path, oid: &Oid) -> PathBuf {
        let mut hex_buf = [0u8; 64];
        let hex = encode_oid_hex_stack(oid, &mut hex_buf);
        let (dir_name, file_name) = hex.split_at(2);
        let mut path = git_dir.to_path_buf();
        path.push("objects");
        path.push(dir_name);
        path.push(file_name);
        path
    }

    /// Directly writes a raw loose object payload atomically, reusing a thread-local compressor.
    pub fn write_loose_object_raw(
        git_dir: &Path,
        oid: &Oid,
        raw_payload: &[u8],
    ) -> FractalResult<()> {
        LOOSE_WRITE_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let outcome = Self::write_loose_object_with_scratch(
                git_dir,
                oid,
                raw_payload,
                &mut scratch,
                LooseWriteSyncMode::PerObjectSync,
            );
            scratch.trim_excess_capacity();
            outcome
        })
    }

    /// Writes a raw loose object payload using caller-supplied reusable compression state and
    /// configurable per-object durability synchronization (`FGT-PRF-001`).
    ///
    /// # Errors
    ///
    /// Propagates filesystem creation, compression, and atomic write errors.
    pub fn write_loose_object_with_scratch(
        git_dir: &Path,
        oid: &Oid,
        raw_payload: &[u8],
        scratch: &mut LooseWriteScratch,
        sync_mode: LooseWriteSyncMode,
    ) -> FractalResult<()> {
        let obj_path = Self::object_path(git_dir, oid);
        if obj_path.exists() {
            return Ok(()); // Object is immutable and already present
        }

        // Compress with zlib level 1: Git writes loose objects at Z_BEST_SPEED. The level is matched
        // for speed and usual stream parity, but the emitted bytes are still implementation-defined
        // (flate2 uses miniz_oxide/zlib-rs, Git links zlib), so object identity must never depend on them.
        compress_with_reused_state(
            &mut scratch.compressor,
            &mut scratch.compressed,
            raw_payload,
        )?;
        let sync_each = matches!(sync_mode, LooseWriteSyncMode::PerObjectSync);
        write_file_atomic(&obj_path, &scratch.compressed, sync_each)?;
        Ok(())
    }

    /// Frames `<kind> <len>\0<payload>` into `scratch` and writes the loose object atomically
    /// with zero per-object heap allocation.
    ///
    /// # Errors
    ///
    /// Propagates filesystem creation, compression, and atomic write errors.
    pub fn write_loose_object_framed(
        git_dir: &Path,
        oid: &Oid,
        kind: ObjectKind,
        payload: &[u8],
        scratch: &mut LooseWriteScratch,
        sync_mode: LooseWriteSyncMode,
    ) -> FractalResult<()> {
        let obj_path = Self::object_path(git_dir, oid);
        if obj_path.exists() {
            return Ok(());
        }

        frame_object_into(&mut scratch.framed, kind, payload);
        compress_with_reused_state(
            &mut scratch.compressor,
            &mut scratch.compressed,
            &scratch.framed,
        )?;
        let sync_each = matches!(sync_mode, LooseWriteSyncMode::PerObjectSync);
        write_file_atomic(&obj_path, &scratch.compressed, sync_each)?;
        Ok(())
    }

    /// Writes an object into the loose ODB without per-object `sync_all()` for bulk ingestion.
    ///
    /// # Errors
    ///
    /// Propagates header formatting, compression, and I/O errors.
    pub fn write_object_nosync(&self, object_type: &str, payload: &[u8]) -> FractalResult<Oid> {
        self.write_object_with_sync(object_type, payload, LooseWriteSyncMode::BatchNoSync)
    }

    /// Flushes loose object directory entries after a [`LooseWriteSyncMode::BatchNoSync`] batch.
    #[cfg(unix)]
    pub fn sync_objects_dir(git_dir: &Path) {
        let objects_dir = git_dir.join("objects");
        if let Ok(entries) = fs::read_dir(&objects_dir) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                    if let Ok(dir_handle) = fs::File::open(entry.path()) {
                        let _ = dir_handle.sync_all();
                    }
                }
            }
        }
        if let Ok(root_handle) = fs::File::open(&objects_dir) {
            let _ = root_handle.sync_all();
        }
    }

    /// Directory handles cannot be synced via `std::fs::File::open` on non-Unix targets.
    #[cfg(not(unix))]
    pub fn sync_objects_dir(_git_dir: &Path) {}

    fn write_object_with_sync(
        &self,
        object_type: &str,
        payload: &[u8],
        sync_mode: LooseWriteSyncMode,
    ) -> FractalResult<Oid> {
        let mut pooled_buffer = self.pool.acquire_guard_sized(BufferSizeClass::Page);
        pooled_buffer.clear();
        write!(pooled_buffer, "{} {}\0", object_type, payload.len())?;
        pooled_buffer.extend_from_slice(payload);

        let mut hasher = Sha1::new();
        hasher.update(&pooled_buffer);
        let hash: [u8; 20] = hasher.finalize().into();
        let oid = Oid::from_bytes(hash);

        LOOSE_WRITE_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let outcome = Self::write_loose_object_with_scratch(
                &self.git_dir,
                &oid,
                &pooled_buffer,
                &mut scratch,
                sync_mode,
            );
            scratch.trim_excess_capacity();
            outcome
        })?;

        if let Some(ref cache) = self.cache {
            let size = pooled_buffer.len();
            if size <= cache.max_bytes() {
                cache.insert(oid, Arc::<[u8]>::from(pooled_buffer.as_slice()), size);
            }
        }

        Ok(oid)
    }
}

/// Convenience function to write a loose Git object from hex OID.
pub fn write_loose_object(git_dir: &Path, oid_hex: &str, raw_payload: &[u8]) -> FractalResult<()> {
    let oid = Oid::from_hex(oid_hex)?;
    LooseOdb::write_loose_object_raw(git_dir, &oid, raw_payload)
}

impl OdbStore for LooseOdb {
    fn read_object(&self, oid: &Oid) -> FractalResult<Vec<u8>> {
        if let Some(ref cache) = self.cache {
            if let Some(cached) = cache.get(oid) {
                return Ok(cached.as_ref().to_vec());
            }
        }

        let path = Self::object_path(&self.git_dir, oid);
        let compressed_bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => {
                return Err(FractalError::ObjectCodec(format!(
                    "Object not found: {}",
                    oid.to_hex()
                )));
            }
            Err(io_err) => return Err(FractalError::Io(io_err)),
        };

        let mut pooled_buffer = self.pool.acquire_guard_sized(BufferSizeClass::Page);
        LOOSE_DECOMPRESS.with(|cell| {
            let mut decompressor = cell.borrow_mut();
            inflate_loose_with_state(&mut decompressor, &compressed_bytes, &mut pooled_buffer)
        })?;

        if let Some(ref cache) = self.cache {
            let size = pooled_buffer.len();
            if size <= cache.max_bytes() {
                let shared: Arc<[u8]> = Arc::from(pooled_buffer.as_slice());
                cache.insert(*oid, shared, size);
            }
        }

        Ok(pooled_buffer.as_slice().to_vec())
    }

    fn write_object(&self, object_type: &str, payload: &[u8]) -> FractalResult<Oid> {
        self.write_object_with_sync(object_type, payload, LooseWriteSyncMode::PerObjectSync)
    }

    fn write_object_nosync(&self, object_type: &str, payload: &[u8]) -> FractalResult<Oid> {
        self.write_object_with_sync(object_type, payload, LooseWriteSyncMode::BatchNoSync)
    }

    fn sync_batch(&self) {
        Self::sync_objects_dir(&self.git_dir);
    }

    fn has_object(&self, oid: &Oid) -> bool {
        if let Some(ref cache) = self.cache {
            if cache.contains(oid) {
                return true;
            }
        }
        Self::object_path(&self.git_dir, oid).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_core::models::compute_object_oid;

    #[test]
    fn write_object_nosync_and_scratch_reuse_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let odb = LooseOdb::without_cache(dir.path());
        let oid_a = odb.write_object_nosync("blob", b"first").expect("nosync a");
        let oid_b = odb
            .write_object_nosync("blob", b"second-object")
            .expect("nosync b");
        assert_eq!(odb.read_object(&oid_a).expect("read a"), b"blob 5\0first");
        assert_eq!(
            odb.read_object(&oid_b).expect("read b"),
            b"blob 13\0second-object"
        );

        let mut scratch = LooseWriteScratch::new();
        let oid_c = compute_object_oid(ObjectKind::Blob, b"framed-c");
        LooseOdb::write_loose_object_framed(
            dir.path(),
            &oid_c,
            ObjectKind::Blob,
            b"framed-c",
            &mut scratch,
            LooseWriteSyncMode::BatchNoSync,
        )
        .expect("framed c");
        LooseOdb::sync_objects_dir(dir.path());
        assert_eq!(
            odb.read_object(&oid_c).expect("read c"),
            b"blob 8\0framed-c"
        );
    }
}
