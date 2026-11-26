//! Module: taxis_cmd::repo_view_cache — Session-Cached TAXC Container Snapshot
//! File Path: src/bin/taxis_cmd/repo_view_cache.rs
//! Architecture Role: Reads `repo.txc` at most once per `RepoView` instance, lazily decoding
//!   requested TAXC sections (`HEAD`, `REFS`, `CONF`, `INDX`, `WKTR`) via `OnceLock`.
//! Dependencies & Triggers: Owned by `taxis_cmd::repo_view::RepoView`.
//! Responsibilities: Single-read container caching and in-memory native ref/symref resolution.
//! Exit Semantics & Design Rationale: Maps corrupt container errors to `FractalError::CorruptStore`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_index::config::ConfigKey;
use fg_native::{
    ConfSection, ContainerView, FlatIndxView, HeadState as NativeHeadState, IndxSection,
    NativeError, RefsSection, SectionTag, WktrSection,
};
use fg_topology::HeadState;

use super::config::RepoConfig;
use super::native_index::{map_native_err, StagingIndex};

const MAX_NATIVE_SYMREF_DEPTH: usize = 8;
static EMPTY_INDX_BYTES: [u8; 4] = [0; 4];

struct ContainerBlob {
    bytes: Vec<u8>,
    mtime: Option<(u64, u32)>,
    head_and_refs: OnceLock<Result<(NativeHeadState, RefsSection), String>>,
    conf: OnceLock<Result<ConfSection, String>>,
    indx: OnceLock<Result<StagingIndex, String>>,
    wktr: OnceLock<Result<WktrSection, String>>,
}

/// Session-level lazy cache over `<common_dir>/repo.txc` eliminating repeated disk reads per CLI call.
pub(super) struct CachedTaxcState {
    git_dir: PathBuf,
    container_path: PathBuf,
    blob: OnceLock<Result<Option<ContainerBlob>, (bool, String)>>,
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
            blob: OnceLock::new(),
            linked_index_bytes: OnceLock::new(),
        }
    }

    pub(super) fn has_container(&self) -> bool {
        self.load_blob().is_ok_and(|opt| opt.is_some())
    }

    pub(super) fn timestamp_nanos(&self) -> Option<(u64, u32)> {
        if super::repo_view_locate::is_linked_worktree(&self.git_dir) {
            return file_mtime_nanos(&self.git_dir.join("index.txi"));
        }
        self.load_blob().ok().flatten().and_then(|b| b.mtime)
    }

    pub(super) fn head_state(&self) -> FractalResult<Option<HeadState>> {
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        let (_, refs) = blob.head_and_refs()?;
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
        let (head, _) = blob.head_and_refs()?;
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
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        let (head, _) = blob.head_and_refs()?;
        Ok(head.symbolic_target().map(str::to_owned))
    }

    pub(super) fn list_all_refs(&self) -> FractalResult<Option<Vec<(String, Oid)>>> {
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        let (_, refs) = blob.head_and_refs()?;
        let conf = blob.conf()?;
        let mut table: BTreeMap<String, Oid> = refs
            .records()
            .iter()
            .filter(|rec| rec.name.starts_with("refs/"))
            .map(|rec| (rec.name.clone(), rec.oid))
            .collect();
        for entry in conf.entries() {
            let Some(ref sym_name) = entry.subsection else {
                continue;
            };
            if entry.section == "symref" && entry.name == "target" && sym_name.starts_with("refs/")
            {
                if let Some(oid) = resolve_in_tables(sym_name, refs, conf, 0)? {
                    table.insert(sym_name.clone(), oid);
                }
            }
        }
        Ok(Some(table.into_iter().collect()))
    }

    pub(super) fn resolve_ref(&self, ref_name: &str) -> FractalResult<Option<Option<Oid>>> {
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        let (head, refs) = blob.head_and_refs()?;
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
        let conf = blob.conf()?;
        Ok(Some(resolve_in_tables(ref_name, refs, conf, 0)?))
    }

    pub(super) fn load_config(&self, git_dir: &Path) -> RepoConfig {
        let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
        let Ok(Some(blob)) = self.load_blob() else {
            return RepoConfig::load(&common_dir);
        };
        let mut cfg = RepoConfig::load_global_only(&common_dir);
        if let Ok(conf) = blob.conf() {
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
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        blob.indx().map(|idx| Some(idx.clone()))
    }

    pub(super) fn common_index(&self) -> FractalResult<Option<&StagingIndex>> {
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        blob.indx().map(Some)
    }

    pub(super) fn conf(&self) -> FractalResult<Option<&ConfSection>> {
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        blob.conf().map(Some)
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
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        let container = ContainerView::parse(&blob.bytes).map_err(map_native_err)?;
        let indx_bytes = match container.payload(SectionTag::Indx) {
            Ok(payload) => payload,
            Err(NativeError::MissingSection { .. }) => &EMPTY_INDX_BYTES,
            Err(other) => return Err(map_native_err(other)),
        };
        FlatIndxView::parse(indx_bytes)
            .map_err(map_native_err)
            .map(Some)
    }

    pub(super) fn wktr_section(&self) -> FractalResult<Option<&WktrSection>> {
        let Some(blob) = self.load_blob()? else {
            return Ok(None);
        };
        blob.wktr().map(Some)
    }

    fn load_blob(&self) -> FractalResult<Option<&ContainerBlob>> {
        let cached = self.blob.get_or_init(|| {
            if !self.container_path.is_file() {
                return Ok(None);
            }
            let mut file = File::open(&self.container_path).map_err(|e| (true, e.to_string()))?;
            let mtime = file
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| (d.as_secs(), d.subsec_nanos()));
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|e| (true, e.to_string()))?;
            Ok(Some(ContainerBlob {
                bytes,
                mtime,
                head_and_refs: OnceLock::new(),
                conf: OnceLock::new(),
                indx: OnceLock::new(),
                wktr: OnceLock::new(),
            }))
        });
        match cached {
            Ok(opt) => Ok(opt.as_ref()),
            Err((true, msg)) => Err(FractalError::Io(std::io::Error::other(msg.clone()))),
            Err((false, msg)) => Err(FractalError::CorruptStore(msg.clone())),
        }
    }
}

