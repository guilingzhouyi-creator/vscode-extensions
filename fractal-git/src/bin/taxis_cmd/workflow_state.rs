//! Module: taxis_cmd::workflow_state — Native TAXC `WKFL` & Git-Dir Fallback Helpers
//! File Path: src/bin/taxis_cmd/workflow_state.rs
//! Architecture Role: Routes in-progress workflow markers (`MERGE_HEAD`, `MERGE_MSG`,
//!   `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `REBASE_HEAD`, `rebase-merge`, `PREV_HEAD`) into the
//!   native TAXC `WKFL` section when `repo.txc` is present, preserving loose-file fallback only
//!   for non-TAXC repositories.
//! Dependencies & Triggers: Consumed by `merge`, `merge_finish`, `commit_ops`, `cherry_pick_state`,
//!   `rebase`, `rebase_state`, `switch`, `checkout_refs`, and `container_txn`.
//! Responsibilities: Zero-leak `WKFL` state persistence, clean clearing, and previous-head lookup.
//! Exit Semantics & Design Rationale: Fails closed on malformed OIDs or corrupt `WKFL` payloads.

use std::fs;
use std::path::{Path, PathBuf};

use fg_core::models::Oid;
use fg_index::IndexEntry;
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::workflow::WkflSection;
use fg_native::{MutationOutcome, RepoDocument};
use fg_topology::refs::HeadState as DiskHeadState;

use super::native_index::StagingIndex;
use super::repo_view_locate::is_linked_worktree;

/// Per-linked-worktree native workflow state filename under `projections/<wt_id>/`.
pub(crate) const LINKED_WKFL_FILENAME: &str = "workflow.txw";

fn transplant_marker_name(is_revert: bool) -> &'static str {
    if is_revert {
        "REVERT_HEAD"
    } else {
        "CHERRY_PICK_HEAD"
    }
}

fn linked_wkfl_path(git_dir: &Path) -> PathBuf {
    git_dir.join(LINKED_WKFL_FILENAME)
}

fn native_container(git_dir: &Path) -> Option<PathBuf> {
    let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
    let container = fg_native::container_path(&common_dir);
    container.is_file().then_some(container)
}

/// Returns true only for the primary repository TAXC worktree (`repo.txc` owns `HEAD`/`INDX`/`WKFL`).
#[allow(dead_code)]
pub(crate) fn is_primary_native_container(git_dir: &Path) -> bool {
    !is_linked_worktree(git_dir) && has_native_container(git_dir)
}

/// Loads `WkflSection` from `<git_dir>/workflow.txw` (linked) or `<common_dir>/repo.txc` (primary).
pub(crate) fn load_wkfl_section(git_dir: &Path) -> Result<Option<WkflSection>, String> {
    if !has_native_container(git_dir) {
        return Ok(None);
    }
    if is_linked_worktree(git_dir) {
        let path = linked_wkfl_path(git_dir);
        let bytes = match fs::read(&path) {
            Ok(data) => data,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Some(WkflSection::new()))
            }
            Err(err) => return Err(format!("read linked WKFL '{}': {err}", path.display())),
        };
        return WkflSection::decode(&bytes)
            .map(Some)
            .map_err(|err| format!("decode linked WKFL '{}': {err}", path.display()));
    }
    let Some(container) = native_container(git_dir) else {
        return Ok(None);
    };
    RepoDocument::load_wkfl_section(&container)
        .map(Some)
        .map_err(|err| format!("native WKFL container error: {err}"))
}

/// Atomically mutates `<git_dir>/workflow.txw` (linked) or `<common_dir>/repo.txc` `WKFL` (primary).
pub(crate) fn mutate_wkfl_section(
    git_dir: &Path,
    apply: impl FnOnce(&mut WkflSection) -> bool,
) -> Result<bool, String> {
    if !has_native_container(git_dir) {
        return Ok(false);
    }
    if is_linked_worktree(git_dir) {
        let _worktree_lock =
            fg_native::ContainerFileLock::acquire(&git_dir.join("worktree.lock"), 5000)
                .map_err(|err| format!("acquire linked worktree lock: {err}"))?;
        let mut wkfl = load_wkfl_section(git_dir)?.unwrap_or_default();
        if !apply(&mut wkfl) {
            return Ok(false);
        }
        let path = linked_wkfl_path(git_dir);
        if wkfl.is_empty() {
            if let Err(err) = fs::remove_file(&path) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("remove linked WKFL '{}': {err}", path.display()));
                }
            }
            return Ok(true);
        }
        let encoded = wkfl
            .encode()
            .map_err(|err| format!("encode linked WKFL '{}': {err}", path.display()))?;
        fg_core::write_file_atomic(&path, &encoded, false)
            .map_err(|err| format!("write linked WKFL '{}': {err}", path.display()))?;
        return Ok(true);
    }
    let Some(container) = native_container(git_dir) else {
        return Ok(false);
    };
    RepoDocument::mutate_sections_atomic(&container, |txn| {
        let mut next = txn.wkfl()?.clone();
        if !apply(&mut next) {
            return Ok(MutationOutcome::Unchanged(false));
        }
        *txn.wkfl_mut()? = next;
        Ok(MutationOutcome::Commit(true))
    })
    .map_err(|err| format!("mutate native WKFL container: {err}"))
}

