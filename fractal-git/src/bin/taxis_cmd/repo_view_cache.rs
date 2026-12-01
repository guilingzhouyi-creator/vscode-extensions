//! Module: taxis_cmd::repo_view_cache — Session-Cached TAXC Container Snapshot
//! File Path: src/bin/taxis_cmd/repo_view_cache.rs
//! Architecture Role: Reads `repo.txc` at most once per `RepoView` instance, lazily decoding
//!   requested TAXC sections (`HEAD`, `REFS`, `CONF`, `INDX`, `WKTR`) via `OnceLock`.
//! Dependencies & Triggers: Owned by `taxis_cmd::repo_view::RepoView`.
//! Responsibilities: Single-read container caching and in-memory native ref/symref resolution.
//! Exit Semantics & Design Rationale: Maps corrupt container errors to `FractalError::CorruptStore`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{Oid, RepoMode};
use fg_index::config::ConfigKey;
use fg_native::{
    ConfSection, ContainerReader, FlatIndxView, HeadState as NativeHeadState, IndxSection,
    MetaSection, NativeError, RefsSection, SectionTag, WktrSection,
};
use fg_topology::HeadState;

use super::config::RepoConfig;
use super::native_index::{map_native_err, StagingIndex};

const MAX_NATIVE_SYMREF_DEPTH: usize = 8;
static EMPTY_INDX_BYTES: [u8; 4] = [0; 4];

struct SectionCache {
    mtime: Option<(u64, u32)>,
    meta: OnceLock<Result<MetaSection, String>>,
    head_and_refs: OnceLock<Result<(NativeHeadState, RefsSection), String>>,
    conf: OnceLock<Result<ConfSection, String>>,
    indx_raw: OnceLock<Result<Vec<u8>, String>>,
    indx: OnceLock<Result<StagingIndex, String>>,
    wktr: OnceLock<Result<WktrSection, String>>,
}

/// Session-level selective seek-and-read cache over `<common_dir>/repo.txc` reading only accessed sections.
pub(super) struct CachedTaxcState {
    git_dir: PathBuf,
    container_path: PathBuf,
    reader_init: OnceLock<Result<Option<()>, (bool, String)>>,
    reader: Mutex<Option<ContainerReader>>,
    sections: OnceLock<SectionCache>,
    linked_index_bytes: OnceLock<Result<Option<Vec<u8>>, String>>,
}

fn file_mtime_nanos(path: &Path) -> Option<(u64, u32)> {
    std::fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
}

