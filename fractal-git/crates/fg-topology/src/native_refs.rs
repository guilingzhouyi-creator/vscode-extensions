//! Module: fg-topology — TAXC Native Container Reference Store Backend
//! File Path: crates/fg-topology/src/native_refs.rs
//! Architecture Role: Routes all [`DiskRefStore`] reads and atomic compare-and-swap writes
//!   directly against `repo.txc` (`HEAD`, `REFS`, and `CONF` symbolic-ref entries) whenever a
//!   native TAXC container is present, eliminating loose `HEAD`, `refs/`, `ORIG_HEAD`, and `logs/`.
//! Dependencies & Triggers: Extended by `crate::refs::DiskRefStore`; delegates atomic file
//!   locking and zero-copy section rewrites to `fg_native::RepoDocument`.
//! Responsibilities: Container-backed reference resolution, symbolic indirection, CAS updates,
//!   telemetry append-only guards, and atomic deletion.
//! Exit Semantics & Design Rationale:
//!   - All mutations execute inside `ContainerFileLock` via `RepoDocument::update_head_and_refs_atomic`
//!     so concurrent CLI or daemon reference updates cannot lose updates or expose torn state.
//!   - Non-`HEAD` symbolic references (such as `refs/remotes/origin/HEAD`) are persisted in the
//!     `CONF` section under `(section="symref", subsection=Some(name), name="target")` so
//!     case-sensitive reference names survive without creating any loose files on disk.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_native::{
    ConfSection, ContainerReader, HeadState as NativeHeadState, MutationOutcome, RefRecord,
    RefsSection, RepoDocument, SectionTag, TRAILER_LEN,
};

use crate::refs::{DiskRefStore, FractalRef, HeadState};
use crate::refs_protection::validate_ref_name;

/// Canonical name of the checked-out symbolic pointer.
pub(crate) const HEAD_NAME: &str = "HEAD";

/// Canonical name of the pre-reset pseudo-reference.
const ORIG_HEAD_NAME: &str = "ORIG_HEAD";

/// Maximum symbolic indirection depth before rejecting a cycle.
const MAX_NATIVE_SYMREF_DEPTH: usize = 8;

/// Decoded `HEAD`, `REFS`, and `symref` lookup table loaded in a single `repo.txc` read.
pub(crate) struct NativeRefSnapshot {
    pub(crate) head: NativeHeadState,
    pub(crate) refs: RefsSection,
    pub(crate) symrefs: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeRefCacheStamp {
    modified: SystemTime,
    len: u64,
    trailer: [u8; TRAILER_LEN],
    delta_log: Option<(u64, u32)>,
}

/// Cached native container snapshot stamped with `repo.txc` metadata plus `.txd` delta-log stamp.
pub(crate) struct NativeRefCache {
    stamp: NativeRefCacheStamp,
    snapshot: Arc<NativeRefSnapshot>,
}

/// Maps a native container error onto the crate's `FractalError` taxonomy.
fn map_native_err(err: fg_native::NativeError) -> FractalError {
    match err {
        fg_native::NativeError::Io(io_err) => FractalError::Io(io_err),
        other => FractalError::CorruptStore(other.to_string()),
    }
}

fn build_symrefs_map(refs: &RefsSection, conf: Option<&ConfSection>) -> HashMap<String, String> {
    let mut symrefs = HashMap::new();
    if let Some(legacy_conf) = conf {
        for entry in legacy_conf.entries() {
            if entry.section == "symref" && entry.name == "target" {
                if let Some(ref sym_name) = entry.subsection {
                    symrefs.insert(sym_name.clone(), entry.value.clone());
                }
            }
        }
    }
    for (sym_name, target) in refs.symrefs() {
        symrefs.insert(sym_name.clone(), target.clone());
    }
    symrefs
}

fn read_opt_section_or_default<T: Default>(
    reader: &mut ContainerReader,
    tag: SectionTag,
    decoder: fn(&[u8]) -> fg_native::NativeResult<T>,
) -> fg_native::NativeResult<T> {
    match reader.read_optional_section(tag)? {
        Some(bytes) => decoder(&bytes),
        None => Ok(T::default()),
    }
}

fn decode_snapshot_selective(
    container: &Path,
) -> FractalResult<(u64, [u8; TRAILER_LEN], NativeRefSnapshot)> {
    let mut reader = ContainerReader::open_fast(container).map_err(map_native_err)?;
    let len = reader.file_len();
    let tail = reader.trailer_bytes();
    let head = NativeHeadState::decode(
        &reader
            .read_section(SectionTag::Head)
            .map_err(map_native_err)?,
    )
    .map_err(map_native_err)?;
    let refs = read_opt_section_or_default(&mut reader, SectionTag::Refs, RefsSection::decode)
        .map_err(map_native_err)?;
    let conf = if reader.has_section(SectionTag::Conf) {
        Some(
            read_opt_section_or_default(&mut reader, SectionTag::Conf, ConfSection::decode)
                .map_err(map_native_err)?,
        )
    } else {
        None
    };
    let symrefs = build_symrefs_map(&refs, conf.as_ref());
    Ok((
        len,
        tail,
        NativeRefSnapshot {
            head,
            refs,
            symrefs,
        },
    ))
}

fn read_trailer_from_file(
    file: &mut File,
    file_len: u64,
) -> FractalResult<Option<[u8; TRAILER_LEN]>> {
    let trailer_u64 = TRAILER_LEN as u64;
    if file_len < trailer_u64 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(file_len - trailer_u64))
        .map_err(FractalError::Io)?;
    let mut trailer = [0u8; TRAILER_LEN];
    match file.read_exact(&mut trailer) {
        Ok(()) => Ok(Some(trailer)),
        Err(io_err) if io_err.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        Err(io_err) => Err(FractalError::Io(io_err)),
    }
}