/// Atomically persists index entries and/or workflow state, isolating linked worktrees from shared `repo.txc`.
pub(crate) fn persist_index_and_wkfl(
    git_dir: &Path,
    index_entries: Option<&[IndexEntry]>,
    mutate_wkfl: impl FnOnce(&mut WkflSection) -> bool,
) -> Result<(), String> {
    if !has_native_container(git_dir) {
        return Ok(());
    }
    if is_linked_worktree(git_dir) {
        if let Some(entries) = index_entries {
            StagingIndex::save_atomic(git_dir, entries).map_err(|err| {
                format!("write linked staging index '{}': {err}", git_dir.display())
            })?;
        }
        mutate_wkfl_section(git_dir, mutate_wkfl)?;
        return Ok(());
    }
    let Some(container) = native_container(git_dir) else {
        return Ok(());
    };
    RepoDocument::mutate_sections_atomic(&container, |txn| {
        if let Some(entries) = index_entries {
            let section = match StagingIndex::to_native_section(entries) {
                Ok(encoded) => encoded,
                Err(detail) => return Ok(MutationOutcome::Unchanged(Err(detail.to_string()))),
            };
            *txn.indx_mut()? = section;
        }
        let mut next_wkfl = txn.wkfl()?.clone();
        if mutate_wkfl(&mut next_wkfl) {
            *txn.wkfl_mut()? = next_wkfl;
        }
        Ok(MutationOutcome::Commit(Ok(())))
    })
    .map_err(|err| format!("persist index and WKFL container transaction: {err}"))?
}

fn mutate_wkfl_if(git_dir: &Path, apply: impl FnOnce(&mut WkflSection) -> bool) {
    let _ = mutate_wkfl_section(git_dir, apply);
}

/// Returns true when `<common_dir>/repo.txc` exists on disk.
pub(crate) fn has_native_container(git_dir: &Path) -> bool {
    let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
    fg_native::container_path(&common_dir).is_file()
}

/// Reads queued merge parent OIDs from `WKFL` (`workflow.txw` / `repo.txc`) or `MERGE_HEAD` (non-TAXC).
pub(crate) fn read_merge_heads(git_dir: &Path) -> Result<Vec<Oid>, String> {
    if let Some(wkfl) = load_wkfl_section(git_dir)? {
        return Ok(wkfl.merge_heads);
    }
    let Ok(contents) = fs::read_to_string(git_dir.join("MERGE_HEAD")) else {
        return Ok(Vec::new());
    };
    contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            Oid::from_hex(line)
                .map_err(|_| format!("MERGE_HEAD contains an invalid object id '{line}'"))
        })
        .collect()
}

/// Reports whether a merge is currently in progress.
pub(crate) fn has_merge_in_progress(git_dir: &Path) -> bool {
    if has_native_container(git_dir) {
        return load_wkfl_section(git_dir)
            .ok()
            .flatten()
            .is_some_and(|w| !w.merge_heads.is_empty());
    }
    git_dir.join("MERGE_HEAD").is_file()
}

/// Populates merge fields inside `WkflSection`.
pub(crate) fn set_merge_wkfl(wkfl: &mut WkflSection, merge_heads: &[Oid], merge_msg: &str) {
    wkfl.merge_heads = merge_heads.to_vec();
    wkfl.merge_msg = Some(merge_msg.to_owned());
}

