//! Module: fg-native — Selective Locked Section Patching for TAXC Containers
//! File Path: crates/fg-native/src/document_patch.rs
//! Architecture Role: Implements zero-copy selective section readers and lock-protected atomic
//!   single/multi-section updaters over [`RepoDocument`] containers without decoding or
//!   re-encoding untouched sections.
//! Dependencies & Triggers: Extends `RepoDocument` using `ContainerView`, `ContainerBuilder`,
//!   and `ContainerFileLock`.
//! Responsibilities: Selective section loading (`META`, `HEAD`+`REFS`, `CONF`, `OPLG`, `PROM`,
//!   `WKTR`, `WKFL`, `INDX`) and locked atomic read-modify-write patching with raw passthrough.
//! Exit Semantics & Design Rationale: Acquiring `ContainerFileLock` before reading eliminates
//!   lost-update races across concurrent section writers.

use std::path::Path;

use crate::container::{write_patched_container_with_lock, ContainerFileLock, ContainerView};
use crate::container_reader::ContainerReader;
use crate::document::RepoDocument;
use crate::error::NativeResult;
use crate::section_tag::SectionTag;
pub use crate::section_transaction::{MutationOutcome, SectionTxn};
use crate::sections::conf::ConfSection;
use crate::sections::head::HeadState;
use crate::sections::indx::IndxSection;
use crate::sections::meta::MetaSection;
use crate::sections::oplog::OpLogSection;
use crate::sections::prom::PromSection;
use crate::sections::refs::RefsSection;
use crate::sections::workflow::WkflSection;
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
    /// Optional replacement for `WKFL`.
    pub wkfl: Option<WkflSection>,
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
        if let Some(ref wkfl) = self.wkfl {
            overrides.push((SectionTag::Wkfl, wkfl.encode()?));
        }
        Ok(overrides)
    }
}

impl RepoDocument {
    /// Reads and decodes only the `META` section from disk via seek-based [`ContainerReader`].
    pub fn load_meta_section(path: &Path) -> NativeResult<MetaSection> {
        let mut reader = ContainerReader::open(path)?;
        let payload = reader.read_section(SectionTag::Meta)?;
        MetaSection::decode(&payload)
    }

    /// Reads and decodes only the `HEAD` section from disk via fast seek-based [`ContainerReader`].
    pub fn load_head_section(path: &Path) -> NativeResult<HeadState> {
        let mut reader = ContainerReader::open_fast(path)?;
        let payload = reader.read_section(SectionTag::Head)?;
        HeadState::decode(&payload)
    }

    /// Reads and decodes only `HEAD` and `REFS` from one open [`ContainerReader`] without reading `INDX` or `OPLG`.
    pub fn load_head_and_refs(path: &Path) -> NativeResult<(HeadState, RefsSection)> {
        let mut reader = ContainerReader::open(path)?;
        let head_payload = reader.read_section(SectionTag::Head)?;
        let head = HeadState::decode(&head_payload)?;
        let refs = read_and_decode_or_default(&mut reader, SectionTag::Refs, RefsSection::decode)?;
        Ok((head, refs))
    }

    /// Reads and decodes only the `CONF` repository configuration section from disk.
    pub fn load_conf_section(path: &Path) -> NativeResult<ConfSection> {
        let mut reader = ContainerReader::open(path)?;
        read_and_decode_or_default(&mut reader, SectionTag::Conf, ConfSection::decode)
    }

    /// Reads and decodes only the `OPLG` operation log section from disk.
    pub fn load_oplog_section(path: &Path) -> NativeResult<OpLogSection> {
        let mut reader = ContainerReader::open(path)?;
        read_and_decode_or_default(&mut reader, SectionTag::OpLog, OpLogSection::decode_fast)
    }

    /// Reads and decodes only the `PROM` promotion ledger section from disk.
    pub fn load_prom_section(path: &Path) -> NativeResult<PromSection> {
        let mut reader = ContainerReader::open(path)?;
        read_and_decode_or_default(&mut reader, SectionTag::Prom, PromSection::decode)
    }

    /// Reads and decodes only the `WKTR` worktree registry section from disk.
    pub fn load_wktr_section(path: &Path) -> NativeResult<WktrSection> {
        let mut reader = ContainerReader::open(path)?;
        read_and_decode_or_default(&mut reader, SectionTag::Wktr, WktrSection::decode)
    }

    /// Reads and decodes only the `WKFL` workflow state section from disk.
    pub fn load_wkfl_section(path: &Path) -> NativeResult<WkflSection> {
        let mut reader = ContainerReader::open(path)?;
        read_and_decode_or_default(&mut reader, SectionTag::Wkfl, WkflSection::decode)
    }