impl ContainerBlob {
    fn decode_cached<'a, T>(
        &self,
        slot: &'a OnceLock<Result<T, String>>,
        build: impl FnOnce(&ContainerView<'_>) -> Result<T, NativeError>,
    ) -> FractalResult<&'a T> {
        let decoded = slot.get_or_init(|| {
            let view = ContainerView::parse(&self.bytes).map_err(|e| e.to_string())?;
            build(&view).map_err(|e| e.to_string())
        });
        decoded
            .as_ref()
            .map_err(|msg| FractalError::CorruptStore(msg.clone()))
    }

    fn head_and_refs(&self) -> FractalResult<&(NativeHeadState, RefsSection)> {
        self.decode_cached(&self.head_and_refs, |view| {
            let head = NativeHeadState::decode(view.payload(SectionTag::Head)?)?;
            let refs = decode_opt_section(view.payload(SectionTag::Refs), RefsSection::decode)?;
            Ok((head, refs))
        })
    }

    fn conf(&self) -> FractalResult<&ConfSection> {
        self.decode_cached(&self.conf, |view| {
            decode_opt_section(view.payload(SectionTag::Conf), ConfSection::decode)
        })
    }

    fn indx(&self) -> FractalResult<&StagingIndex> {
        self.decode_cached(&self.indx, |view| {
            let sec = decode_opt_section(view.payload(SectionTag::Indx), IndxSection::decode)?;
            Ok(StagingIndex::from_native_section_owned(sec))
        })
    }

    fn wktr(&self) -> FractalResult<&WktrSection> {
        self.decode_cached(&self.wktr, |view| {
            decode_opt_section(view.payload(SectionTag::Wktr), WktrSection::decode)
        })
    }
}

fn decode_opt_section<T: Default>(
    payload: Result<&[u8], NativeError>,
    decode: fn(&[u8]) -> Result<T, NativeError>,
) -> Result<T, NativeError> {
    match payload {
        Ok(bytes) => decode(bytes),
        Err(NativeError::MissingSection { .. }) => Ok(T::default()),
        Err(other) => Err(other),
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
    if let Some(next_target) = conf.get("symref", Some(ref_name), "target") {
        return resolve_in_tables(next_target, refs, conf, depth + 1);
    }
    Ok(None)
}