/// Writes `MERGE_HEAD` and `MERGE_MSG` loose files for non-TAXC directories.
pub(crate) fn write_merge_state_fallback(git_dir: &Path, merge_heads: &[Oid], merge_msg: &str) {
    let heads_text: String = merge_heads
        .iter()
        .map(|oid| format!("{}\n", oid.to_hex()))
        .collect();
    let _ = fs::write(git_dir.join("MERGE_HEAD"), heads_text);
    let _ = fs::write(git_dir.join("MERGE_MSG"), merge_msg);
}

/// Clears merge and transplant state markers in `WKFL`, returning true if any field changed.
pub(crate) fn clear_merge_and_transplant_wkfl(wkfl: &mut WkflSection) -> bool {
    let dirty = !wkfl.merge_heads.is_empty()
        || wkfl.merge_msg.is_some()
        || wkfl.cherry_pick_head.is_some()
        || wkfl.revert_head.is_some();
    if dirty {
        wkfl.clear_merge();
        wkfl.clear_cherry_pick();
        wkfl.clear_revert();
    }
    dirty
}

/// Clears merge state markers inside `WKFL` (TAXC) or loose files (non-TAXC).
pub(crate) fn clear_merge_state(git_dir: &Path, had_merge_head: bool) {
    if has_native_container(git_dir) {
        mutate_wkfl_if(git_dir, clear_merge_and_transplant_wkfl);
    } else if had_merge_head {
        let _ = fs::remove_file(git_dir.join("MERGE_HEAD"));
        let _ = fs::remove_file(git_dir.join("MERGE_MSG"));
    }
}

/// Reads an in-progress cherry-pick or revert target OID from `WKFL` (`workflow.txw` / `repo.txc`) or marker file.
pub(crate) fn read_transplant_head(git_dir: &Path, is_revert: bool) -> Result<Option<Oid>, String> {
    if let Some(wkfl) = load_wkfl_section(git_dir)? {
        return Ok(if is_revert {
            wkfl.revert_head
        } else {
            wkfl.cherry_pick_head
        });
    }
    let marker = transplant_marker_name(is_revert);
    let text = match fs::read_to_string(git_dir.join(marker)) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("read {marker}: {err}")),
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Oid::from_hex(trimmed)
        .map(Some)
        .map_err(|err| format!("invalid {marker} OID '{trimmed}': {err}"))
}

/// Writes conflicted cherry-pick or revert state into `WkflSection`.
pub(crate) fn set_transplant_wkfl(
    wkfl: &mut WkflSection,
    is_revert: bool,
    target_oid: Oid,
    merge_msg: &str,
) {
    if is_revert {
        wkfl.revert_head = Some(target_oid);
    } else {
        wkfl.cherry_pick_head = Some(target_oid);
    }
    wkfl.merge_msg = Some(merge_msg.to_owned());
}

/// Clears cherry-pick or revert state inside `WkflSection`.
pub(crate) fn clear_transplant_wkfl(wkfl: &mut WkflSection, is_revert: bool) {
    if is_revert {
        wkfl.clear_revert();
    } else {
        wkfl.clear_cherry_pick();
    }
    wkfl.merge_msg = None;
}

/// Writes loose cherry-pick/revert marker files for non-TAXC repositories.
pub(crate) fn write_transplant_fallback(
    git_dir: &Path,
    is_revert: bool,
    target_oid: Oid,
    merge_msg: &str,
) -> Result<(), String> {
    let marker = transplant_marker_name(is_revert);
    fs::write(git_dir.join(marker), format!("{}\n", target_oid.to_hex()))
        .map_err(|err| format!("write {marker}: {err}"))?;
    let _ = fs::write(git_dir.join("MERGE_MSG"), merge_msg);
    Ok(())
}

/// Clears loose cherry-pick/revert marker files for non-TAXC repositories.
pub(crate) fn clear_transplant_fallback(git_dir: &Path, is_revert: bool) {
    let _ = fs::remove_file(git_dir.join(transplant_marker_name(is_revert)));
    let _ = fs::remove_file(git_dir.join("MERGE_MSG"));
}

/// Reports whether a rebase session is currently in progress.
pub(crate) fn has_rebase_in_progress(git_dir: &Path) -> bool {
    if has_native_container(git_dir) {
        return load_wkfl_section(git_dir)
            .ok()
            .flatten()
            .is_some_and(|w| w.rebase_state.is_some() || w.rebase_head.is_some());
    }
    git_dir.join("rebase-merge").is_dir()
}