    /// Reads and decodes only the `INDX` staging index section from disk.
    pub fn load_indx_section(path: &Path) -> NativeResult<IndxSection> {
        let mut reader = ContainerReader::open(path)?;
        read_and_decode_or_default(&mut reader, SectionTag::Indx, IndxSection::decode)
    }

    /// Executes an atomic single-lock lazy-section transaction over `path`.
    ///
    /// Guarantees zero disk writes when `mutate` returns `Err(_)`, returns
    /// `Ok(MutationOutcome::Unchanged(_))`, or marks zero sections dirty.
    pub fn mutate_sections_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut SectionTxn<'_>) -> NativeResult<MutationOutcome<R>>,
    {
        let lock_path = path.with_extension("txc.lock");
        let lock_guard =
            ContainerFileLock::acquire(&lock_path, fg_core::constants::CONTAINER_LOCK_TIMEOUT_MS)?;
        execute_locked_section_txn(path, &lock_guard, mutate)
    }

    /// Non-blocking variant of [`RepoDocument::mutate_sections_atomic`].
    ///
    /// Attempts a single immediate exclusive lock acquisition without waiting or retrying.
    /// Returns `Ok(None)` immediately when the container lock is currently contended.
    pub fn try_mutate_sections_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<Option<R>>
    where
        F: FnOnce(&mut SectionTxn<'_>) -> NativeResult<MutationOutcome<R>>,
    {
        let lock_path = path.with_extension("txc.lock");
        let Some(lock_guard) = ContainerFileLock::try_acquire(&lock_path)? else {
            return Ok(None);
        };
        execute_locked_section_txn(path, &lock_guard, mutate).map(Some)
    }

    /// Atomically replaces only the sections populated in `patch`, passing untouched sections
    /// through verbatim under the container file lock.
    pub fn apply_section_patch_atomic(path: &Path, patch: &SectionPatch) -> NativeResult<()> {
        let overrides = patch.encode_overrides()?;
        if overrides.is_empty() {
            return Ok(());
        }
        let lock_path = path.with_extension("txc.lock");
        let lock_guard =
            ContainerFileLock::acquire(&lock_path, fg_core::constants::CONTAINER_LOCK_TIMEOUT_MS)?;
        let bytes = std::fs::read(path)?;
        let view = ContainerView::parse(&bytes)?;
        if let Some(ref next_meta) = patch.meta {
            let existing = MetaSection::decode(view.payload(SectionTag::Meta)?)?;
            existing.assert_immutable_match(next_meta)?;
        }
        let base_crc = crate::delta_log::base_crc_from_container_bytes(&bytes).unwrap_or(0);
        let overlays = crate::delta_log::read_valid_delta_overlays(path, base_crc)?;
        let merged = merge_overlay_and_overrides(overlays, overrides);
        republish_with_overrides(path, &view, &merged, &lock_guard)?;
        crate::delta_log::remove_delta_log_if_exists(path)
    }

    /// Atomically mutates `HEAD` and `REFS` under the container file lock.
    pub fn update_head_and_refs_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut HeadState, &mut RefsSection) -> NativeResult<R>,
    {
        Self::mutate_sections_atomic(path, |txn| {
            let (head, refs) = txn.head_and_refs_mut()?;
            Ok(MutationOutcome::Commit(mutate(head, refs)?))
        })
    }

    /// Atomically replaces `INDX` under the container file lock without decoding prior `INDX` bytes.
    pub fn replace_indx_atomic(path: &Path, indx: IndxSection) -> NativeResult<()> {
        Self::mutate_sections_atomic(path, |txn| {
            txn.replace_indx(indx);
            Ok(MutationOutcome::Commit(()))
        })
    }

    /// Atomically mutates only `INDX` under the container file lock.
    pub fn update_indx_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut IndxSection) -> NativeResult<R>,
    {
        Self::mutate_sections_atomic(path, |txn| {
            Ok(MutationOutcome::Commit(mutate(txn.indx_mut()?)?))
        })
    }

    /// Atomically mutates only `CONF` under the container file lock.
    pub fn update_conf_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut ConfSection) -> NativeResult<R>,
    {
        Self::mutate_sections_atomic(path, |txn| {
            Ok(MutationOutcome::Commit(mutate(txn.conf_mut()?)?))
        })
    }

    /// Atomically mutates only `PROM` under the container file lock.
    pub fn update_prom_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut PromSection) -> NativeResult<R>,
    {
        Self::mutate_sections_atomic(path, |txn| {
            Ok(MutationOutcome::Commit(mutate(txn.prom_mut()?)?))
        })
    }

    /// Mutates only the `WKTR` section and atomically republishes the container.
    pub fn update_wktr_atomic<F>(path: &Path, mutate: F) -> NativeResult<()>
    where
        F: FnOnce(&mut WktrSection) -> NativeResult<()>,
    {
        Self::mutate_sections_atomic(path, |txn| {
            mutate(txn.wktr_mut()?)?;
            Ok(MutationOutcome::Commit(()))
        })
    }

    /// Atomically mutates only `WKFL` under the container file lock.
    pub fn update_wkfl_atomic<F, R>(path: &Path, mutate: F) -> NativeResult<R>
    where
        F: FnOnce(&mut WkflSection) -> NativeResult<R>,
    {
        Self::mutate_sections_atomic(path, |txn| {
            Ok(MutationOutcome::Commit(mutate(txn.wkfl_mut()?)?))
        })
    }
}

