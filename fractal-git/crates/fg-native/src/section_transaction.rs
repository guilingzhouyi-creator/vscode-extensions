//! Module: fg-native — Lazy-Loading Single-Lock Container Transaction
//! File Path: crates/fg-native/src/section_transaction.rs
//! Architecture Role: Implements [`MutationOutcome`] and [`SectionTxn`] for single-lock
//!   selective section mutations with zero disk write on unchanged/error outcomes.

use crate::container::ContainerView;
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

impl<T: Default> SectionSlot<T> {
    fn load_opt(
        &mut self,
        view: &ContainerView<'_>,
        tag: SectionTag,
        decode: fn(&[u8]) -> NativeResult<T>,
    ) -> NativeResult<&T> {
        self.get_with(tag, || decode_or_default(view.payload(tag), decode))
    }

    fn load_opt_mut(
        &mut self,
        view: &ContainerView<'_>,
        tag: SectionTag,
        decode: fn(&[u8]) -> NativeResult<T>,
    ) -> NativeResult<&mut T> {
        self.get_mut_with(tag, || decode_or_default(view.payload(tag), decode))
    }
}

/// Lazy-loading, dirty-tracked single-lock transaction handle over a [`ContainerView`].
pub struct SectionTxn<'a> {
    view: &'a ContainerView<'a>,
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
    pub(crate) fn new(view: &'a ContainerView<'a>) -> Self {
        Self {
            view,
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
        let view = self.view;
        self.head.get_with(SectionTag::Head, || {
            HeadState::decode(view.payload(SectionTag::Head)?)
        })
    }

    /// Lazily reads `REFS` without marking it dirty.
    pub fn refs(&mut self) -> NativeResult<&RefsSection> {
        self.refs
            .load_opt(self.view, SectionTag::Refs, RefsSection::decode)
    }

    /// Lazily reads `INDX` without marking it dirty.
    pub fn indx(&mut self) -> NativeResult<&IndxSection> {
        self.indx
            .load_opt(self.view, SectionTag::Indx, IndxSection::decode)
    }

    /// Lazily reads `CONF` without marking it dirty.
    pub fn conf(&mut self) -> NativeResult<&ConfSection> {
        self.conf
            .load_opt(self.view, SectionTag::Conf, ConfSection::decode)
    }

    /// Lazily reads `OPLG` without marking it dirty, relying on TAXC section CRC32C.
    pub fn oplog(&mut self) -> NativeResult<&OpLogSection> {
        self.oplog
            .load_opt(self.view, SectionTag::OpLog, OpLogSection::decode_fast)
    }

    /// Lazily reads `PROM` without marking it dirty.
    pub fn prom(&mut self) -> NativeResult<&PromSection> {
        self.prom
            .load_opt(self.view, SectionTag::Prom, PromSection::decode)
    }

    /// Lazily reads `WKTR` without marking it dirty.
    pub fn wktr(&mut self) -> NativeResult<&WktrSection> {
        self.wktr
            .load_opt(self.view, SectionTag::Wktr, WktrSection::decode)
    }

    /// Lazily reads `WKFL` without marking it dirty.
    pub fn wkfl(&mut self) -> NativeResult<&WkflSection> {
        self.wkfl
            .load_opt(self.view, SectionTag::Wkfl, WkflSection::decode)
    }

    /// Lazily loads `HEAD` and marks it dirty for publication on commit.
    pub fn head_mut(&mut self) -> NativeResult<&mut HeadState> {
        let view = self.view;
        self.head.get_mut_with(SectionTag::Head, || {
            HeadState::decode(view.payload(SectionTag::Head)?)
        })
    }

    /// Lazily loads `REFS` and marks it dirty for publication on commit.
    pub fn refs_mut(&mut self) -> NativeResult<&mut RefsSection> {
        self.refs
            .load_opt_mut(self.view, SectionTag::Refs, RefsSection::decode)
    }

    /// Lazily loads `HEAD` and `REFS` simultaneously, marking both dirty.
    pub fn head_and_refs_mut(&mut self) -> NativeResult<(&mut HeadState, &mut RefsSection)> {
        let view = self.view;
        let head = self.head.get_mut_with(SectionTag::Head, || {
            HeadState::decode(view.payload(SectionTag::Head)?)
        })?;
        let refs = self
            .refs
            .load_opt_mut(view, SectionTag::Refs, RefsSection::decode)?;
        Ok((head, refs))
    }

    /// Lazily loads `INDX` and marks it dirty for publication on commit.
    pub fn indx_mut(&mut self) -> NativeResult<&mut IndxSection> {
        self.indx
            .load_opt_mut(self.view, SectionTag::Indx, IndxSection::decode)
    }

    /// Replaces `INDX` wholesale without decoding prior container `INDX` bytes.
    pub fn replace_indx(&mut self, indx: IndxSection) {
        self.indx.value = Some(indx);
        self.indx.dirty = true;
    }

    /// Lazily loads `CONF` and marks it dirty for publication on commit.
    pub fn conf_mut(&mut self) -> NativeResult<&mut ConfSection> {
        self.conf
            .load_opt_mut(self.view, SectionTag::Conf, ConfSection::decode)
    }

    /// Lazily loads `OPLG` and marks it dirty for publication on commit, relying on TAXC section CRC32C.
    pub fn oplog_mut(&mut self) -> NativeResult<&mut OpLogSection> {
        self.oplog
            .load_opt_mut(self.view, SectionTag::OpLog, OpLogSection::decode_fast)
    }

    /// Lazily loads `PROM` and marks it dirty for publication on commit.
    pub fn prom_mut(&mut self) -> NativeResult<&mut PromSection> {
        self.prom
            .load_opt_mut(self.view, SectionTag::Prom, PromSection::decode)
    }

    /// Lazily loads `WKTR` and marks it dirty for publication on commit.
    pub fn wktr_mut(&mut self) -> NativeResult<&mut WktrSection> {
        self.wktr
            .load_opt_mut(self.view, SectionTag::Wktr, WktrSection::decode)
    }

    /// Lazily loads `WKFL` and marks it dirty for publication on commit.
    pub fn wkfl_mut(&mut self) -> NativeResult<&mut WkflSection> {
        self.wkfl
            .load_opt_mut(self.view, SectionTag::Wkfl, WkflSection::decode)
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