/// Records `REBASE_HEAD` in `WKFL.rebase_head` (TAXC) or loose `REBASE_HEAD` (non-TAXC).
pub(crate) fn write_rebase_head(git_dir: &Path, oid: Oid) {
    if has_native_container(git_dir) {
        mutate_wkfl_if(git_dir, |wkfl| {
            let changed = wkfl.rebase_head != Some(oid);
            wkfl.rebase_head = Some(oid);
            changed
        });
    } else {
        let _ = fs::write(git_dir.join("REBASE_HEAD"), format!("{}\n", oid.to_hex()));
    }
}

/// Reads the serialized `PREV_HEAD` branch or commit OID from `WKFL` (TAXC) or `PREV_HEAD` file.
pub(crate) fn read_prev_head(git_dir: &Path) -> Option<String> {
    let raw = if has_native_container(git_dir) {
        load_wkfl_section(git_dir).ok().flatten()?.prev_head?
    } else {
        fs::read_to_string(git_dir.join("PREV_HEAD")).ok()?
    };
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn format_prev_head(
    current_branch: Option<&str>,
    current_oid: Option<Oid>,
    next_branch: Option<&str>,
    next_oid: Option<Oid>,
) -> Option<String> {
    if let Some(target) = current_branch {
        let short = target.strip_prefix("refs/heads/").unwrap_or(target);
        let next_short = next_branch.map(|b| b.strip_prefix("refs/heads/").unwrap_or(b));
        return (!short.is_empty() && next_short != Some(short)).then(|| short.to_owned());
    }
    current_oid
        .filter(|oid| next_branch.is_some() || next_oid != Some(*oid))
        .map(|oid| oid.to_hex())
}

/// Computes the previous HEAD label when switching to `(next_branch, next_oid)` from a native `HeadState`.
pub(crate) fn prev_head_from_native(
    head: &NativeHeadState,
    next_branch: Option<&str>,
    next_oid: Option<Oid>,
) -> Option<String> {
    match head {
        NativeHeadState::Symbolic { target } => {
            format_prev_head(Some(target), None, next_branch, next_oid)
        }
        NativeHeadState::Detached { oid } => {
            format_prev_head(None, Some(*oid), next_branch, next_oid)
        }
    }
}

/// Computes `prev_head` from an on-disk `HeadState` (`DiskRefStore::head()`).
pub(crate) fn prev_head_from_disk(
    head: &DiskHeadState,
    next_branch: Option<&str>,
    next_oid: Option<Oid>,
) -> Option<String> {
    match head {
        DiskHeadState::Symbolic { name, .. } => {
            format_prev_head(Some(name), None, next_branch, next_oid)
        }
        DiskHeadState::Detached(oid) => format_prev_head(None, Some(*oid), next_branch, next_oid),
        DiskHeadState::Absent => None,
    }
}

/// Records `PREV_HEAD` into `WKFL` (`workflow.txw` / `repo.txc`) or `PREV_HEAD` file (non-TAXC).
pub(crate) fn write_prev_head_standalone(
    git_dir: &Path,
    next_branch: Option<&str>,
    next_oid: Option<Oid>,
) {
    if has_native_container(git_dir) {
        if is_linked_worktree(git_dir) {
            if let Ok(head) = fg_topology::DiskRefStore::new(git_dir).head() {
                if let Some(prev) = prev_head_from_disk(&head, next_branch, next_oid) {
                    mutate_wkfl_if(git_dir, |wkfl| {
                        let changed = wkfl.prev_head.as_deref() != Some(prev.as_str());
                        if changed {
                            wkfl.prev_head = Some(prev);
                        }
                        changed
                    });
                }
            }
            return;
        }
        if let Some(container) = native_container(git_dir) {
            let _ = RepoDocument::mutate_sections_atomic(&container, |txn| {
                let Some(prev) = prev_head_from_native(txn.head()?, next_branch, next_oid) else {
                    return Ok(MutationOutcome::Unchanged(()));
                };
                if txn.wkfl()?.prev_head.as_deref() == Some(prev.as_str()) {
                    return Ok(MutationOutcome::Unchanged(()));
                }
                txn.wkfl_mut()?.prev_head = Some(prev);
                Ok(MutationOutcome::Commit(()))
            });
        }
        return;
    }
    if let Ok(head) = fg_topology::DiskRefStore::new(git_dir).head() {
        if let Some(prev) = prev_head_from_disk(&head, next_branch, next_oid) {
            let _ = fs::write(git_dir.join("PREV_HEAD"), format!("{prev}\n"));
        }
    }
}
