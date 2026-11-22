//! Module: fg-native — Selective Locked Section Patching for TAXC Containers
//! File Path: crates/fg-native/src/document_patch.rs
//! Architecture Role: Implements zero-copy selective section readers and lock-protected atomic
//!   single/multi-section updaters over [`RepoDocument`] containers without decoding or
//!   re-encoding untouched sections.
//! Dependencies & Triggers: Extends `RepoDocument` using `ContainerView`, `ContainerBuilder`,
//!   and `ContainerFileLock`.
//! Responsibilities: Selective section loading (`META`, `HEAD`+`REFS`, `CONF`, `OPLG`, `WKTR`,
//!   `INDX`) and locked atomic read-modify-write patching with raw passthrough.
//! Exit Semantics & Design Rationale: Acquiring `ContainerFileLock` before reading eliminates
//!   lost-update races across concurrent `REFS`, `INDX`, `CONF`, and `WKTR` writers.

use std::path::Path;

use crate::container::{ContainerBuilder, ContainerFileLock, ContainerView};
use crate::document::{decode_or_default, RepoDocument};
use crate::error::NativeResult;
use crate::section_tag::SectionTag;
use crate::sections::conf::ConfSection;
use crate::sections::head::HeadState;
use crate::sections::indx::IndxSection;
use crate::sections::meta::MetaSection;
use crate::sections::oplog::OpLogSection;
use crate::sections::prom::PromSection;
use crate::sections::refs::RefsSection;
use crate::sections::worktree_registry::WktrSection;

/// Selective replacement payload for atomic container rewrites without decoding untouched sections.
#[derive(Debug, Clone, Default)]
pub struct SectionPatch {
    /// Optional replacement for `META`.
    pub meta: Option<MetaSection>,
    /// Optional replacement for `HEAD`.
    pub head: Option<HeadState>,
    /// Optional replacement for `REFS`.
    pub refs: Option<RefsSection>,
    /// Optional replacement for `INDX`.
    pub indx: Option<IndxSection>,
    /// Optional replacement for `CONF`.
    pub conf: Option<ConfSection>,
    /// Optional replacement for `OPLG`.
    pub oplog: Option<OpLogSection>,
    /// Optional replacement for `PROM`.
    pub prom: Option<PromSection>,
    /// Optional replacement for `WKTR`.
    pub wktr: Option<WktrSection>,
}

impl SectionPatch {
    fn encode_overrides(&self) -> NativeResult<Vec<(SectionTag, Vec<u8>)>> {
        let mut overrides = Vec::new();
        if let Some(ref meta) = self.meta {
            overrides.push((SectionTag::Meta, meta.encode()?));
        }
        if let Some(ref head) = self.head {
            overrides.push((SectionTag::Head, head.encode()?));
        }
        if let Some(ref refs) = self.refs {
            overrides.push((SectionTag::Refs, refs.encode()?));
        }
        if let Some(ref indx) = self.indx {
            overrides.push((SectionTag::Indx, indx.encode()?));
        }
        if let Some(ref conf) = self.conf {
            overrides.push((SectionTag::Conf, conf.encode()?));
        }
        if let Some(ref oplog) = self.oplog {
            overrides.push((SectionTag::OpLog, oplog.encode()?));
        }
        if let Some(ref prom) = self.prom {
            overrides.push((SectionTag::Prom, prom.encode()?));
        }
        if let Some(ref wktr) = self.wktr {
            overrides.push((SectionTag::Wktr, wktr.encode()?));
        }
        Ok(overrides)
    }
}

impl RepoDocument {
    /// Reads and decodes only the `META` section from disk.
    ///
    /// # Errors
    ///
    /// Propagates I/O failures, container validation errors, and `META` decode errors.
    pub fn load_meta_section(path: &Path) -> NativeResult<MetaSection> {
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        MetaSection::decode(view.payload(SectionTag::Meta)?)
    }

    /// Reads and decodes only `HEAD` and `REFS` from disk without decoding `INDX` or `OPLG`.
    ///
    /// # Errors
    ///
    /// Propagates I/O failures, container validation errors, and `HEAD`/`REFS` decode errors.
    pub fn load_head_and_refs(path: &Path) -> NativeResult<(HeadState, RefsSection)> {
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        let head = HeadState::decode(view.payload(SectionTag::Head)?)?;
        let refs = decode_or_default(view.payload(SectionTag::Refs), RefsSection::decode)?;
        Ok((head, refs))
    }

    /// Reads and decodes only the `CONF` repository configuration section from disk.
    ///
    /// # Errors
    ///
    /// Propagates I/O failures, container validation errors, and `CONF` decode errors.
    pub fn load_conf_section(path: &Path) -> NativeResult<ConfSection> {
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        decode_or_default(view.payload(SectionTag::Conf), ConfSection::decode)
    }

    /// Reads and decodes only the `OPLG` operation log section from disk.
    ///
    /// # Errors
    ///
    /// Propagates I/O failures, container validation errors, and `OPLG` decode errors.
    pub fn load_oplog_section(path: &Path) -> NativeResult<OpLogSection> {
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        decode_or_default(view.payload(SectionTag::OpLog), OpLogSection::decode)
    }

    /// Reads and decodes only the `WKTR` worktree registry section from disk.
    ///
    /// # Errors
    ///
    /// Propagates I/O failures, container validation errors, and `WKTR` decode errors.
    pub fn load_wktr_section(path: &Path) -> NativeResult<WktrSection> {
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        decode_or_default(view.payload(SectionTag::Wktr), WktrSection::decode)
    }

