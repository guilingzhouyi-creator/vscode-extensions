//! Module: fg-native — Lazy-Loading Single-Lock Container Transaction
//! File Path: crates/fg-native/src/section_transaction.rs
//! Architecture Role: Implements [`MutationOutcome`] and [`SectionTxn`] for single-lock
//!   selective section mutations with zero disk write on unchanged/error outcomes.

use crate::container::ContainerView;
use crate::delta_log::DeltaOverlayState;
use crate::document::decode_or_default;
use crate::error::{NativeError, NativeResult};
use crate::section_tag::SectionTag;
use crate::sections::conf::ConfSection;
use crate::sections::head::HeadState;
use crate::sections::indx::IndxSection;
use crate::sections::meta::MetaSection;
use crate::sections::oplog::OpLogSection;
use crate::sections::prom::PromSection;
use crate::sections::refs::RefsSection;
use crate::sections::workflow::WkflSection;
use crate::sections::worktree_registry::WktrSection;

/// Control-flow verdict returned by a [`crate::RepoDocument::mutate_sections_atomic`] closure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutationOutcome<R> {
    /// Persist any sections marked dirty during the transaction and return `R`.
    Commit(R),
    /// Abort without writing to disk (zero disk write) and return `R`.
    Unchanged(R),
}

struct SectionSlot<T> {
    value: Option<T>,
    dirty: bool,
}

impl<T> Default for SectionSlot<T> {
    fn default() -> Self {
        Self {
            value: None,
            dirty: false,
        }
    }
}

impl<T> SectionSlot<T> {
    fn get_with<F>(&mut self, tag: SectionTag, loader: F) -> NativeResult<&T>
    where
        F: FnOnce() -> NativeResult<T>,
    {
        if self.value.is_none() {
            self.value = Some(loader()?);
        }
        self.value
            .as_ref()
            .ok_or(NativeError::MissingSection { tag: tag.as_str() })
    }

    fn get_mut_with<F>(&mut self, tag: SectionTag, loader: F) -> NativeResult<&mut T>
    where
        F: FnOnce() -> NativeResult<T>,
    {
        if self.value.is_none() {
            self.value = Some(loader()?);
        }
        self.dirty = true;
        self.value
            .as_mut()
            .ok_or(NativeError::MissingSection { tag: tag.as_str() })
    }

    fn encode_if_dirty<F>(
        &self,
        tag: SectionTag,
        encoder: F,
        out: &mut Vec<(SectionTag, Vec<u8>)>,
    ) -> NativeResult<()>
    where
        F: FnOnce(&T) -> NativeResult<Vec<u8>>,
    {
        if self.dirty {
            if let Some(ref inner) = self.value {
                out.push((tag, encoder(inner)?));
            }
        }
        Ok(())
    }
}

fn resolve_tag_payload<'a>(
    view: &'a ContainerView<'a>,
    overlays: &'a DeltaOverlayState,
    tag: SectionTag,
) -> NativeResult<&'a [u8]> {
    if let Some(overlay) = overlays.section_payload(tag) {
        return Ok(overlay);
    }
    view.payload(tag)
}

impl<T: Default> SectionSlot<T> {
    fn load_opt(
        &mut self,
        payload: NativeResult<&[u8]>,
        tag: SectionTag,
        decode: fn(&[u8]) -> NativeResult<T>,
    ) -> NativeResult<&T> {
        self.get_with(tag, || decode_or_default(payload, decode))
    }

    fn load_opt_mut(
        &mut self,
        payload: NativeResult<&[u8]>,
        tag: SectionTag,
        decode: fn(&[u8]) -> NativeResult<T>,
    ) -> NativeResult<&mut T> {
        self.get_mut_with(tag, || decode_or_default(payload, decode))
    }
}

/// Lazy-loading, dirty-tracked single-lock transaction handle over a [`ContainerView`] and optional `.txd` overlay.
pub struct SectionTxn<'a> {
    view: &'a ContainerView<'a>,
    overlays: DeltaOverlayState,
    meta: Option<MetaSection>,
    head: SectionSlot<HeadState>,
    refs: SectionSlot<RefsSection>,
    indx: SectionSlot<IndxSection>,
    conf: SectionSlot<ConfSection>,
    oplog: SectionSlot<OpLogSection>,
    prom: SectionSlot<PromSection>,
    wktr: SectionSlot<WktrSection>,
    wkfl: SectionSlot<WkflSection>,
}