impl DiskRefStore {
    /// Invalidates the cached native container snapshot after any ref mutation.
    pub(crate) fn invalidate_native_cache(&self) {
        let mut guard = self
            .native_cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = None;
    }

    fn load_native_snapshot(&self, container: &Path) -> FractalResult<Arc<NativeRefSnapshot>> {
        let mut file = File::open(container).map_err(FractalError::Io)?;
        let meta = file.metadata().map_err(FractalError::Io)?;
        let file_len = meta.len();
        let modified = meta.modified().ok();
        let trailer = read_trailer_from_file(&mut file, file_len)?;
        let file_stamp = modified
            .zip(trailer)
            .map(|(mtime, tail)| NativeRefCacheStamp {
                modified: mtime,
                len: file_len,
                trailer: tail,
                delta_log: fg_native::delta_log_stamp(container),
            });

        if let Some(stamp) = file_stamp {
            let guard = self
                .native_cache
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(cached) = guard.as_ref() {
                if cached.stamp == stamp {
                    return Ok(Arc::clone(&cached.snapshot));
                }
            }
        }
        drop(file);

        let (parsed_len, parsed_tail, raw_snapshot) = decode_snapshot_selective(container)?;
        let snapshot = Arc::new(raw_snapshot);

        if let Some(stamp) = file_stamp {
            let matches_parsed = parsed_len == stamp.len
                && parsed_tail == stamp.trailer
                && fg_native::delta_log_stamp(container) == stamp.delta_log;
            if matches_parsed {
                let mut guard = self
                    .native_cache
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = Some(NativeRefCache {
                    stamp,
                    snapshot: Arc::clone(&snapshot),
                });
            }
        }
        Ok(snapshot)
    }

    fn is_linked_worktree(&self) -> bool {
        self.git_dir.join("commondir").is_file()
    }