fn read_linked_head_state(git_dir: &Path) -> FractalResult<Option<NativeHeadState>> {
    let raw = match std::fs::read_to_string(git_dir.join("HEAD")) {
        Ok(body) => body,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(FractalError::Io(err)),
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Some(rest) = trimmed.strip_prefix("ref:") {
        return Ok(Some(NativeHeadState::Symbolic {
            target: rest.trim().to_owned(),
        }));
    }
    Ok(Some(NativeHeadState::Detached {
        oid: Oid::from_hex(trimmed)?,
    }))
}

impl CachedTaxcState {
    pub(super) fn new(git_dir: &Path) -> Self {
        let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
        Self {
            git_dir: git_dir.to_path_buf(),
            container_path: fg_native::container_path(&common_dir),
            reader_init: OnceLock::new(),
            reader: Mutex::new(None),
            sections: OnceLock::new(),
            linked_index_bytes: OnceLock::new(),
        }
    }

    pub(super) fn has_container(&self) -> bool {
        self.sections().is_ok_and(|opt| opt.is_some())
    }

    pub(super) fn timestamp_nanos(&self) -> Option<(u64, u32)> {
        if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            return file_mtime_nanos(&self.git_dir.join("index.txi"));
        }
        self.sections().ok().flatten().and_then(|s| s.mtime)
    }

    pub(super) fn head_state(&self) -> FractalResult<Option<HeadState>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        let (_, refs) = sections.head_and_refs(self)?;
        if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            let Some(linked_head) = read_linked_head_state(&self.git_dir)? else {
                return Ok(None);
            };
            return Ok(Some(match linked_head {
                NativeHeadState::Detached { oid } => HeadState::Detached(oid),
                NativeHeadState::Symbolic { target } => HeadState::Symbolic {
                    target: refs.get(&target).map(|rec| rec.oid),
                    name: target,
                },
            }));
        }
        let (head, _) = sections.head_and_refs(self)?;
        Ok(Some(match head {
            NativeHeadState::Detached { oid } => HeadState::Detached(*oid),
            NativeHeadState::Symbolic { target } => HeadState::Symbolic {
                target: refs.get(target).map(|rec| rec.oid),
                name: target.clone(),
            },
        }))
    }

    pub(super) fn head_symbolic_ref(&self) -> FractalResult<Option<String>> {
        if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            return Ok(read_linked_head_state(&self.git_dir)?
                .and_then(|head| head.symbolic_target().map(str::to_owned)));
        }
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        let (head, _) = sections.head_and_refs(self)?;
        Ok(head.symbolic_target().map(str::to_owned))
    }

    pub(super) fn list_all_refs(&self) -> FractalResult<Option<Vec<(String, Oid)>>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        let (_, refs) = sections.head_and_refs(self)?;
        let conf = sections.conf(self)?;
        let mut table: BTreeMap<String, Oid> = refs
            .records()
            .iter()
            .filter(|rec| rec.name.starts_with("refs/"))
            .map(|rec| (rec.name.clone(), rec.oid))
            .collect();
        for sym_name in refs.symrefs().keys() {
            if sym_name.starts_with("refs/") {
                if let Some(oid) = resolve_in_tables(sym_name, refs, conf, 0)? {
                    table.insert(sym_name.clone(), oid);
                }
            }
        }
        for entry in conf.entries() {
            let Some(ref sym_name) = entry.subsection else {
                continue;
            };
            if entry.section == "symref"
                && entry.name == "target"
                && sym_name.starts_with("refs/")
                && refs.get_symbolic(sym_name).is_none()
            {
                if let Some(oid) = resolve_in_tables(sym_name, refs, conf, 0)? {
                    table.insert(sym_name.clone(), oid);
                }
            }
        }
        Ok(Some(table.into_iter().collect()))
    }

    pub(super) fn resolve_ref(&self, ref_name: &str) -> FractalResult<Option<Option<Oid>>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        let (head, refs) = sections.head_and_refs(self)?;
        if ref_name == "HEAD" {
            if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
                return Ok(Some(match read_linked_head_state(&self.git_dir)? {
                    Some(NativeHeadState::Detached { oid }) => Some(oid),
                    Some(NativeHeadState::Symbolic { target }) => {
                        refs.get(&target).map(|rec| rec.oid)
                    }
                    None => None,
                }));
            }
            return Ok(Some(match head {
                NativeHeadState::Detached { oid } => Some(*oid),
                NativeHeadState::Symbolic { target } => refs.get(target).map(|rec| rec.oid),
            }));
        }
        if let Some(rec) = refs.get(ref_name) {
            return Ok(Some(Some(rec.oid)));
        }
        let conf = sections.conf(self)?;
        Ok(Some(resolve_in_tables(ref_name, refs, conf, 0)?))
    }

    pub(super) fn load_config(&self, git_dir: &Path) -> RepoConfig {
        let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
        let Ok(Some(sections)) = self.sections() else {
            return RepoConfig::load(&common_dir);
        };
        let mut cfg = RepoConfig::load_global_only(&common_dir);
        if let Ok(conf) = sections.conf(self) {
            for entry in conf.entries() {
                if entry.section == "symref"
                    || entry.section == super::container_transaction::OPHEAD_CONF_SECTION
                {
                    continue;
                }
                if let Ok(key) =
                    ConfigKey::new(&entry.section, entry.subsection.as_deref(), &entry.name)
                {
                    cfg.apply_entry(&key, Some(&entry.value));
                }
            }
        }
        cfg
    }

    pub(super) fn load_index(&self) -> FractalResult<Option<StagingIndex>> {
        if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            return StagingIndex::load(&self.git_dir);
        }
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        sections.indx(self).map(|idx| Some(idx.clone()))
    }

    pub(super) fn common_index(&self) -> FractalResult<Option<&StagingIndex>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        sections.indx(self).map(Some)
    }

    pub(super) fn conf(&self) -> FractalResult<Option<&ConfSection>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        sections.conf(self).map(Some)
    }

    pub(super) fn flat_indx(&self) -> FractalResult<Option<FlatIndxView<'_>>> {
        if !self.has_container() {
            return Ok(None);
        }
        if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            let cached = self.linked_index_bytes.get_or_init(|| {
                let index_path = self.git_dir.join("index.txi");
                match std::fs::read(&index_path) {
                    Ok(raw) => Ok(Some(raw)),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(err) => Err(err.to_string()),
                }
            });
            return match cached {
                Ok(Some(raw)) => FlatIndxView::parse(raw).map_err(map_native_err).map(Some),
                Ok(None) => FlatIndxView::parse(&EMPTY_INDX_BYTES)
                    .map_err(map_native_err)
                    .map(Some),
                Err(msg) => Err(FractalError::Io(std::io::Error::other(msg.clone()))),
            };
        }
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        let raw = sections.indx_raw(self)?;
        let slice = if raw.is_empty() {
            &EMPTY_INDX_BYTES
        } else {
            raw.as_slice()
        };
        FlatIndxView::parse(slice).map_err(map_native_err).map(Some)
    }

    pub(super) fn repo_mode(&self) -> FractalResult<Option<RepoMode>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        sections.meta(self).map(|meta| Some(meta.repo_mode))
    }

    pub(super) fn wktr_section(&self) -> FractalResult<Option<&WktrSection>> {
        let Some(sections) = self.sections()? else {
            return Ok(None);
        };
        sections.wktr(self).map(Some)
    }

    fn sections(&self) -> FractalResult<Option<&SectionCache>> {
        let init = self.reader_init.get_or_init(|| {
            match ContainerReader::open_fast(&self.container_path) {
                Ok(reader) => {
                    let mtime = reader.file_mtime_nanos();
                    if let Ok(mut guard) = self.reader.lock() {
                        *guard = Some(reader);
                    }
                    let _ = self.sections.set(SectionCache {
                        mtime,
                        meta: OnceLock::new(),
                        head_and_refs: OnceLock::new(),
                        conf: OnceLock::new(),
                        indx_raw: OnceLock::new(),
                        indx: OnceLock::new(),
                        wktr: OnceLock::new(),
                    });
                    Ok(Some(()))
                }
                Err(NativeError::Io(io_err)) if io_err.kind() == std::io::ErrorKind::NotFound => {
                    Ok(None)
                }
                Err(NativeError::Io(io_err)) => Err((true, io_err.to_string())),
                Err(native_err) => Err((false, native_err.to_string())),
            }
        });
        match init {
            Ok(Some(())) => Ok(self.sections.get()),
            Ok(None) => Ok(None),
            Err((true, msg)) => Err(FractalError::Io(std::io::Error::other(msg.clone()))),
            Err((false, msg)) => Err(FractalError::CorruptStore(msg.clone())),
        }
    }

    fn read_from_container<T>(
        &self,
        op: impl FnOnce(&mut ContainerReader) -> Result<T, NativeError>,
    ) -> Result<T, String> {
        let mut guard = self
            .reader
            .lock()
            .map_err(|_| String::from("container reader mutex poisoned"))?;
        let reader = guard
            .as_mut()
            .ok_or_else(|| String::from("container reader is not open"))?;
        op(reader).map_err(|err| err.to_string())
    }
}

