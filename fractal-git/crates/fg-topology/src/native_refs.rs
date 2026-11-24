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

use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_native::{HeadState as NativeHeadState, MutationOutcome, RefRecord, RepoDocument};

use crate::refs::{DiskRefStore, FractalRef, HeadState};
use crate::refs_protection::validate_ref_name;

/// Canonical name of the checked-out symbolic pointer.
pub(crate) const HEAD_NAME: &str = "HEAD";

/// Maximum symbolic indirection depth before rejecting a cycle.
const MAX_NATIVE_SYMREF_DEPTH: usize = 8;

/// Maps a native container error onto the crate's `FractalError` taxonomy.
fn map_native_err(err: fg_native::NativeError) -> FractalError {
    match err {
        fg_native::NativeError::Io(io_err) => FractalError::Io(io_err),
        other => FractalError::CorruptStore(other.to_string()),
    }
}

impl DiskRefStore {
    /// Returns the path to common `repo.txc` when this repository uses a native TAXC container.
    pub(crate) fn native_container(&self) -> Option<PathBuf> {
        let common = fg_native::PolicyVaultStore::resolve_common_repo_dir(&self.git_dir);
        let path = fg_native::container_path(&common);
        path.is_file().then_some(path)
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

    /// Lists all `refs/*` references stored inside `repo.txc`, including resolved symbolic refs.
    pub(crate) fn native_list_all(&self, container: &Path) -> FractalResult<Vec<(String, Oid)>> {
        let (_, refs) = RepoDocument::load_head_and_refs(container).map_err(map_native_err)?;
        let conf = RepoDocument::load_conf_section(container).map_err(map_native_err)?;
        let mut table: std::collections::BTreeMap<String, Oid> = refs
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
                if let Some(oid) = resolve_in_tables(sym_name, &refs, &conf, 0)? {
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
                    let (_, refs) =
                        RepoDocument::load_head_and_refs(container).map_err(map_native_err)?;
                    HeadState::Symbolic {
                        target: refs.get(&target).map(|rec| rec.oid),
                        name: target,
                    }
                }
            });
        }
        let (head, refs) = RepoDocument::load_head_and_refs(container).map_err(map_native_err)?;
        Ok(match head {
            NativeHeadState::Detached { oid } => HeadState::Detached(oid),
            NativeHeadState::Symbolic { target } => HeadState::Symbolic {
                target: refs.get(&target).map(|rec| rec.oid),
                name: target,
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
                    let (_, refs) =
                        RepoDocument::load_head_and_refs(container).map_err(map_native_err)?;
                    refs.get(&target).map(|rec| rec.oid)
                }
            });
        }
        let (head, refs) = RepoDocument::load_head_and_refs(container).map_err(map_native_err)?;
        if ref_name == HEAD_NAME {
            return Ok(match head {
                NativeHeadState::Detached { oid } => Some(oid),
                NativeHeadState::Symbolic { target } => refs.get(&target).map(|rec| rec.oid),
            });
        }
        if let Some(rec) = refs.get(ref_name) {
            return Ok(Some(rec.oid));
        }
        let conf = RepoDocument::load_conf_section(container).map_err(map_native_err)?;
        resolve_in_tables(ref_name, &refs, &conf, 0)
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
        if ref_name == HEAD_NAME {
            let (head, _) = RepoDocument::load_head_and_refs(container).map_err(map_native_err)?;
            return Ok(head.symbolic_target().map(str::to_owned));
        }
        let conf = RepoDocument::load_conf_section(container).map_err(map_native_err)?;
        Ok(conf
            .get("symref", Some(ref_name), "target")
            .map(str::to_owned))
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
        if ref_name == HEAD_NAME {
            return RepoDocument::mutate_sections_atomic(container, |txn| {
                if txn.head()?.symbolic_target() == Some(target) {
                    return Ok(MutationOutcome::Unchanged(()));
                }
                *txn.head_mut()? = NativeHeadState::Symbolic {
                    target: target.to_owned(),
                };
                Ok(MutationOutcome::Commit(()))
            })
            .map_err(map_native_err);
        }
        RepoDocument::mutate_sections_atomic(container, |txn| {
            if txn.conf()?.get("symref", Some(ref_name), "target") == Some(target) {
                return Ok(MutationOutcome::Unchanged(()));
            }
            txn.conf_mut()?
                .set("symref", Some(ref_name), "target", target)?;
            Ok(MutationOutcome::Commit(()))
        })
        .map_err(map_native_err)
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
        RepoDocument::mutate_sections_atomic(container, |txn| {
            if txn.head()?.detached_oid() == Some(oid) {
                return Ok(MutationOutcome::Unchanged(()));
            }
            *txn.head_mut()? = NativeHeadState::Detached { oid: *oid };
            Ok(MutationOutcome::Commit(()))
        })
        .map_err(map_native_err)
    }

    /// Persists `ORIG_HEAD` inside `repo.txc` `REFS` without writing a loose file.
    pub(crate) fn native_write_orig_head(&self, container: &Path, oid: &Oid) -> FractalResult<()> {
        RepoDocument::mutate_sections_atomic(container, |txn| {
            if txn
                .refs()?
                .get("ORIG_HEAD")
                .is_some_and(|rec| rec.oid == *oid && rec.peeled.is_none())
            {
                return Ok(MutationOutcome::Unchanged(()));
            }
            txn.refs_mut()?.upsert(RefRecord {
                name: "ORIG_HEAD".to_owned(),
                oid: *oid,
                peeled: None,
            })?;
            Ok(MutationOutcome::Commit(()))
        })
        .map_err(map_native_err)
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
                    return RepoDocument::mutate_sections_atomic(container, |txn| {
                        apply_native_ref_cas_txn(txn, &target, new_oid, expected_old)
                    })
                    .map_err(map_native_err)?;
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
        RepoDocument::mutate_sections_atomic(container, |txn| {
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
        .map_err(map_native_err)?
    }

    /// Performs a lock-protected compare-and-swap reference deletion inside `repo.txc`.
    pub(crate) fn native_delete_ref_cas(
        &self,
        container: &Path,
        ref_name: &str,
        expected_old: Option<&Oid>,
    ) -> FractalResult<bool> {
        validate_ref_name(ref_name)?;
        RepoDocument::mutate_sections_atomic(container, |txn| {
            let previous = txn.refs()?.get(ref_name).map(|rec| rec.oid);
            if let Err(err) = check_cas(ref_name, previous, expected_old) {
                return Ok(MutationOutcome::Unchanged(Err(err)));
            }
            let has_ref = previous.is_some();
            let has_sym = txn
                .conf()?
                .get("symref", Some(ref_name), "target")
                .is_some();
            if !has_ref && !has_sym {
                return Ok(MutationOutcome::Unchanged(Ok(false)));
            }
            if has_ref {
                txn.refs_mut()?.remove(ref_name);
            }
            if has_sym {
                txn.conf_mut()?
                    .unset("symref", Some(ref_name), "target", None);
            }
            Ok(MutationOutcome::Commit(Ok(true)))
        })
        .map_err(map_native_err)?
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

fn resolve_in_tables(
    ref_name: &str,
    refs: &fg_native::RefsSection,
    conf: &fg_native::ConfSection,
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
