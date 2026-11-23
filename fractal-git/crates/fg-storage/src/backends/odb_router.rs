//! Module: fg-storage — Git Object Database Router
//! File Path: crates/fg-storage/src/backends/odb_router.rs
//! Architecture Role: The single object-reading entry point for a Git repository. Resolves an id
//!   through loose objects, then the multi-pack index, then each pack index in turn, and returns
//!   `(kind, payload)` for every backend.
//! Dependencies & Triggers: Built by `Repo::open` and by every read command (`cat-file`,
//!   `ls-tree`, `rev-list`, `status`); replaces decentralized per-command object access.
//! Responsibilities: Backend selection, delta base resolution across packs, and a bounded object
//!   cache keyed by id.
//! Exit Semantics & Design Rationale:
//!   - Lookup order is loose → midx → each idx. Loose is one `stat`; the midx covers all packs in one
//!     binary search; the per-pack scan exists only for a repository whose midx is stale or absent.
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
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::{Decompress, FlushDecompress, Status};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{compute_object_oid, parse_loose_header, ObjectKind, Oid};
use fg_pools::{ByteLruCache, PageBufferPool};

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

/// Reads Git objects from a repository's object store.
pub struct OdbRouter {
    objects_dir: PathBuf,
    midx: Option<MultiPackIndex>,
    midx_pack_to_slot: Vec<Option<usize>>,
    packs: Vec<LoadedPack>,
    cache: Option<ByteLruCache<Oid, CachedObject>>,
    loose_shard_mask: [u64; 4],
    pool: PageBufferPool,
}

