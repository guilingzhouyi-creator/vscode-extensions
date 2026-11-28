//! Module: fg-storage — Git Object Database Router
//! File Path: crates/fg-storage/src/backends/odb_router.rs
//! Architecture Role: The single object-reading entry point for a Git repository. Resolves an id
//!   through midx, then each pack index, then loose objects, returning `(kind, payload)`.
//! Dependencies & Triggers: Built by `Repo::open` and by every read command (`cat-file`,
//!   `ls-tree`, `rev-list`, `status`); replaces decentralized per-command object access.
//! Responsibilities: Backend selection, delta base resolution across packs, and a bounded object
//!   cache keyed by id.
//! Exit Semantics & Design Rationale:
//!   - Lookup order is midx → idx → loose (`has_loose_shard` avoids unnecessary loose stats).
//!   - `REF_DELTA` bases may live in a different pack than the delta that names them. The router is
//!     therefore the [`DeltaBaseSource`] for every pack it owns; letting a pack resolve its own bases
//!     alone would fail exactly on the objects that were packed together across a repack boundary.
//!   - A missing id returns `Ok(None)`. An unreadable directory or a corrupt pack returns `Err`. The
//!     two are not interchangeable: reporting absence for a permission failure tells an operator the
//!     object does not exist when it does.
//!   - `read_object` returns the payload *without* the `"<type> <len>\0"` header. Callers that need
//!     the id re-derive it with [`fg_core::models::compute_object_oid`], which is the only definition
//!     of an object id in this build.
//!
//! Domain Governance Rules: FGT-STO-001 (storage hierarchy), FGT-PRF-001.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

use flate2::{Decompress, FlushDecompress, Status};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{compute_object_oid, parse_loose_header, ObjectKind, Oid};
use fg_pools::{PageBufferPool, ShardedSieveCache};

use crate::backends::idx_file::PackIndex;
use crate::backends::midx_file::MultiPackIndex;
use crate::backends::pack_bitmap::PackBitmap;
use crate::backends::pack_file::{DeltaBaseSource, PackFile, PackedObject, MAX_CHAIN_DEPTH};

/// Default in-memory object cache capacity for the router (64 MiB).
pub const DEFAULT_ROUTER_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Suffix of a pack index file.
const IDX_SUFFIX: &str = ".idx";

/// Suffix of a packfile.
const PACK_SUFFIX: &str = ".pack";

/// Suffix of a pack bitmap file.
const BITMAP_SUFFIX: &str = ".bitmap";

/// Name of the multi-pack index inside `objects/pack`.
const MIDX_NAME: &str = "multi-pack-index";

thread_local! {
    static LOOSE_DECOMPRESSOR: RefCell<Decompress> = RefCell::new(Decompress::new(true));
}

/// Tri-state cache entries for lazy per-shard loose object directory probing.
const SHARD_UNKNOWN: u8 = 0;
const SHARD_ABSENT: u8 = 1;
const SHARD_PRESENT: u8 = 2;

/// Reads Git objects from a repository's object store.
pub struct OdbRouter {
    objects_dir: PathBuf,
    midx: Option<MultiPackIndex>,
    midx_pack_to_slot: Vec<Option<usize>>,
    packs: Vec<LoadedPack>,
    uncovered_packs: Vec<usize>,
    cache: Option<ShardedSieveCache<Oid, CachedObject>>,
    loose_shards: [AtomicU8; 256],
    pool: PageBufferPool,
}

/// One packfile handle whose index, pack reader, and bitmap open lazily on demand.
struct LoadedPack {
    pack_dir: PathBuf,
    stem: String,
    name: String,
    index: OnceLock<Result<PackIndex, String>>,
    pack: OnceLock<Result<PackFile, String>>,
    bitmap: OnceLock<Option<PackBitmap>>,
}

impl LoadedPack {
    fn new(pack_dir: PathBuf, stem: String) -> Self {
        let name = format!("{stem}{PACK_SUFFIX}");
        Self {
            pack_dir,
            stem,
            name,
            index: OnceLock::new(),
            pack: OnceLock::new(),
            bitmap: OnceLock::new(),
        }
    }

    fn index(&self) -> FractalResult<&PackIndex> {
        let loaded = self.index.get_or_init(|| {
            PackIndex::load(self.pack_dir.join(format!("{}{IDX_SUFFIX}", self.stem)))
                .map_err(|err| err.to_string())
        });
        loaded
            .as_ref()
            .map_err(|msg| FractalError::CorruptStore(msg.clone()))
    }

    fn pack(&self) -> FractalResult<&PackFile> {
        let loaded = self.pack.get_or_init(|| {
            PackFile::load(self.pack_dir.join(format!("{}{PACK_SUFFIX}", self.stem)))
                .map_err(|err| err.to_string())
        });
        loaded
            .as_ref()
            .map_err(|msg| FractalError::CorruptStore(msg.clone()))
    }