    fn read_linked_head(&self) -> FractalResult<Option<NativeHeadState>> {
        let raw = match std::fs::read_to_string(self.git_dir.join(HEAD_NAME)) {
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

    fn write_linked_head_atomic(&self, body: &str) -> FractalResult<()> {
        fg_core::write_file_atomic(&self.git_dir.join(HEAD_NAME), body.as_bytes(), false)
            .map_err(FractalError::Io)
    }

    fn read_linked_orig_head(&self) -> FractalResult<Option<Oid>> {
        let raw = match std::fs::read_to_string(self.git_dir.join(ORIG_HEAD_NAME)) {
            Ok(body) => body,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(FractalError::Io(err)),
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        Ok(Some(Oid::from_hex(trimmed)?))
    }

    fn write_linked_orig_head_atomic(&self, oid: &Oid) -> FractalResult<()> {
        let body = format!("{}\n", oid.to_hex());
        fg_core::write_file_atomic(&self.git_dir.join(ORIG_HEAD_NAME), body.as_bytes(), false)
            .map_err(FractalError::Io)
    }

    /// Lists all `refs/*` references stored inside `repo.txc`, including resolved symbolic refs.
    pub(crate) fn native_list_all(&self, container: &Path) -> FractalResult<Vec<(String, Oid)>> {
        let snapshot = self.load_native_snapshot(container)?;
        let mut table: std::collections::BTreeMap<String, Oid> = snapshot
            .refs
            .records()
            .iter()
            .filter(|rec| rec.name.starts_with("refs/"))
            .map(|rec| (rec.name.clone(), rec.oid))
            .collect();

        for sym_name in snapshot.symrefs.keys() {
            if sym_name.starts_with("refs/") {
                if let Some(oid) =
                    resolve_in_snapshot(sym_name, &snapshot.refs, &snapshot.symrefs, 0)?
                {
                    table.insert(sym_name.clone(), oid);
                }
            }
        }
        Ok(table.into_iter().collect())
    }

    /// Reports the current `HEAD` state from linked `HEAD` or `repo.txc`.
    pub(crate) fn native_head(&self, container: &Path) -> FractalResult<HeadState> {
        if self.is_linked_worktree() {
            let Some(linked_head) = self.read_linked_head()? else {
                return Ok(HeadState::Absent);
            };
            return Ok(match linked_head {
                NativeHeadState::Detached { oid } => HeadState::Detached(oid),
                NativeHeadState::Symbolic { target } => {
                    let snapshot = self.load_native_snapshot(container)?;
                    HeadState::Symbolic {
                        target: snapshot.refs.get(&target).map(|rec| rec.oid),
                        name: target,
                    }
                }
            });
        }
        let snapshot = self.load_native_snapshot(container)?;
        Ok(match &snapshot.head {
            NativeHeadState::Detached { oid } => HeadState::Detached(*oid),
            NativeHeadState::Symbolic { target } => HeadState::Symbolic {
                target: snapshot.refs.get(target).map(|rec| rec.oid),
                name: target.clone(),
            },
        })
    }

    /// Resolves any reference or pseudo-ref name against linked `HEAD` and `repo.txc`.
    pub(crate) fn native_resolve_name(
        &self,
        container: &Path,
        ref_name: &str,
    ) -> FractalResult<Option<Oid>> {
        if ref_name == HEAD_NAME && self.is_linked_worktree() {
            let Some(linked_head) = self.read_linked_head()? else {
                return Ok(None);
            };
            return Ok(match linked_head {
                NativeHeadState::Detached { oid } => Some(oid),
                NativeHeadState::Symbolic { target } => {
                    let snapshot = self.load_native_snapshot(container)?;
                    snapshot.refs.get(&target).map(|rec| rec.oid)
                }
            });
        }
        if ref_name == ORIG_HEAD_NAME && self.is_linked_worktree() {
            return self.read_linked_orig_head();
        }
        let snapshot = self.load_native_snapshot(container)?;
        if ref_name == HEAD_NAME {
            return Ok(match &snapshot.head {
                NativeHeadState::Detached { oid } => Some(*oid),
                NativeHeadState::Symbolic { target } => {
                    snapshot.refs.get(target).map(|rec| rec.oid)
                }
            });
        }
        if let Some(rec) = snapshot.refs.get(ref_name) {
            return Ok(Some(rec.oid));
        }
        resolve_in_snapshot(ref_name, &snapshot.refs, &snapshot.symrefs, 0)
    }

    /// Reads a symbolic target from linked `HEAD` or `repo.txc` (`HEAD` / `CONF` `symref`).
    pub(crate) fn native_read_symbolic_ref(
        &self,
        container: &Path,
        ref_name: &str,
    ) -> FractalResult<Option<String>> {
        if ref_name == HEAD_NAME && self.is_linked_worktree() {
            return Ok(self
                .read_linked_head()?
                .and_then(|head| head.symbolic_target().map(str::to_owned)));
        }
        let snapshot = self.load_native_snapshot(container)?;
        if ref_name == HEAD_NAME {
            return Ok(snapshot.head.symbolic_target().map(str::to_owned));
        }
        Ok(snapshot.symrefs.get(ref_name).cloned())
    }

    /// Writes a symbolic reference inside linked `HEAD` or `repo.txc`.
    pub(crate) fn native_write_symbolic_ref(
        &self,
        container: &Path,
        ref_name: &str,
        target: &str,
    ) -> FractalResult<()> {
        validate_ref_name(ref_name)?;
        validate_ref_name(target)?;
        if ref_name == HEAD_NAME && self.is_linked_worktree() {
            return self.write_linked_head_atomic(&format!("ref: {target}\n"));
        }
        let outcome = if ref_name == HEAD_NAME {
            RepoDocument::mutate_sections_atomic(container, |txn| {
                if txn.head()?.symbolic_target() == Some(target) {
                    return Ok(MutationOutcome::Unchanged(()));
                }
                *txn.head_mut()? = NativeHeadState::Symbolic {
                    target: target.to_owned(),
                };
                Ok(MutationOutcome::Commit(()))
            })
            .map_err(map_native_err)
        } else {
            RepoDocument::mutate_sections_atomic(container, |txn| {
                let already_native = txn.refs()?.get_symbolic(ref_name) == Some(target);
                let has_legacy_conf = txn
                    .conf()?
                    .get("symref", Some(ref_name), "target")
                    .is_some();
                if already_native && !has_legacy_conf {
                    return Ok(MutationOutcome::Unchanged(()));
                }
                if !already_native {
                    txn.refs_mut()?
                        .upsert_symbolic(ref_name.to_owned(), target.to_owned())?;
                }
                if has_legacy_conf {
                    txn.conf_mut()?
                        .unset("symref", Some(ref_name), "target", None);
                }
                Ok(MutationOutcome::Commit(()))
            })
            .map_err(map_native_err)
        };
        self.invalidate_native_cache();
        outcome
    }

    /// Detaches `HEAD` onto `oid` inside linked `HEAD` or `repo.txc`.
    pub(crate) fn native_update_head_detached(
        &self,
        container: &Path,
        oid: &Oid,
    ) -> FractalResult<()> {
        if self.is_linked_worktree() {
            return self.write_linked_head_atomic(&format!("{}\n", oid.to_hex()));
        }
        let outcome = RepoDocument::mutate_sections_atomic(container, |txn| {
            if txn.head()?.detached_oid() == Some(oid) {
                return Ok(MutationOutcome::Unchanged(()));
            }
            *txn.head_mut()? = NativeHeadState::Detached { oid: *oid };
            Ok(MutationOutcome::Commit(()))
        })
        .map_err(map_native_err);
        self.invalidate_native_cache();
        outcome
    }

    /// Persists `ORIG_HEAD` inside linked `<worktree_git_dir>/ORIG_HEAD` or `repo.txc` `REFS`.
    pub(crate) fn native_write_orig_head(&self, container: &Path, oid: &Oid) -> FractalResult<()> {
        if self.is_linked_worktree() {
            return self.write_linked_orig_head_atomic(oid);
        }
        let outcome = RepoDocument::mutate_sections_atomic(container, |txn| {
            if txn
                .refs()?
                .get(ORIG_HEAD_NAME)
                .is_some_and(|rec| rec.oid == *oid && rec.peeled.is_none())
            {
                return Ok(MutationOutcome::Unchanged(()));
            }
            txn.refs_mut()?.upsert(RefRecord {
                name: ORIG_HEAD_NAME.to_owned(),
                oid: *oid,
                peeled: None,
            })?;
            Ok(MutationOutcome::Commit(()))
        })
        .map_err(map_native_err);
        self.invalidate_native_cache();
        outcome
    }

    /// Performs a lock-protected compare-and-swap reference update inside linked `HEAD` or `repo.txc`.
    pub(crate) fn native_update_ref(
        &self,
        container: &Path,
        ref_name: &str,
        new_oid: &Oid,
        expected_old: Option<&Oid>,
    ) -> FractalResult<()> {
        validate_ref_name(ref_name)?;
        if ref_name == HEAD_NAME && self.is_linked_worktree() {
            match self.read_linked_head()? {
                Some(NativeHeadState::Symbolic { target }) => {
                    let outcome = RepoDocument::mutate_sections_atomic(container, |txn| {
                        apply_native_ref_cas_txn(txn, &target, new_oid, expected_old)
                    })
                    .map_err(map_native_err)?;
                    self.invalidate_native_cache();
                    return outcome;
                }
                other => {
                    let current = other.and_then(|h| match h {
                        NativeHeadState::Detached { oid } => Some(oid),
                        NativeHeadState::Symbolic { .. } => None,
                    });
                    check_cas(HEAD_NAME, current, expected_old)?;
                    if current == Some(*new_oid) {
                        return Ok(());
                    }
                    return self.write_linked_head_atomic(&format!("{}\n", new_oid.to_hex()));
                }
            }
        }
        let outcome = RepoDocument::mutate_sections_atomic(container, |txn| {
            let target_name = if ref_name == HEAD_NAME {
                match txn.head()? {
                    NativeHeadState::Detached { oid: current } => {
                        let current = *current;
                        if let Err(err) = check_cas(HEAD_NAME, Some(current), expected_old) {
                            return Ok(MutationOutcome::Unchanged(Err(err)));
                        }
                        if current == *new_oid {
                            return Ok(MutationOutcome::Unchanged(Ok(())));
                        }
                        *txn.head_mut()? = NativeHeadState::Detached { oid: *new_oid };
                        return Ok(MutationOutcome::Commit(Ok(())));
                    }
                    NativeHeadState::Symbolic { target } => target.clone(),
                }
            } else {
                ref_name.to_owned()
            };
            apply_native_ref_cas_txn(txn, &target_name, new_oid, expected_old)
        })
        .map_err(map_native_err)?;
        self.invalidate_native_cache();
        outcome
    }

    /// Performs a lock-protected compare-and-swap reference deletion inside `repo.txc`.
    pub(crate) fn native_delete_ref_cas(
        &self,
        container: &Path,
        ref_name: &str,
        expected_old: Option<&Oid>,
    ) -> FractalResult<bool> {
        validate_ref_name(ref_name)?;
        let outcome = RepoDocument::mutate_sections_atomic(container, |txn| {
            let previous = txn.refs()?.get(ref_name).map(|rec| rec.oid);
            if let Err(err) = check_cas(ref_name, previous, expected_old) {
                return Ok(MutationOutcome::Unchanged(Err(err)));
            }
            let has_ref = previous.is_some();
            let has_native_sym = txn.refs()?.get_symbolic(ref_name).is_some();
            let has_legacy_sym = txn
                .conf()?
                .get("symref", Some(ref_name), "target")
                .is_some();
            if !has_ref && !has_native_sym && !has_legacy_sym {
                return Ok(MutationOutcome::Unchanged(Ok(false)));
            }
            if has_ref {
                txn.refs_mut()?.remove(ref_name);
            }
            if has_native_sym {
                txn.refs_mut()?.remove_symbolic(ref_name);
            }
            if has_legacy_sym {
                txn.conf_mut()?
                    .unset("symref", Some(ref_name), "target", None);
            }
            Ok(MutationOutcome::Commit(Ok(true)))
        })
        .map_err(map_native_err)?;
        self.invalidate_native_cache();
        outcome
    }
}

fn apply_native_ref_cas_txn(
    txn: &mut fg_native::SectionTxn<'_>,
    target_name: &str,
    new_oid: &Oid,
    expected_old: Option<&Oid>,
) -> fg_native::NativeResult<MutationOutcome<FractalResult<()>>> {
    let previous = txn
        .refs()?
        .get(target_name)
        .map(|rec| (rec.oid, rec.peeled));
    let previous_oid = previous.map(|(oid, _)| oid);
    if let Some(fractal_ref) = FractalRef::parse(target_name) {
        if let Err(err) = fractal_ref.verify_telemetry_update_policy(
            previous_oid.or_else(|| expected_old.copied()),
            Some(*new_oid),
            false,
        ) {
            return Ok(MutationOutcome::Unchanged(Err(err)));
        }
    }
    if let Err(err) = check_cas(target_name, previous_oid, expected_old) {
        return Ok(MutationOutcome::Unchanged(Err(err)));
    }
    if previous == Some((*new_oid, None)) {
        return Ok(MutationOutcome::Unchanged(Ok(())));
    }
    txn.refs_mut()?.upsert(RefRecord {
        name: target_name.to_owned(),
        oid: *new_oid,
        peeled: None,
    })?;
    Ok(MutationOutcome::Commit(Ok(())))
}

fn check_cas(
    target_name: &str,
    previous: Option<Oid>,
    expected_old: Option<&Oid>,
) -> FractalResult<()> {
    let Some(expected) = expected_old else {
        return Ok(());
    };
    if *expected == Oid::ZERO {
        if previous.is_some() {
            return Err(FractalError::RefConflict(format!(
                "cannot lock ref '{target_name}': reference already exists"
            )));
        }
    } else if previous.as_ref() != Some(expected) {
        return Err(FractalError::RefConflict(format!(
            "cannot lock ref '{target_name}': is at {} but expected {}",
            previous
                .map(|oid| oid.to_hex())
                .unwrap_or_else(|| "(none)".to_string()),
            expected.to_hex()
        )));
    }
    Ok(())
}

fn resolve_in_snapshot(
    ref_name: &str,
    refs: &RefsSection,
    symrefs: &HashMap<String, String>,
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
    if let Some(next_target) = symrefs.get(ref_name) {
        return resolve_in_snapshot(next_target, refs, symrefs, depth + 1);
    }
    Ok(None)
}

#[cfg(test)]
#[path = "native_refs_tests.rs"]
mod tests;