impl<'a> SectionTxn<'a> {
    pub(crate) fn with_overlays(view: &'a ContainerView<'a>, overlays: DeltaOverlayState) -> Self {
        Self {
            view,
            overlays,
            meta: None,
            head: SectionSlot::default(),
            refs: SectionSlot::default(),
            indx: SectionSlot::default(),
            conf: SectionSlot::default(),
            oplog: SectionSlot::default(),
            prom: SectionSlot::default(),
            wktr: SectionSlot::default(),
            wkfl: SectionSlot::default(),
        }
    }

    pub(crate) fn into_overlays(self) -> DeltaOverlayState {
        self.overlays
    }

    /// Reports whether any section has been marked dirty through a mutable accessor.
    pub fn has_dirty_sections(&self) -> bool {
        self.head.dirty
            || self.refs.dirty
            || self.indx.dirty
            || self.conf.dirty
            || self.oplog.dirty
            || self.prom.dirty
            || self.wktr.dirty
            || self.wkfl.dirty
    }

    /// Lazily reads `META` without marking it dirty.
    pub fn meta(&mut self) -> NativeResult<&MetaSection> {
        if self.meta.is_none() {
            self.meta = Some(MetaSection::decode(self.view.payload(SectionTag::Meta)?)?);
        }
        self.meta
            .as_ref()
            .ok_or(NativeError::MissingSection { tag: "META" })
    }