    fn bitmap(&self) -> Option<&PackBitmap> {
        self.bitmap
            .get_or_init(|| {
                let bitmap_path = self.pack_dir.join(format!("{}{BITMAP_SUFFIX}", self.stem));
                bitmap_path
                    .is_file()
                    .then(|| PackBitmap::open_fast(&bitmap_path).ok())
                    .flatten()
            })
            .as_ref()
    }
}

/// A cached object: kind plus reference-counted immutable payload (`FGT-PRF-001`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedObject {
    kind: ObjectKind,
    payload: Arc<[u8]>,
}

impl OdbRouter {
    /// Opens the object store rooted at `objects_dir`.
    ///
    /// A missing `pack` directory is a normal state: it means everything is loose. A `pack`
    /// directory that exists but cannot be read is an error, because that hides real damage.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] when `objects/pack` cannot be listed, and
    /// [`FractalError::CorruptStore`] when an index or pack is structurally invalid.
    pub fn open(objects_dir: impl Into<PathBuf>) -> FractalResult<Self> {
        Self::with_cache_budget(objects_dir, DEFAULT_ROUTER_CACHE_BYTES)
    }

    /// Opens the object store for `git_dir` (resolving linked worktree `commondir` to `objects/`).
    ///
    /// # Errors
    ///
    /// Propagates [`Self::open`] directory and pack-index loading errors.
    pub fn open_for_repo(git_dir: impl AsRef<Path>) -> FractalResult<Self> {
        let common_dir = fg_native::PolicyVaultStore::resolve_common_repo_dir(git_dir.as_ref());
        Self::open(common_dir.join("objects"))
    }

    /// Opens the object store with an explicit cache budget; zero disables caching.
    ///
    /// # Errors
    ///
    /// Same conditions as [`Self::open`].
    pub fn with_cache_budget(
        objects_dir: impl Into<PathBuf>,
        max_cache_bytes: usize,
    ) -> FractalResult<Self> {
        let objects_dir = objects_dir.into();
        let pack_dir = objects_dir.join("pack");
        let mut packs = Vec::new();
        let mut midx = None;

        match fs::metadata(&pack_dir) {
            Ok(meta) if meta.is_dir() => {
                let midx_path = pack_dir.join(MIDX_NAME);
                if midx_path.is_file() {
                    midx = Some(MultiPackIndex::load_fast(&midx_path)?);
                }
                packs = Self::discover_packs(&pack_dir)?;
            }
            Ok(_) => {
                return Err(FractalError::CorruptStore(format!(
                    "object store '{}' holds a `pack` entry that is not a directory",
                    objects_dir.display()
                )))
            }
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => {}
            Err(io_err) => return Err(FractalError::Io(io_err)),
        }

        let pack_slot_by_stem: HashMap<&str, usize> = packs
            .iter()
            .enumerate()
            .map(|(slot, pack)| (pack.stem.as_str(), slot))
            .collect();
        let midx_pack_to_slot: Vec<Option<usize>> = match midx.as_ref() {
            Some(index) => index
                .pack_names()
                .iter()
                .map(|midx_name| pack_slot_by_stem.get(pack_stem(midx_name)).copied())
                .collect(),
            None => Vec::new(),
        };
        let uncovered_packs: Vec<usize> = if midx.is_some() {
            let mut covered = vec![false; packs.len()];
            for slot in midx_pack_to_slot.iter().flatten() {
                if let Some(flag) = covered.get_mut(*slot) {
                    *flag = true;
                }
            }
            let uncovered: Vec<usize> = covered
                .into_iter()
                .enumerate()
                .filter_map(|(idx, is_cov)| (!is_cov).then_some(idx))
                .collect();
            for &idx in &uncovered {
                if let Some(pack) = packs.get(idx) {
                    let _ = pack.index()?;
                }
            }
            uncovered
        } else {
            for pack in &packs {
                let _ = pack.index()?;
            }
            if packs.len() <= 2 {
                for pack in &packs {
                    let _ = pack.pack()?;
                }
            }
            Vec::new()
        };

        Ok(Self {
            objects_dir,
            midx,
            midx_pack_to_slot,
            packs,
            uncovered_packs,
            cache: if max_cache_bytes > 0 {
                Some(ShardedSieveCache::new(max_cache_bytes))
            } else {
                None
            },
            loose_shards: [const { AtomicU8::new(SHARD_UNKNOWN) }; 256],
            pool: PageBufferPool::default(),
        })
    }