fn execute_locked_section_txn<F, R>(
    path: &Path,
    lock_guard: &ContainerFileLock,
    mutate: F,
) -> NativeResult<R>
where
    F: FnOnce(&mut SectionTxn<'_>) -> NativeResult<MutationOutcome<R>>,
{
    let bytes = std::fs::read(path)?;
    let view = ContainerView::parse(&bytes)?;
    let base_crc = crate::delta_log::base_crc_from_container_bytes(&bytes).unwrap_or(0);
    let initial_overlays = crate::delta_log::read_valid_delta_overlays(path, base_crc)?;
    let mut txn = SectionTxn::with_overlays(&view, initial_overlays);
    let value = match mutate(&mut txn)? {
        MutationOutcome::Unchanged(value) => return Ok(value),
        MutationOutcome::Commit(value) => value,
    };
    let overrides = txn.encode_dirty_overrides()?;
    if overrides.is_empty() {
        return Ok(value);
    }
    let overlays = txn.into_overlays();
    let hot_only = overrides
        .iter()
        .all(|(tag, _)| crate::delta_log::is_hot_delta_tag(*tag));
    let incoming_bytes: u64 = overrides
        .iter()
        .map(|(_, payload)| payload.len() as u64 + 8)
        .sum();
    let within_ceiling = !overlays.should_compact()
        && overlays
            .file_bytes
            .saturating_add(incoming_bytes)
            .saturating_add(32)
            < crate::delta_log::DELTA_COMPACT_MAX_BYTES;
    if hot_only && within_ceiling {
        let truncate_to_len = if overlays.stale_base_ignored {
            Some(0)
        } else if overlays.torn_tail_bytes > 0 {
            Some(overlays.valid_bytes)
        } else {
            None
        };
        let next_seq = overlays.last_seq.saturating_add(1);
        crate::delta_log::append_delta_frame(
            crate::delta_log::DeltaAppendParams {
                txc_path: path,
                base_txc_crc: base_crc,
                seq: next_seq,
            },
            &overrides,
            truncate_to_len,
        )?;
        return Ok(value);
    }

    let merged = merge_overlay_and_overrides(overlays, overrides);
    republish_with_overrides(path, &view, &merged, lock_guard)?;
    crate::delta_log::remove_delta_log_if_exists(path)?;
    Ok(value)
}

fn merge_overlay_and_overrides(
    mut overlays: crate::delta_log::DeltaOverlayState,
    overrides: Vec<(SectionTag, Vec<u8>)>,
) -> Vec<(SectionTag, Vec<u8>)> {
    if overlays.is_empty() {
        return overrides;
    }
    let mut merged = overlays.drain_pairs();
    for (tag, payload) in overrides {
        if let Some(existing) = merged.iter_mut().find(|(t, _)| *t == tag) {
            existing.1 = payload;
        } else {
            merged.push((tag, payload));
        }
    }
    merged
}

/// Rebuilds and atomically publishes a container using `overrides` while copying untouched
/// raw section payloads verbatim from `view`.
fn republish_with_overrides(
    path: &Path,
    view: &ContainerView<'_>,
    overrides: &[(SectionTag, Vec<u8>)],
    lock_guard: &ContainerFileLock,
) -> NativeResult<()> {
    write_patched_container_with_lock(path, (view, lock_guard), overrides)
}

/// Seeks and decodes an optional section from `reader`, returning `T::default()` when absent.
fn read_and_decode_or_default<T, F>(
    reader: &mut ContainerReader,
    tag: SectionTag,
    decoder: F,
) -> NativeResult<T>
where
    T: Default,
    F: Fn(&[u8]) -> NativeResult<T>,
{
    match reader.read_optional_section(tag)? {
        Some(bytes) => decoder(&bytes),
        None => Ok(T::default()),
    }
}

#[cfg(test)]
#[path = "document_patch_tests.rs"]
mod tests;