impl SectionCache {
    fn decode_cached<'a, T>(
        &self,
        slot: &'a OnceLock<Result<T, String>>,
        owner: &CachedTaxcState,
        build: impl FnOnce(&mut ContainerReader) -> Result<T, NativeError>,
    ) -> FractalResult<&'a T> {
        let decoded = slot.get_or_init(|| owner.read_from_container(build));
        decoded
            .as_ref()
            .map_err(|msg| FractalError::CorruptStore(msg.clone()))
    }

    fn meta(&self, owner: &CachedTaxcState) -> FractalResult<&MetaSection> {
        self.decode_cached(&self.meta, owner, |reader| {
            let payload = reader.read_section(SectionTag::Meta)?;
            MetaSection::decode(&payload)
        })
    }

    fn head_and_refs(
        &self,
        owner: &CachedTaxcState,
    ) -> FractalResult<&(NativeHeadState, RefsSection)> {
        self.decode_cached(&self.head_and_refs, owner, |reader| {
            let head = NativeHeadState::decode(&reader.read_section(SectionTag::Head)?)?;
            let refs = decode_opt_section(reader, SectionTag::Refs, RefsSection::decode)?;
            Ok((head, refs))
        })
    }

    fn conf(&self, owner: &CachedTaxcState) -> FractalResult<&ConfSection> {
        self.decode_cached(&self.conf, owner, |reader| {
            decode_opt_section(reader, SectionTag::Conf, ConfSection::decode)
        })
    }

    fn indx_raw(&self, owner: &CachedTaxcState) -> FractalResult<&Vec<u8>> {
        self.decode_cached(&self.indx_raw, owner, |reader| {
            Ok(reader
                .read_optional_section(SectionTag::Indx)?
                .unwrap_or_default())
        })
    }

    fn indx(&self, owner: &CachedTaxcState) -> FractalResult<&StagingIndex> {
        let raw = self.indx_raw(owner)?;
        let decoded = self.indx.get_or_init(|| {
            let sec = if raw.is_empty() {
                IndxSection::default()
            } else {
                IndxSection::decode(raw).map_err(|err| err.to_string())?
            };
            Ok(StagingIndex::from_native_section_owned(sec))
        });
        decoded
            .as_ref()
            .map_err(|msg| FractalError::CorruptStore(msg.clone()))
    }

    fn wktr(&self, owner: &CachedTaxcState) -> FractalResult<&WktrSection> {
        self.decode_cached(&self.wktr, owner, |reader| {
            decode_opt_section(reader, SectionTag::Wktr, WktrSection::decode)
        })
    }
}

fn decode_opt_section<T: Default>(
    reader: &mut ContainerReader,
    tag: SectionTag,
    decode: fn(&[u8]) -> Result<T, NativeError>,
) -> Result<T, NativeError> {
    match reader.read_optional_section(tag)? {
        Some(bytes) => decode(&bytes),
        None => Ok(T::default()),
    }
}

fn resolve_in_tables(
    ref_name: &str,
    refs: &RefsSection,
    conf: &ConfSection,
    depth: usize,
) -> FractalResult<Option<Oid>> {
    if depth > MAX_NATIVE_SYMREF_DEPTH {
        return Err(FractalError::CorruptStore(format!(
            "symbolic reference chain exceeds {MAX_NATIVE_SYMREF_DEPTH} hops at '{ref_name}'"
        )));
    }
    if let Some(rec) = refs.get(ref_name) {
        return Ok(Some(rec.oid));
    }
    if let Some(next_target) = refs
        .get_symbolic(ref_name)
        .or_else(|| conf.get("symref", Some(ref_name), "target"))
    {
        return resolve_in_tables(next_target, refs, conf, depth + 1);
    }
    Ok(None)
}