    /// Lazily reads `HEAD` without marking it dirty.
    pub fn head(&mut self) -> NativeResult<&HeadState> {
        if self.head.value.is_none() {
            let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Head)?;
            self.head.value = Some(HeadState::decode(payload)?);
        }
        self.head
            .value
            .as_ref()
            .ok_or(NativeError::MissingSection { tag: "HEAD" })
    }

    /// Lazily reads `REFS` without marking it dirty.
    pub fn refs(&mut self) -> NativeResult<&RefsSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Refs);
        self.refs
            .load_opt(payload, SectionTag::Refs, RefsSection::decode)
    }

    /// Lazily reads `INDX` without marking it dirty.
    pub fn indx(&mut self) -> NativeResult<&IndxSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Indx);
        self.indx
            .load_opt(payload, SectionTag::Indx, IndxSection::decode)
    }

    /// Lazily reads `CONF` without marking it dirty.
    pub fn conf(&mut self) -> NativeResult<&ConfSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Conf);
        self.conf
            .load_opt(payload, SectionTag::Conf, ConfSection::decode)
    }

    /// Lazily reads `OPLG` without marking it dirty, relying on TAXC section CRC32C.
    pub fn oplog(&mut self) -> NativeResult<&OpLogSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::OpLog);
        self.oplog
            .load_opt(payload, SectionTag::OpLog, OpLogSection::decode_fast)
    }

    /// Lazily reads `PROM` without marking it dirty.
    pub fn prom(&mut self) -> NativeResult<&PromSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Prom);
        self.prom
            .load_opt(payload, SectionTag::Prom, PromSection::decode)
    }

    /// Lazily reads `WKTR` without marking it dirty.
    pub fn wktr(&mut self) -> NativeResult<&WktrSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Wktr);
        self.wktr
            .load_opt(payload, SectionTag::Wktr, WktrSection::decode)
    }

    /// Lazily reads `WKFL` without marking it dirty.
    pub fn wkfl(&mut self) -> NativeResult<&WkflSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Wkfl);
        self.wkfl
            .load_opt(payload, SectionTag::Wkfl, WkflSection::decode)
    }

    /// Lazily loads `HEAD` and marks it dirty for publication on commit.
    pub fn head_mut(&mut self) -> NativeResult<&mut HeadState> {
        if self.head.value.is_none() {
            let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Head)?;
            self.head.value = Some(HeadState::decode(payload)?);
        }
        self.head.dirty = true;
        self.head
            .value
            .as_mut()
            .ok_or(NativeError::MissingSection { tag: "HEAD" })
    }

    /// Lazily loads `REFS` and marks it dirty for publication on commit.
    pub fn refs_mut(&mut self) -> NativeResult<&mut RefsSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Refs);
        self.refs
            .load_opt_mut(payload, SectionTag::Refs, RefsSection::decode)
    }

    /// Lazily loads `HEAD` and `REFS` simultaneously, marking both dirty.
    pub fn head_and_refs_mut(&mut self) -> NativeResult<(&mut HeadState, &mut RefsSection)> {
        if self.head.value.is_none() {
            let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Head)?;
            self.head.value = Some(HeadState::decode(payload)?);
        }
        self.head.dirty = true;
        let refs_payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Refs);
        let refs = self
            .refs
            .load_opt_mut(refs_payload, SectionTag::Refs, RefsSection::decode)?;
        let head = self
            .head
            .value
            .as_mut()
            .ok_or(NativeError::MissingSection { tag: "HEAD" })?;
        Ok((head, refs))
    }

    /// Lazily loads `INDX` and marks it dirty for publication on commit.
    pub fn indx_mut(&mut self) -> NativeResult<&mut IndxSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Indx);
        self.indx
            .load_opt_mut(payload, SectionTag::Indx, IndxSection::decode)
    }

    /// Replaces `INDX` wholesale without decoding prior container `INDX` bytes.
    pub fn replace_indx(&mut self, indx: IndxSection) {
        self.indx.value = Some(indx);
        self.indx.dirty = true;
    }

    /// Lazily loads `CONF` and marks it dirty for publication on commit.
    pub fn conf_mut(&mut self) -> NativeResult<&mut ConfSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Conf);
        self.conf
            .load_opt_mut(payload, SectionTag::Conf, ConfSection::decode)
    }

    /// Lazily loads `OPLG` and marks it dirty for publication on commit, relying on TAXC section CRC32C.
    pub fn oplog_mut(&mut self) -> NativeResult<&mut OpLogSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::OpLog);
        self.oplog
            .load_opt_mut(payload, SectionTag::OpLog, OpLogSection::decode_fast)
    }

    /// Lazily loads `PROM` and marks it dirty for publication on commit.
    pub fn prom_mut(&mut self) -> NativeResult<&mut PromSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Prom);
        self.prom
            .load_opt_mut(payload, SectionTag::Prom, PromSection::decode)
    }

    /// Lazily loads `WKTR` and marks it dirty for publication on commit.
    pub fn wktr_mut(&mut self) -> NativeResult<&mut WktrSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Wktr);
        self.wktr
            .load_opt_mut(payload, SectionTag::Wktr, WktrSection::decode)
    }

    /// Lazily loads `WKFL` and marks it dirty for publication on commit.
    pub fn wkfl_mut(&mut self) -> NativeResult<&mut WkflSection> {
        let payload = resolve_tag_payload(self.view, &self.overlays, SectionTag::Wkfl);
        self.wkfl
            .load_opt_mut(payload, SectionTag::Wkfl, WkflSection::decode)
    }

    pub(crate) fn encode_dirty_overrides(&self) -> NativeResult<Vec<(SectionTag, Vec<u8>)>> {
        let mut overrides = Vec::new();
        self.head
            .encode_if_dirty(SectionTag::Head, HeadState::encode, &mut overrides)?;
        self.refs
            .encode_if_dirty(SectionTag::Refs, RefsSection::encode, &mut overrides)?;
        self.indx
            .encode_if_dirty(SectionTag::Indx, IndxSection::encode, &mut overrides)?;
        self.conf
            .encode_if_dirty(SectionTag::Conf, ConfSection::encode, &mut overrides)?;
        self.oplog
            .encode_if_dirty(SectionTag::OpLog, OpLogSection::encode, &mut overrides)?;
        self.prom
            .encode_if_dirty(SectionTag::Prom, PromSection::encode, &mut overrides)?;
        self.wktr
            .encode_if_dirty(SectionTag::Wktr, WktrSection::encode, &mut overrides)?;
        self.wkfl
            .encode_if_dirty(SectionTag::Wkfl, WkflSection::encode, &mut overrides)?;
        Ok(overrides)
    }
}