/// One packfile together with its index.
struct LoadedPack {
    name: String,
    index: PackIndex,
    pack: PackFile,
    bitmap: Option<PackBitmap>,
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
                    midx = Some(MultiPackIndex::load(&midx_path)?);
                }
                packs = Self::load_packs(&pack_dir)?;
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

        let loose_shard_mask = Self::scan_loose_shards(&objects_dir);
        let midx_pack_to_slot = match midx.as_ref() {
            Some(index) => index
                .pack_names()
                .iter()
                .map(|midx_name| {
                    let needle = pack_stem(midx_name);
                    packs
                        .iter()
                        .position(|pack| pack_stem(&pack.name) == needle)
                })
                .collect(),
            None => Vec::new(),
        };

        Ok(Self {
            objects_dir,
            midx,
            midx_pack_to_slot,
            packs,
            cache: if max_cache_bytes > 0 {
                Some(ByteLruCache::new(max_cache_bytes))
            } else {
                None
            },
            loose_shard_mask,
            pool: PageBufferPool::default(),
        })
    }

    /// Scans `objects_dir` once at open time to build a 256-bit presence mask of non-empty loose shards.
    fn scan_loose_shards(objects_dir: &Path) -> [u64; 4] {
        let mut mask = [0u64; 4];
        let Ok(entries) = fs::read_dir(objects_dir) else {
            return mask;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let raw = name.as_encoded_bytes();
            if raw.len() != 2 {
                continue;
            }
            let Some(byte) = parse_two_hex(raw[0], raw[1]) else {
                continue;
            };
            let is_non_empty_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false)
                && fs::read_dir(entry.path())
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
            if is_non_empty_dir {
                mask[(byte >> 6) as usize] |= 1u64 << (byte & 63);
            }
        }
        mask
    }

    #[inline]
    fn has_loose_shard(&self, first_byte: u8) -> bool {
        (self.loose_shard_mask[(first_byte >> 6) as usize] & (1u64 << (first_byte & 63))) != 0
    }

    /// Loads every `*.idx` that has a matching `*.pack`.
    ///
    /// An index without its pack is ignored rather than reported: a half-written repack can leave
    /// one behind, and the objects it describes are still reachable while the repack finishes.
    fn load_packs(pack_dir: &Path) -> FractalResult<Vec<LoadedPack>> {
        let mut names: Vec<String> = Vec::new();
        for entry in fs::read_dir(pack_dir)? {
            let entry = entry?;
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !file_name.ends_with(IDX_SUFFIX) {
                continue;
            }
            let stem = &file_name[..file_name.len() - IDX_SUFFIX.len()];
            if pack_dir.join(format!("{stem}{PACK_SUFFIX}")).is_file() {
                names.push(stem.to_string());
            }
        }
        names.sort();

        let mut packs = Vec::with_capacity(names.len());
        for stem in names {
            let index = PackIndex::load(pack_dir.join(format!("{stem}{IDX_SUFFIX}")))?;
            let pack = PackFile::load(pack_dir.join(format!("{stem}{PACK_SUFFIX}")))?;
            let bitmap_path = pack_dir.join(format!("{stem}{BITMAP_SUFFIX}"));
            let bitmap = if bitmap_path.is_file() {
                PackBitmap::open(&bitmap_path).ok()
            } else {
                None
            };
            packs.push(LoadedPack {
                name: format!("{stem}{PACK_SUFFIX}"),
                index,
                pack,
                bitmap,
            });
        }
        Ok(packs)
    }

    /// Directory this router reads from.
    pub fn objects_dir(&self) -> &Path {
        &self.objects_dir
    }

    /// Number of packs currently open.
    pub fn pack_count(&self) -> usize {
        self.packs.len()
    }

    /// Returns the pack bitmap for the given open pack, if present.
    pub fn pack_bitmap(&self, pack_index: usize) -> Option<&PackBitmap> {
        self.packs
            .get(pack_index)
            .and_then(|pack| pack.bitmap.as_ref())
    }

    /// Total number of objects the loaded indexes list.
    pub fn indexed_object_count(&self) -> usize {
        self.packs
            .iter()
            .map(|pack| pack.index.object_count())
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
            for i in 0..pack.index.object_count() {
                if let Some(oid) = pack.index.oid_at(i) {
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
                if file_str.len() == 38 {
                    let full_hex = format!("{dir_str}{file_str}");
                    if let Ok(oid) = Oid::from_hex(&full_hex) {
                        oids.push(oid);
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
            pack.index.match_prefix(first_byte, &lower, &mut matches);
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
                if file_str.len() == 38 && file_str.starts_with(suffix_prefix) {
                    let full_hex = format!("{}{file_str}", &lower[..2]);
                    if let Ok(oid) = Oid::from_hex(&full_hex) {
                        matches.push(oid);
                    }
                }
            }
        }
        matches.sort();
        matches.dedup();
        Ok(matches)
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
        let resolved = self.resolve_uncached_with_depth(oid, remaining_depth)?;
        let Some(found) = resolved else {
            return Ok(None);
        };
        let payload: Arc<[u8]> = Arc::from(found.payload);
        if let Some(cache) = self.cache.as_ref() {
            cache.insert(
                *oid,
                CachedObject {
                    kind: found.kind,
                    payload: Arc::clone(&payload),
                },
                payload.len(),
            );
        }
        Ok(Some((found.kind, payload)))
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

    /// Resolves `oid` from loose or pack backends, skipping loose `stat` when no loose shard exists.
    fn resolve_uncached_with_depth(
        &self,
        oid: &Oid,
        remaining_depth: usize,
    ) -> FractalResult<Option<PackedObject>> {
        if self.has_loose_shard(oid.as_bytes()[0]) {
            if let Some(found) = self.read_loose(oid)? {
                return Ok(Some(found));
            }
            return self.read_packed_with_depth(oid, remaining_depth);
        }
        if let Some(found) = self.read_packed_with_depth(oid, remaining_depth)? {
            return Ok(Some(found));
        }
        self.read_loose(oid)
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
        if let Some(midx) = self.midx.as_ref() {
            if let Some(location) = midx.lookup(oid) {
                let slot = self
                    .midx_pack_to_slot
                    .get(location.pack_id as usize)
                    .copied()
                    .flatten();
                if let Some(pack) = slot.and_then(|idx| self.packs.get(idx)) {
                    return pack
                        .pack
                        .read_at_with_depth(location.offset, self, remaining_depth)
                        .map(Some);
                }
            }
        }
        for pack in &self.packs {
            if let Some(offset) = pack.index.lookup(oid) {
                return pack
                    .pack
                    .read_at_with_depth(offset, self, remaining_depth)
                    .map(Some);
            }
        }
        Ok(None)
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
}

/// Extracts the bare pack stem from a `.idx` or `.pack` filename.
fn pack_stem(name: &str) -> &str {
    name.strip_suffix(IDX_SUFFIX)
        .or_else(|| name.strip_suffix(PACK_SUFFIX))
        .unwrap_or(name)
}

fn parse_two_hex(hi: u8, lo: u8) -> Option<u8> {
    let hi_nib = match hi {
        b'0'..=b'9' => hi - b'0',
        b'a'..=b'f' => hi - b'a' + 10,
        b'A'..=b'F' => hi - b'A' + 10,
        _ => return None,
    };
    let lo_nib = match lo {
        b'0'..=b'9' => lo - b'0',
        b'a'..=b'f' => lo - b'a' + 10,
        b'A'..=b'F' => lo - b'A' + 10,
        _ => return None,
    };
    Some((hi_nib << 4) | lo_nib)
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

/// Maps a header type name to its kind.
#[cfg(test)]
fn parse_object_kind(name: &str) -> Option<ObjectKind> {
    ObjectKind::from_header_name(name)
}

#[cfg(test)]
mod tests {
    use super::{parse_object_kind, split_object_header, OdbRouter};
    use fg_core::models::{ObjectKind, Oid};
    use std::fs;
    use std::path::PathBuf;

    fn scratch_dir(label: &str) -> PathBuf {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp")
            .join("fg-odb-router");
        let _ = fs::create_dir_all(&base);
        let path = base.join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create scratch");
        path
    }

    #[test]
    fn splits_a_blob_header() {
        let raw = b"blob 5\0hello";
        let (kind, payload) = split_object_header(raw, &Oid::ZERO).expect("split");
        assert_eq!(kind, ObjectKind::Blob);
        assert_eq!(payload, b"hello");
    }

    #[test]
    fn rejects_a_header_without_a_nul() {
        assert!(split_object_header(b"blob 5", &Oid::ZERO).is_err());
    }

    #[test]
    fn rejects_an_unknown_type_name() {
        assert!(split_object_header(b"widget 1\0x", &Oid::ZERO).is_err());
    }

    #[test]
    fn rejects_a_length_that_disagrees_with_the_payload() {
        assert!(split_object_header(b"blob 9\0hello", &Oid::ZERO).is_err());
    }

    #[test]
    fn maps_every_known_type_name() {
        assert_eq!(parse_object_kind("blob"), Some(ObjectKind::Blob));
        assert_eq!(parse_object_kind("tree"), Some(ObjectKind::Tree));
        assert_eq!(parse_object_kind("commit"), Some(ObjectKind::Commit));
        assert_eq!(parse_object_kind("tag"), Some(ObjectKind::Tag));
        assert_eq!(parse_object_kind("BLOB"), None);
    }

    #[test]
    fn an_empty_object_store_reports_no_packs() {
        let dir = scratch_dir("empty");
        let router = OdbRouter::open(&dir).expect("open");
        assert_eq!(router.pack_count(), 0);
        assert_eq!(router.midx_object_count(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_object_reads_as_absence_not_failure() {
        let dir = scratch_dir("absent");
        let router = OdbRouter::open(&dir).expect("open");
        let missing = Oid::from_bytes([0x7f; 20]);
        assert!(matches!(router.read(&missing), Ok(None)));
        assert!(router.read_required(&missing).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_cyclic_ref_delta_across_router() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let dir = scratch_dir("cyclic_ref_delta");
        let pack_dir = dir.join("pack");
        fs::create_dir_all(&pack_dir).expect("create pack dir");

        let cyclic_oid = Oid::from_bytes([0x42; 20]);
        let delta_stream = [0x04u8, 0x04, 0x91, 0x00, 0x04];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&delta_stream).expect("write delta");
        let compressed_delta = encoder.finish().expect("finish zlib");

        let mut pack_bytes = Vec::new();
        pack_bytes.extend_from_slice(b"PACK");
        pack_bytes.extend_from_slice(&2u32.to_be_bytes());
        pack_bytes.extend_from_slice(&1u32.to_be_bytes());
        // Type 7 = REF_DELTA, declared size = delta_stream.len() (5)
        pack_bytes.push((7u8 << 4) | (delta_stream.len() as u8));
        pack_bytes.extend_from_slice(cyclic_oid.as_bytes());
        pack_bytes.extend_from_slice(&compressed_delta);
        pack_bytes.extend_from_slice(&[0u8; 20]);

        let stem = "pack-cyclic-test";
        fs::write(pack_dir.join(format!("{stem}.pack")), &pack_bytes).expect("write pack");
        let idx_file = fs::File::create(pack_dir.join(format!("{stem}.idx"))).expect("create idx");
        crate::backends::idx_writer::IdxWriter::write_idx(
            vec![crate::backends::pack_writer::PackEntryMeta {
                oid: cyclic_oid,
                crc32: 0,
                offset: 12,
            }],
            &Oid::ZERO,
            idx_file,
        )
        .expect("write idx");

        let router = OdbRouter::open(&dir).expect("open router");
        let err = router
            .read(&cyclic_oid)
            .expect_err("self-referential REF_DELTA must fail without stack overflow");
        assert!(matches!(err, fg_core::error::FractalError::CorruptStore(_)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_midx_objects_with_mismatched_pack_order_and_extra_pack() {
        use crate::backends::idx_writer::IdxWriter;
        use crate::backends::pack_writer::PackEntryMeta;
        use fg_core::models::compute_object_oid;
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use sha1::{Digest, Sha1};
        use std::io::Write;

        let dir = scratch_dir("midx_reordered_packs");
        let pack_dir = dir.join("pack");
        fs::create_dir_all(&pack_dir).expect("create pack dir");

        let write_single_blob_pack = |stem: &str, payload: &[u8]| -> (Oid, u64) {
            assert!(payload.len() < 16, "helper assumes small payload");
            let oid = compute_object_oid(ObjectKind::Blob, payload);
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(payload).expect("write zlib");
            let compressed = enc.finish().expect("finish zlib");

            let mut pack_bytes = Vec::new();
            pack_bytes.extend_from_slice(b"PACK");
            pack_bytes.extend_from_slice(&2u32.to_be_bytes());
            pack_bytes.extend_from_slice(&1u32.to_be_bytes());
            pack_bytes.push((3u8 << 4) | (payload.len() as u8));
            pack_bytes.extend_from_slice(&compressed);
            let mut ph = Sha1::new();
            ph.update(&pack_bytes);
            let psum: [u8; 20] = ph.finalize().into();
            pack_bytes.extend_from_slice(&psum);

            let pack_path = pack_dir.join(format!("{stem}.pack"));
            let idx_path = pack_dir.join(format!("{stem}.idx"));
            fs::write(&pack_path, &pack_bytes).expect("write pack");
            let meta = PackEntryMeta {
                oid,
                crc32: 0,
                offset: 12,
            };
            let idx_file = fs::File::create(&idx_path).expect("create idx");
            IdxWriter::write_idx(vec![meta], &Oid::from_bytes(psum), idx_file).expect("write idx");
            (oid, 12)
        };

        // Extra pack sorts BEFORE pack-a and pack-b, shifting every positional slot index.
        let (extra_oid, _) = write_single_blob_pack("pack-0-extra", b"extra blob");
        let (a_oid, a_offset) = write_single_blob_pack("pack-a", b"alpha blob");
        let (b_oid, b_offset) = write_single_blob_pack("pack-b", b"beta blob");

        // Build MIDX with reversed pack order ("pack-b.idx", "pack-a.idx") and a stale unmapped pack.
        let mut pnam = Vec::new();
        pnam.extend_from_slice(b"pack-b.idx\0pack-a.idx\0pack-missing.idx\0");
        while pnam.len() % 4 != 0 {
            pnam.push(0);
        }
        let mut entries = vec![
            (a_oid, 1u32, a_offset),
            (b_oid, 0u32, b_offset),
            // Map extra_oid to unmapped pack_id 2 so router exercises fallback scan on stale MIDX.
            (extra_oid, 2u32, 12),
        ];
        entries.sort_by_key(|(oid, _, _)| *oid);

        let pnam_start = 12 + 5 * 12;
        let oidf_start = pnam_start + pnam.len();
        let oidl_start = oidf_start + 256 * 4;
        let ooff_start = oidl_start + entries.len() * 20;
        let payload_end = ooff_start + entries.len() * 8;

        let mut midx_bytes = Vec::with_capacity(payload_end + 20);
        midx_bytes.extend_from_slice(b"MIDX");
        midx_bytes.push(1);
        midx_bytes.push(1);
        midx_bytes.push(4);
        midx_bytes.push(0);
        midx_bytes.extend_from_slice(&3u32.to_be_bytes());
        for (id, off) in [
            (*b"PNAM", pnam_start as u64),
            (*b"OIDF", oidf_start as u64),
            (*b"OIDL", oidl_start as u64),
            (*b"OOFF", ooff_start as u64),
            ([0u8; 4], payload_end as u64),
        ] {
            midx_bytes.extend_from_slice(&id);
            midx_bytes.extend_from_slice(&off.to_be_bytes());
        }
        midx_bytes.extend_from_slice(&pnam);
        let mut counts = [0u32; 256];
        for (oid, _, _) in &entries {
            counts[oid.as_bytes()[0] as usize] += 1;
        }
        let mut cum = 0u32;
        for c in counts {
            cum += c;
            midx_bytes.extend_from_slice(&cum.to_be_bytes());
        }
        for (oid, _, _) in &entries {
            midx_bytes.extend_from_slice(oid.as_bytes());
        }
        for (_, pack_id, off) in &entries {
            midx_bytes.extend_from_slice(&pack_id.to_be_bytes());
            midx_bytes.extend_from_slice(&(*off as u32).to_be_bytes());
        }
        let mut hasher = Sha1::new();
        hasher.update(&midx_bytes);
        let sum: [u8; 20] = hasher.finalize().into();
        midx_bytes.extend_from_slice(&sum);
        fs::write(pack_dir.join("multi-pack-index"), &midx_bytes).expect("write midx");

        let router = OdbRouter::open(&dir).expect("open router");
        assert_eq!(
            router.read_required(&a_oid).expect("read a").payload,
            b"alpha blob"
        );
        assert_eq!(
            router.read_required(&b_oid).expect("read b").payload,
            b"beta blob"
        );
        assert_eq!(
            router
                .read_required(&extra_oid)
                .expect("read extra")
                .payload,
            b"extra blob"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