    /// Probes a single loose object fanout directory `objects/{xx}` using a stack hex buffer.
    fn probe_loose_shard(objects_dir: &Path, first_byte: u8) -> bool {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let hex = [
            DIGITS[usize::from(first_byte >> 4)],
            DIGITS[usize::from(first_byte & 0x0f)],
        ];
        let Ok(shard_name) = std::str::from_utf8(&hex) else {
            return false;
        };
        let shard_dir = objects_dir.join(shard_name);
        fs::read_dir(&shard_dir)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false)
    }

    /// Lazily probes and caches whether `objects/{first_byte:02x}` contains any entries.
    #[inline]
    fn has_loose_shard(&self, first_byte: u8) -> bool {
        let slot = &self.loose_shards[usize::from(first_byte)];
        match slot.load(Ordering::Acquire) {
            SHARD_PRESENT => return true,
            SHARD_ABSENT => return false,
            _ => {}
        }
        let present = Self::probe_loose_shard(&self.objects_dir, first_byte);
        let next = if present { SHARD_PRESENT } else { SHARD_ABSENT };
        match slot.compare_exchange(SHARD_UNKNOWN, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => present,
            Err(existing) => existing == SHARD_PRESENT,
        }
    }

    /// Discovers every `*.idx` that has a matching `*.pack` without eagerly mapping them.
    fn discover_packs(pack_dir: &Path) -> FractalResult<Vec<LoadedPack>> {
        let mut names: Vec<String> = Vec::new();
        let mut probe = String::with_capacity(64);
        for entry in fs::read_dir(pack_dir)? {
            let entry = entry?;
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !file_name.ends_with(IDX_SUFFIX) {
                continue;
            }
            let stem = &file_name[..file_name.len() - IDX_SUFFIX.len()];
            probe.clear();
            probe.push_str(stem);
            probe.push_str(PACK_SUFFIX);
            if pack_dir.join(&probe).is_file() {
                names.push(stem.to_owned());
            }
        }
        names.sort();

        let mut packs = Vec::with_capacity(names.len());
        for stem in names {
            packs.push(LoadedPack::new(pack_dir.to_path_buf(), stem));
        }
        Ok(packs)
    }

    /// Directory this router reads from.
    pub fn objects_dir(&self) -> &Path {
        &self.objects_dir
    }

    /// Number of packs currently discovered.
    pub fn pack_count(&self) -> usize {
        self.packs.len()
    }

    /// Returns the pack bitmap for the given pack, lazily loading it on first request.
    pub fn pack_bitmap(&self, pack_index: usize) -> Option<&PackBitmap> {
        self.packs.get(pack_index).and_then(LoadedPack::bitmap)
    }

    /// Total number of objects the pack indexes list.
    pub fn indexed_object_count(&self) -> usize {
        self.packs
            .iter()
            .filter_map(|pack| pack.index().ok().map(PackIndex::object_count))
            .sum()
    }

    /// Number of objects the multi-pack index lists, when one is loaded.
    pub fn midx_object_count(&self) -> Option<usize> {
        self.midx.as_ref().map(MultiPackIndex::object_count)
    }

    /// Number of objects in the store as Git's *approximate* count defines it.
    ///
    /// Git's `odb_source_files_count_objects` skips the loose source entirely under
    /// `ODB_COUNT_OBJECTS_APPROXIMATE`, which is the flag the abbreviation-width heuristic passes.
    /// Counting loose objects as well would shift the width by one on a repository that has not
    /// been repacked recently, and the width is visible in every `index` and `log` line.
    ///
    /// The multi-pack index is preferred when present because it already spans every pack; falling
    /// back to summing the individual indexes covers a store whose midx is stale or absent.
    pub fn approximate_object_count(&self) -> usize {
        match self.midx_object_count() {
            Some(count) => count,
            None => self.indexed_object_count(),
        }
    }

    /// Returns every object id listed in the loaded pack indexes and loose objects directory.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] on read failure.
    pub fn all_oids(&self) -> FractalResult<Vec<Oid>> {
        let mut oids = Vec::with_capacity(self.approximate_object_count().min(65_536));
        for pack in &self.packs {
            let index = pack.index()?;
            for i in 0..index.object_count() {
                if let Some(oid) = index.oid_at(i) {
                    oids.push(oid);
                }
            }
        }
        if self.objects_dir.is_dir() {
            Self::collect_loose_oids(&self.objects_dir, &mut oids)?;
        }
        oids.sort();
        oids.dedup();
        Ok(oids)
    }

    /// Scans 2-character fanout directories for loose Git objects.
    fn collect_loose_oids(objects_dir: &Path, oids: &mut Vec<Oid>) -> FractalResult<()> {
        for entry in fs::read_dir(objects_dir)? {
            let entry = entry?;
            let dir_name = entry.file_name();
            let dir_str = dir_name.to_string_lossy();
            if dir_str.len() != 2 {
                continue;
            }
            if !entry.file_type()?.is_dir() {
                continue;
            }
            for file_entry in fs::read_dir(entry.path())? {
                let file_entry = file_entry?;
                let file_name = file_entry.file_name();
                let file_str = file_name.to_string_lossy();
                if file_str.len() == 38 && dir_str.is_ascii() && file_str.is_ascii() {
                    let mut hex_buf = [0u8; 40];
                    hex_buf[..2].copy_from_slice(dir_str.as_bytes());
                    hex_buf[2..].copy_from_slice(file_str.as_bytes());
                    if let Ok(full_hex) = std::str::from_utf8(&hex_buf) {
                        if let Ok(oid) = Oid::from_hex(full_hex) {
                            oids.push(oid);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Resolves all object ids matching a 4..=40 character hexadecimal prefix using 256-bucket fanout.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] on directory read failure.
    pub fn find_by_hex_prefix(&self, prefix: &str) -> FractalResult<Vec<Oid>> {
        let lower = prefix.trim().to_ascii_lowercase();
        if lower.len() < 4 || lower.len() > 40 || !lower.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(Vec::new());
        }
        let Ok(first_byte) = u8::from_str_radix(&lower[..2], 16) else {
            return Ok(Vec::new());
        };
        let mut matches = Vec::new();
        for pack in &self.packs {
            pack.index()?.match_prefix(first_byte, &lower, &mut matches);
        }
        let bucket_dir = self.objects_dir.join(&lower[..2]);
        if bucket_dir.is_dir() {
            let suffix_prefix = &lower[2..];
            for file_entry in fs::read_dir(&bucket_dir)? {
                let file_entry = file_entry?;
                let file_str = file_entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase();
                if file_str.len() == 38
                    && file_str.starts_with(suffix_prefix)
                    && file_str.is_ascii()
                {
                    let mut hex_buf = [0u8; 40];
                    hex_buf[..2].copy_from_slice(&lower.as_bytes()[..2]);
                    hex_buf[2..].copy_from_slice(file_str.as_bytes());
                    if let Ok(full_hex) = std::str::from_utf8(&hex_buf) {
                        if let Ok(oid) = Oid::from_hex(full_hex) {
                            matches.push(oid);
                        }
                    }
                }
            }
        }
        matches.sort();
        matches.dedup();
        Ok(matches)
    }

    /// Reports whether `oid` exists in the in-memory pack indexes or loose shard directory without
    /// inflating pack entries or resolving delta chains.
    pub fn contains(&self, oid: &Oid) -> bool {
        if let Some(cache) = self.cache.as_ref() {
            if cache.contains(oid) {
                return true;
            }
        }
        if let Some(midx) = self.midx.as_ref() {
            if midx.lookup(oid).is_some() {
                return true;
            }
            if self
                .uncovered_packs
                .iter()
                .filter_map(|&idx| self.packs.get(idx))
                .any(|pack| pack.index().is_ok_and(|idx| idx.lookup(oid).is_some()))
            {
                return true;
            }
        } else if self
            .packs
            .iter()
            .any(|pack| pack.index().is_ok_and(|idx| idx.lookup(oid).is_some()))
        {
            return true;
        }
        self.has_loose_shard(oid.as_bytes()[0]) && self.loose_object_path(oid).is_file()
    }

    /// Returns `(kind, payload)` for `oid`, or `None` when the object is absent.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] when a pack that should contain the object cannot be
    /// decoded, and [`FractalError::Io`] when the loose object cannot be read.
    pub fn read(&self, oid: &Oid) -> FractalResult<Option<PackedObject>> {
        self.read_with_depth(oid, MAX_CHAIN_DEPTH)
    }

    /// Reads the uncompressed payload byte size for `oid` without inflating non-delta pack blobs
    /// or loose payloads.
    ///
    /// Returns `None` when `oid` is not stored in packs or loose shards.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`], [`FractalError::ObjectCodec`], or
    /// [`FractalError::Io`] when a matching pack or loose object header cannot be decoded.
    pub fn read_object_size(&self, oid: &Oid) -> FractalResult<Option<u64>> {
        if let Some(cached) = self.cache.as_ref().and_then(|cache| cache.get(oid)) {
            return Ok(Some(cached.payload.len() as u64));
        }
        if let Some(size) =
            self.lookup_packed(oid, |pack, offset| pack.read_object_size_at(offset))?
        {
            return Ok(Some(size));
        }
        if self.has_loose_shard(oid.as_bytes()[0]) {
            return self.read_loose_header_size(oid);
        }
        Ok(None)
    }

    /// Returns a zero-copy reference-counted `(kind, Arc<[u8]>)` handle for `oid`, or `None` when absent.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] when a pack entry is invalid and [`FractalError::Io`]
    /// on loose object read failure.
    pub fn read_shared(&self, oid: &Oid) -> FractalResult<Option<(ObjectKind, Arc<[u8]>)>> {
        self.read_shared_with_depth(oid, MAX_CHAIN_DEPTH)
    }

    /// Resolves `oid` as a shared `(ObjectKind, Arc<[u8]>)`, returning an error when absent.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when the id is absent.
    pub fn read_shared_required(&self, oid: &Oid) -> FractalResult<(ObjectKind, Arc<[u8]>)> {
        match self.read_shared(oid)? {
            Some(pair) => Ok(pair),
            None => Err(FractalError::ObjectCodec(format!(
                "object {} is not present in '{}'",
                oid.to_hex(),
                self.objects_dir.display()
            ))),
        }
    }

    /// Reads `(kind, Arc<[u8]>)` for `oid` with an explicit remaining delta-chain depth budget.
    fn read_shared_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<(ObjectKind, Arc<[u8]>)>> {
        if let Some(cache) = self.cache.as_ref() {
            if let Some(hit) = cache.get(oid) {
                return Ok(Some((hit.kind, hit.payload)));
            }
        }
        let resolved = self.resolve_uncached_shared_with_depth(oid, remaining_depth)?;
        let Some((kind, payload)) = resolved else {
            return Ok(None);
        };
        if let Some(cache) = self.cache.as_ref() {
            cache.insert(
                *oid,
                CachedObject {
                    kind,
                    payload: Arc::clone(&payload),
                },
                payload.len(),
            );
        }
        Ok(Some((kind, payload)))
    }

    /// Reads `(kind, payload)` for `oid` with an explicit remaining delta-chain depth budget.
    fn read_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<PackedObject>> {
        if self.cache.is_some() {
            return Ok(self.read_shared_with_depth(oid, remaining_depth)?.map(
                |(kind, payload)| PackedObject {
                    kind,
                    payload: payload.as_ref().to_vec(),
                },
            ));
        }
        self.resolve_uncached_with_depth(oid, remaining_depth)
    }

    /// Resolves `oid` into an immutable `Arc<[u8]>` with zero clone across packed objects.
    fn resolve_uncached_shared_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<(ObjectKind, Arc<[u8]>)>> {
        if let Some(found) = self.read_packed_shared_with_depth(oid, remaining_depth)? {
            return Ok(Some(found));
        }
        if self.has_loose_shard(oid.as_bytes()[0]) {
            if let Some(loose) = self.read_loose(oid)? {
                return Ok(Some((loose.kind, Arc::from(loose.payload))));
            }
        }
        Ok(None)
    }

    /// Resolves `oid` from in-memory packs/MIDX first, then loose objects if the shard exists.
    fn resolve_uncached_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<PackedObject>> {
        if let Some(found) = self.read_packed_with_depth(oid, remaining_depth)? {
            return Ok(Some(found));
        }
        if self.has_loose_shard(oid.as_bytes()[0]) {
            return self.read_loose(oid);
        }
        Ok(None)
    }

    /// Reads a loose object using a pooled inflate buffer and reused zlib state (`FGT-PRF-001`).
    fn read_loose(&self, oid: &Oid) -> FractalResult<Option<PackedObject>> {
        let path = self.loose_object_path(oid);
        let raw = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(io_err) => return Err(FractalError::Io(io_err)),
        };
        let mut inflated = self.pool.acquire_guard();
        inflate_loose_into(&raw, &mut inflated, &path)?;
        let (kind, payload) = split_object_header(&inflated, oid)?;
        Ok(Some(PackedObject { kind, payload }))
    }

    /// Reads an object through the multi-pack index, then through each pack index, propagating `remaining_depth`.
    pub(crate) fn read_packed_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<PackedObject>> {
        self.lookup_packed(oid, |pack, offset| {
            pack.read_at_with_depth(offset, self, remaining_depth)
        })
    }

    /// Reads `(ObjectKind, Arc<[u8]>)` via MIDX/pack indexes without extra byte clones.
    pub(crate) fn read_packed_shared_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<(ObjectKind, Arc<[u8]>)>> {
        self.lookup_packed(oid, |pack, offset| {
            pack.read_shared_at_with_depth(offset, self, remaining_depth)
        })
    }

    fn lookup_packed<T>(
        &self,
        oid: &Oid,
        read_at: impl Fn(&crate::backends::pack_file::PackFile, u64) -> FractalResult<T>,
    ) -> FractalResult<Option<T>> {
        let mut midx_err = None;
        if let Some(midx) = self.midx.as_ref() {
            if let Some(location) = midx.lookup(oid) {
                let slot = self
                    .midx_pack_to_slot
                    .get(location.pack_id as usize)
                    .copied()
                    .flatten();
                if let Some(pack_entry) = slot.and_then(|idx| self.packs.get(idx)) {
                    match pack_entry.pack().and_then(|p| read_at(p, location.offset)) {
                        Ok(result) => return Ok(Some(result)),
                        Err(err) => midx_err = Some(err),
                    }
                }
            }
        }
        if self.midx.is_some() && midx_err.is_none() {
            for &idx in &self.uncovered_packs {
                let Some(pack_entry) = self.packs.get(idx) else {
                    continue;
                };
                if let Some(offset) = pack_entry.index()?.lookup(oid) {
                    return read_at(pack_entry.pack()?, offset).map(Some);
                }
            }
        } else {
            for pack_entry in &self.packs {
                if let Some(offset) = pack_entry.index()?.lookup(oid) {
                    return read_at(pack_entry.pack()?, offset).map(Some);
                }
            }
        }
        match midx_err {
            Some(err) => Err(err),
            None => Ok(None),
        }
    }

    /// Reads only `<kind> <decimal-size>\0` for a loose object using a stack-allocated buffer.
    fn read_loose_header_size(&self, oid: &Oid) -> FractalResult<Option<u64>> {
        let path = self.loose_object_path(oid);
        let mut file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(io_err) => return Err(FractalError::Io(io_err)),
        };
        let header = LOOSE_DECOMPRESSOR.with(|cell| {
            if let Ok(mut decomp) = cell.try_borrow_mut() {
                inflate_loose_header(&mut decomp, &mut file, &path)
            } else {
                let mut decomp = Decompress::new(true);
                inflate_loose_header(&mut decomp, &mut file, &path)
            }
        })?;
        let Some((nul_pos, buf)) = header else {
            return self
                .read_loose(oid)
                .map(|opt| opt.map(|obj| obj.payload.len() as u64));
        };
        parse_loose_header_prefix(&buf[..nul_pos], oid).map(Some)
    }

    /// Resolves `oid` through the object store with an explicit remaining delta-chain budget.
    fn read_required_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<PackedObject> {
        match self.read_with_depth(oid, remaining_depth)? {
            Some(object) => Ok(object),
            None => Err(FractalError::ObjectCodec(format!(
                "object {} is not present in '{}'",
                oid.to_hex(),
                self.objects_dir.display()
            ))),
        }
    }

    /// Path of the loose object file for `oid`, formatted on the stack without heap allocation.
    fn loose_object_path(&self, oid: &Oid) -> PathBuf {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let bytes = oid.as_slice();
        let mut hex = [0u8; 64];
        let hex_len = bytes.len() * 2;
        for (idx, &byte) in bytes.iter().enumerate() {
            hex[idx * 2] = DIGITS[usize::from(byte >> 4)];
            hex[idx * 2 + 1] = DIGITS[usize::from(byte & 0x0f)];
        }
        let hex_str = std::str::from_utf8(&hex[..hex_len]).unwrap_or("");
        self.objects_dir.join(&hex_str[..2]).join(&hex_str[2..])
    }

    /// Pack file names currently open, in the order `OOFF` pack positions refer to.
    pub fn pack_names(&self) -> Vec<String> {
        self.packs.iter().map(|pack| pack.name.clone()).collect()
    }

    /// Resolves an object id, requiring it to exist.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::ObjectCodec`] when the id is absent, carrying the id itself so the
    /// caller can report which lookup failed.
    pub fn read_required(&self, oid: &Oid) -> FractalResult<PackedObject> {
        match self.read(oid)? {
            Some(object) => Ok(object),
            None => Err(FractalError::ObjectCodec(format!(
                "object {} is not present in '{}'",
                oid.to_hex(),
                self.objects_dir.display()
            ))),
        }
    }

    /// Verifies that an object's bytes still hash to its id.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::HashMismatch`] when the recomputed id differs.
    pub fn verify(&self, oid: &Oid) -> FractalResult<()> {
        let object = self.read_required(oid)?;
        let actual = compute_object_oid(object.kind, &object.payload);
        if actual == *oid {
            return Ok(());
        }
        Err(FractalError::HashMismatch {
            expected: oid.to_hex(),
            actual: actual.to_hex(),
        })
    }
}

impl DeltaBaseSource for OdbRouter {
    fn read_base(&self, oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
        let object = self.read_required(oid)?;
        Ok((object.kind, object.payload))
    }

    fn read_base_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<(ObjectKind, Vec<u8>)> {
        let object = self.read_required_with_depth(oid, remaining_depth)?;
        Ok((object.kind, object.payload))
    }

    fn read_base_shared_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<(ObjectKind, Arc<[u8]>)> {
        self.read_shared_with_depth(oid, remaining_depth)?
            .ok_or_else(|| {
                FractalError::ObjectCodec(format!(
                    "object {} is not present in '{}'",
                    oid.to_hex(),
                    self.objects_dir.display()
                ))
            })
    }
}

impl fg_core::traits::OdbStore for OdbRouter {
    fn read_object(&self, oid: &Oid) -> FractalResult<Vec<u8>> {
        use std::io::Write as _;
        let object = self.read_required(oid)?;
        let mut framed = Vec::with_capacity(32 + object.payload.len());
        let _ = write!(
            framed,
            "{} {}\0",
            object.kind.as_str(),
            object.payload.len()
        );
        framed.extend_from_slice(&object.payload);
        Ok(framed)
    }

    fn write_object(&self, _object_type: &str, _payload: &[u8]) -> FractalResult<Oid> {
        Err(FractalError::AccessDenied(String::from(
            "OdbRouter is read-only; use LooseOdb for writes",
        )))
    }

    fn has_object(&self, oid: &Oid) -> bool {
        self.contains(oid)
    }
}

/// Extracts the bare pack stem from a `.idx` or `.pack` filename.
fn pack_stem(name: &str) -> &str {
    name.strip_suffix(IDX_SUFFIX)
        .or_else(|| name.strip_suffix(PACK_SUFFIX))
        .unwrap_or(name)
}

fn inflate_loose_into(raw: &[u8], out: &mut Vec<u8>, path: &Path) -> FractalResult<()> {
    LOOSE_DECOMPRESSOR.with(|cell| {
        if let Ok(mut decomp) = cell.try_borrow_mut() {
            run_loose_inflate(&mut decomp, raw, out, path)
        } else {
            let mut decomp = Decompress::new(true);
            run_loose_inflate(&mut decomp, raw, out, path)
        }
    })
}

fn run_loose_inflate(
    decomp: &mut Decompress,
    raw: &[u8],
    out: &mut Vec<u8>,
    path: &Path,
) -> FractalResult<()> {
    decomp.reset(true);
    out.clear();
    let mut in_pos = 0usize;
    loop {
        if out.len() == out.capacity() {
            out.reserve(64 * 1024);
        }
        let before_in = decomp.total_in();
        let before_out = out.len();
        let status = decomp
            .decompress_vec(&raw[in_pos..], out, FlushDecompress::None)
            .map_err(|io_err| err_loose_inflate(path, &io_err.to_string()))?;
        let used = (decomp.total_in() - before_in) as usize;
        in_pos += used;
        if status == Status::StreamEnd {
            return Ok(());
        }
        if used == 0 && out.len() == before_out && out.len() < out.capacity() {
            return Err(err_loose_inflate(path, "truncated zlib stream"));
        }
    }
}

#[cold]
fn err_loose_inflate(path: &Path, reason: &str) -> FractalError {
    FractalError::CorruptStore(format!(
        "loose object '{}' failed to inflate: {reason}",
        path.display()
    ))
}

#[cold]
fn err_loose_header(path: &Path, reason: impl fmt::Display) -> FractalError {
    FractalError::ObjectCodec(format!(
        "loose object '{}' failed to decode header: {reason}",
        path.display()
    ))
}

fn inflate_loose_header(
    decomp: &mut Decompress,
    file: &mut fs::File,
    path: &Path,
) -> FractalResult<Option<(usize, [u8; 64])>> {
    decomp.reset(true);
    let mut in_buf = [0u8; 256];
    let mut out_buf = [0u8; 64];
    let mut out_len = 0usize;
    loop {
        let read_len = file.read(&mut in_buf)?;
        if read_len == 0 {
            if let Some(nul_pos) = out_buf[..out_len].iter().position(|&byte| byte == 0) {
                return Ok(Some((nul_pos, out_buf)));
            }
            return Err(err_loose_header(path, "truncated zlib stream"));
        }
        let mut in_pos = 0usize;
        while in_pos < read_len {
            let before_in = decomp.total_in();
            let before_out = decomp.total_out();
            let status = decomp
                .decompress(
                    &in_buf[in_pos..read_len],
                    &mut out_buf[out_len..],
                    FlushDecompress::None,
                )
                .map_err(|err| err_loose_header(path, err))?;
            let used = (decomp.total_in() - before_in) as usize;
            let produced = (decomp.total_out() - before_out) as usize;
            in_pos += used;
            out_len += produced;
            if let Some(nul_pos) = out_buf[..out_len].iter().position(|&byte| byte == 0) {
                return Ok(Some((nul_pos, out_buf)));
            }
            if status == Status::StreamEnd {
                return Err(FractalError::ObjectCodec(
                    "missing NUL delimiter in loose object header".into(),
                ));
            }
            if out_len == out_buf.len() {
                return Ok(None);
            }
            if used == 0 && produced == 0 {
                return Err(err_loose_header(path, "truncated zlib stream"));
            }
        }
    }
}

fn parse_loose_header_prefix(header_bytes: &[u8], oid: &Oid) -> FractalResult<u64> {
    let header = std::str::from_utf8(header_bytes).map_err(|_| {
        FractalError::ObjectCodec(format!(
            "loose object {}: invalid UTF-8 header",
            oid.to_hex()
        ))
    })?;
    let (type_str, len_str) = header.split_once(' ').ok_or_else(|| {
        FractalError::ObjectCodec(format!(
            "loose object {}: missing space in header",
            oid.to_hex()
        ))
    })?;
    if ObjectKind::from_header_name(type_str).is_none() {
        return Err(FractalError::ObjectCodec(format!(
            "loose object {}: unknown object type '{type_str}'",
            oid.to_hex()
        )));
    }
    len_str.parse::<u64>().map_err(|_| {
        FractalError::ObjectCodec(format!(
            "loose object {}: invalid header length '{len_str}'",
            oid.to_hex()
        ))
    })
}

/// Splits `"<type> <len>\0"` from a loose object's uncompressed bytes.
///
/// # Errors
///
/// Returns [`FractalError::ObjectCodec`] when the header is absent, names an unknown type, declares a
/// length that disagrees with the payload, or is not NUL-terminated.
fn split_object_header(raw: &[u8], oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
    let (kind, payload) = parse_loose_header(raw).map_err(|err| {
        FractalError::ObjectCodec(format!("loose object {}: {err}", oid.to_hex()))
    })?;
    Ok((kind, payload.to_vec()))
}

#[cfg(test)]
#[path = "odb_router_tests.rs"]
mod tests;

#[cfg(test)]
mod lazy_shard_tests {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use flate2::write::ZlibEncoder;
    use flate2::Compression;

    use fg_core::models::{compute_object_oid, ObjectKind, Oid};

    use super::{OdbRouter, SHARD_ABSENT, SHARD_PRESENT, SHARD_UNKNOWN};

    fn scratch_dir(label: &str) -> PathBuf {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp")
            .join("fg-odb-router-lazy");
        let _ = fs::create_dir_all(&base);
        let path = base.join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create scratch");
        path
    }

    fn write_valid_loose(objects_dir: &std::path::Path, content: &[u8]) -> Oid {
        let oid = compute_object_oid(ObjectKind::Blob, content);
        let hex = oid.to_hex();
        let shard = objects_dir.join(&hex[..2]);
        fs::create_dir_all(&shard).expect("create shard");
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        write!(enc, "blob {}\0", content.len()).expect("hdr");
        enc.write_all(content).expect("body");
        let compressed = enc.finish().expect("finish");
        fs::write(shard.join(&hex[2..]), compressed).expect("write loose");
        oid
    }

    #[test]
    fn odb_router_is_send_and_sync_and_caches_per_shard_lazily() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<OdbRouter>();

        let dir = scratch_dir("lazy_per_shard");
        let present_a = write_valid_loose(&dir, b"shard-present-a");
        let present_b = write_valid_loose(&dir, b"shard-present-b");
        let absent_byte = present_a.as_bytes()[0].wrapping_add(1);
        let absent_byte = if absent_byte == present_b.as_bytes()[0] {
            absent_byte.wrapping_add(1)
        } else {
            absent_byte
        };
        let absent_oid = Oid::from_bytes([absent_byte; 20]);

        let router = Arc::new(OdbRouter::with_cache_budget(&dir, 0).expect("open"));

        // Initially all 256 slots are unknown (0); no upfront 257-read_dir scan occurred.
        assert_eq!(
            router.loose_shards[usize::from(present_a.as_bytes()[0])].load(Ordering::Acquire),
            SHARD_UNKNOWN
        );
        assert_eq!(
            router.loose_shards[usize::from(absent_byte)].load(Ordering::Acquire),
            SHARD_UNKNOWN
        );

        // Absent shard lookup caches SHARD_ABSENT (1) without touching other shards.
        assert!(!router.contains(&absent_oid));
        assert!(matches!(router.read(&absent_oid), Ok(None)));
        assert_eq!(
            router.loose_shards[usize::from(absent_byte)].load(Ordering::Acquire),
            SHARD_ABSENT
        );
        assert_eq!(
            router.loose_shards[usize::from(present_a.as_bytes()[0])].load(Ordering::Acquire),
            SHARD_UNKNOWN
        );

        // Present shard lookup caches SHARD_PRESENT (2) and reads object cleanly.
        assert_eq!(
            router.read_required(&present_a).expect("read a").payload,
            b"shard-present-a"
        );
        assert_eq!(
            router.loose_shards[usize::from(present_a.as_bytes()[0])].load(Ordering::Acquire),
            SHARD_PRESENT
        );

        // Concurrent multi-shard reads across threads exercise CAS transition safely.
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let r = Arc::clone(&router);
                scope.spawn(move || {
                    assert!(!r.contains(&absent_oid));
                    assert_eq!(
                        r.read_required(&present_b).expect("read b").payload,
                        b"shard-present-b"
                    );
                });
            }
        });
        assert_eq!(
            router.loose_shards[usize::from(present_b.as_bytes()[0])].load(Ordering::Acquire),
            SHARD_PRESENT
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