    /// Reads and decodes only the `INDX` staging index section from disk.
    ///
    /// # Errors
    ///
    /// Propagates I/O failures, container validation errors, and `INDX` decode errors.
    pub fn load_indx_section(path: &Path) -> NativeResult<IndxSection> {
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        decode_or_default(view.payload(SectionTag::Indx), IndxSection::decode)
    }

    /// Atomically replaces only the sections populated in `patch`, passing untouched sections
    /// through verbatim under the container file lock.
    ///
    /// # Errors
    ///
    /// Propagates lock acquisition, I/O, container validation, section encoding, and write errors.
    pub fn apply_section_patch_atomic(path: &Path, patch: &SectionPatch) -> NativeResult<()> {
        let overrides = patch.encode_overrides()?;
        if overrides.is_empty() {
            return Ok(());
        }
        let lock_path = path.with_extension("txc.lock");
        let lock_guard = ContainerFileLock::acquire(&lock_path, 5000)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        republish_with_overrides(path, &view, &overrides, &lock_guard)
    }

    /// Atomically mutates `HEAD` and `REFS` under the container file lock.
    ///
    /// # Errors
    ///
    /// Propagates lock, I/O, container validation, callback, encoding, and atomic write failures.
    pub fn update_head_and_refs_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut HeadState, &mut RefsSection) -> NativeResult<R>,
    {
        let lock_path = path.with_extension("txc.lock");
        let lock_guard = ContainerFileLock::acquire(&lock_path, 5000)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        let mut head = HeadState::decode(view.payload(SectionTag::Head)?)?;
        let mut refs = decode_or_default(view.payload(SectionTag::Refs), RefsSection::decode)?;
        let result = mutate(&mut head, &mut refs)?;
        let overrides = [
            (SectionTag::Head, head.encode()?),
            (SectionTag::Refs, refs.encode()?),
        ];
        republish_with_overrides(path, &view, &overrides, &lock_guard)?;
        Ok(result)
    }

    /// Atomically mutates only `INDX` under the container file lock.
    ///
    /// # Errors
    ///
    /// Propagates lock, I/O, container validation, callback, encoding, and atomic write failures.
    pub fn update_indx_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut IndxSection) -> NativeResult<R>,
    {
        let lock_path = path.with_extension("txc.lock");
        let lock_guard = ContainerFileLock::acquire(&lock_path, 5000)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        let mut indx = decode_or_default(view.payload(SectionTag::Indx), IndxSection::decode)?;
        let result = mutate(&mut indx)?;
        let overrides = [(SectionTag::Indx, indx.encode()?)];
        republish_with_overrides(path, &view, &overrides, &lock_guard)?;
        Ok(result)
    }

    /// Atomically mutates only `CONF` under the container file lock.
    ///
    /// # Errors
    ///
    /// Propagates lock, I/O, container validation, callback, encoding, and atomic write failures.
    pub fn update_conf_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut ConfSection) -> NativeResult<R>,
    {
        let lock_path = path.with_extension("txc.lock");
        let lock_guard = ContainerFileLock::acquire(&lock_path, 5000)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        let mut conf = decode_or_default(view.payload(SectionTag::Conf), ConfSection::decode)?;
        let result = mutate(&mut conf)?;
        let overrides = [(SectionTag::Conf, conf.encode()?)];
        republish_with_overrides(path, &view, &overrides, &lock_guard)?;
        Ok(result)
    }

    /// Atomically mutates only `OPLG` under the container file lock.
    ///
    /// # Errors
    ///
    /// Propagates lock, I/O, container validation, callback, encoding, and atomic write failures.
    pub fn update_oplog_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut OpLogSection) -> NativeResult<R>,
    {
        let lock_path = path.with_extension("txc.lock");
        let lock_guard = ContainerFileLock::acquire(&lock_path, 5000)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        let mut oplog = decode_or_default(view.payload(SectionTag::OpLog), OpLogSection::decode)?;
        let result = mutate(&mut oplog)?;
        let overrides = [(SectionTag::OpLog, oplog.encode()?)];
        republish_with_overrides(path, &view, &overrides, &lock_guard)?;
        Ok(result)
    }

    /// Mutates only the `WKTR` section and atomically republishes the container.
    ///
    /// # Errors
    ///
    /// Propagates lock, I/O, container validation, callback, encoding, and atomic write failures.
    pub fn update_wktr_atomic<F>(path: &Path, mutate: F) -> NativeResult<()>
    where
        F: FnOnce(&mut WktrSection) -> NativeResult<()>,
    {
        let lock_path = path.with_extension("txc.lock");
        let lock_guard = ContainerFileLock::acquire(&lock_path, 5000)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        let mut wktr = decode_or_default(view.payload(SectionTag::Wktr), WktrSection::decode)?;
        mutate(&mut wktr)?;
        let overrides = [(SectionTag::Wktr, wktr.encode()?)];
        republish_with_overrides(path, &view, &overrides, &lock_guard)
    }
}

/// Rebuilds and atomically publishes a container using `overrides` while copying untouched
/// raw section payloads verbatim from `view`.
fn republish_with_overrides(
    path: &Path,
    view: &ContainerView<'_>,
    overrides: &[(SectionTag, Vec<u8>)],
    lock_guard: &ContainerFileLock,
) -> NativeResult<()> {
    let mut builder = ContainerBuilder::new().with_flags(view.header().flags);
    for entry in view.entries() {
        if overrides.iter().any(|(tag, _)| *tag == entry.tag) {
            continue;
        }
        let raw = view.raw_payload(entry.tag)?;
        builder.add_section(entry.tag, raw.to_vec())?;
    }
    for (tag, payload) in overrides {
        builder.add_section(*tag, payload.clone())?;
    }
    builder.write_atomic_with_lock(path, lock_guard)
}
