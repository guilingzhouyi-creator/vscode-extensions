//! Module: taxis_cmd::status_collect — Status Comparison and Collection Engine
//! File Path: src/bin/taxis_cmd/status_collect.rs
//! Architecture Role: Compares `HEAD`, index, and worktree to produce the three-way status model,
//!   integrating `TREE` cache-tree pruning, `UNTR` untracked caching, daemon FSMonitor deltas,
//!   streaming O(1)-RAM SHA-1 verification, parallel `NeedsHash`, and non-blocking `INDX` stat refresh.
//! Dependencies & Triggers: Dispatched by `status::handle_status`, `checkout`, `stash`, and `diff_worktree`.
//! Responsibilities: Tree comparison, staged/unstaged classification, rename detection,
//!   merge-conflict mapping, and fail-closed worktree sidecar coordination.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fg_algorithms::{detect_renames, BlobRef};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{IndexStage, ObjectKind, Oid};
use fg_index::{CacheTreeNode, IndexEntry, WorktreeSidecarCache};
use fg_object::{GitCommitRef, GitTreeRef};

use super::daemon_cli_bridge::try_query_daemon_fsmonitor;
use super::native_index::{try_refresh_index_stats, StagingIndex};
use super::repo_view::RepoView;
use super::status::{
    StatusEntry, StatusOptions, UntrackedMode, CODE_ADDED, CODE_DELETED, CODE_MODIFIED,
    CODE_RENAMED, CODE_UNCHANGED,
};
use super::status_sidecar::{
    build_cache_tree_from_stage_zero, compute_global_exclude_hash, compute_stage_zero_fingerprint,
    load_sidecar, save_sidecar_best_effort,
};
use super::status_untracked::{dir_intersects_pathspecs, path_matches_pathspecs};
use super::tree_view::{SideBlob, TreeEntry};

#[path = "status_collect_fsmon.rs"]
mod fsmon;
#[path = "status_collect_hash.rs"]
mod hash;
#[path = "status_collect_probe.rs"]
mod probe;
#[path = "status_collect_stat.rs"]
mod stat;

use fsmon::{can_use_fsmonitor_fast_path, run_fsmonitor_fast_pass, FsMonitorGate};
pub(super) use probe::{collect_stat_candidates, probe_worktree_stat};
use probe::{run_standard_worktree_pass, stat_probe_config};
#[cfg(windows)]
pub(super) use stat::classify_fast_dir_entry;
#[cfg(test)]
use stat::stat_matches;
pub(super) use stat::{
    entry_is_racy_nanos, has_symlink_ancestor, has_symlink_ancestor_memoized,
    is_missing_or_not_dir, stat_cache_matches_nanos, StatProbeConfig, StatProbeOutcome,
};

const STAGE_BASE: u8 = 1;
const STAGE_OURS: u8 = 2;
const STAGE_THEIRS: u8 = 3;

/// Resolves the repository index by borrowing cached `INDX` when possible.
fn resolve_status_index(view: &RepoView) -> FractalResult<Cow<'_, StagingIndex>> {
    Ok(match view.index_cow()? {
        Some(idx) => idx,
        None => Cow::Owned(StagingIndex::empty()),
    })
}

fn push_staged_status(entries: &mut BTreeMap<String, StatusEntry>, path: &str, index_code: char) {
    entries.insert(
        path.to_owned(),
        StatusEntry::new(index_code, CODE_UNCHANGED, path),
    );
}

fn load_tree_payload(view: &RepoView, tree_oid: &Oid) -> FractalResult<Arc<[u8]>> {
    match view.object_shared(tree_oid)? {
        Some((ObjectKind::Tree, payload)) => Ok(payload),
        Some((other, _)) => Err(FractalError::ObjectCodec(format!(
            "{} is a {}, not a tree",
            tree_oid.to_hex(),
            other.as_str()
        ))),
        None => Err(FractalError::ObjectCodec(format!(
            "missing tree object {}",
            tree_oid.to_hex()
        ))),
    }
}

struct StreamTreeFrame {
    payload: Arc<[u8]>,
    offset: usize,
    prefix_len: usize,
    hi: usize,
}

fn cache_tree_subtree_matches(
    cache_tree: Option<&CacheTreeNode>,
    dir_rel: &str,
    tree_oid: Oid,
    span_len: usize,
) -> bool {
    let Some(node) = cache_tree.and_then(|root| root.lookup_dir(dir_rel)) else {
        return false;
    };
    node.is_valid()
        && node.tree_oid == Some(tree_oid)
        && usize::try_from(node.entry_count).ok() == Some(span_len)
}

/// Zero-`BTreeMap` streaming comparison of `HEAD` tree against sorted `stage_zero` with
/// `TREE` cache-tree subtree skipping and pathspec pruning.
fn compare_head_tree_to_index_slice(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    cache_tree: Option<&CacheTreeNode>,
    pathspecs: &[String],
) -> FractalResult<BTreeMap<String, StatusEntry>> {
    let mut entries = BTreeMap::new();
    let Some((_, commit_oid)) = view.effective_head_commit()? else {
        for staged in stage_zero {
            if path_matches_pathspecs(&staged.path, pathspecs) {
                push_staged_status(&mut entries, &staged.path, CODE_ADDED);
            }
        }
        return Ok(entries);
    };

    let commit_payload = match view.object_shared(&commit_oid)? {
        Some((ObjectKind::Commit, bytes)) => bytes,
        Some((other, _)) => {
            return Err(FractalError::ObjectCodec(format!(
                "{} is a {}, not a commit",
                commit_oid.to_hex(),
                other.as_str()
            )))
        }
        None => {
            return Err(FractalError::ObjectCodec(format!(
                "missing commit object {}",
                commit_oid.to_hex()
            )))
        }
    };
    let commit_ref = GitCommitRef::parse(&commit_payload)?;
    let root_tree_oid = *commit_ref.tree_oid();

    if cache_tree_subtree_matches(cache_tree, "", root_tree_oid, stage_zero.len()) {
        return Ok(entries);
    }

    let root_payload = load_tree_payload(view, &root_tree_oid)?;
    let mut stack = Vec::with_capacity(16);
    stack.push(StreamTreeFrame {
        payload: root_payload,
        offset: 0,
        prefix_len: 0,
        hi: stage_zero.len(),
    });
    let mut path_buf = String::with_capacity(256);
    let mut deleted_entries: BTreeMap<String, TreeEntry> = BTreeMap::new();
    let mut cursor = 0usize;
    let mut has_added = false;

    while let Some(mut frame) = stack.pop() {
        let frame_hi = frame.hi;
        let frame_prefix_len = frame.prefix_len;
        let payload_len = frame.payload.len();
        let next_descend = {
            let mut descend: Option<(usize, Arc<[u8]>, usize, usize)> = None;
            let mut iter = GitTreeRef::from_bytes(&frame.payload[frame.offset..]).iter();
            while let Some(entry_item) = iter.next() {
                let next_offset = payload_len - iter.remaining_len();
                let entry = entry_item?;
                path_buf.truncate(frame_prefix_len);
                path_buf.push_str(entry.name);

                if entry.mode.is_tree() {
                    let dir_rel_len = path_buf.len();
                    path_buf.push('/');
                    while cursor < frame_hi && stage_zero[cursor].path.as_str() < path_buf.as_str()
                    {
                        if path_matches_pathspecs(&stage_zero[cursor].path, pathspecs) {
                            push_staged_status(&mut entries, &stage_zero[cursor].path, CODE_ADDED);
                            has_added = true;
                        }
                        cursor += 1;
                    }
                    let sub_end = cursor
                        + stage_zero[cursor..frame_hi]
                            .partition_point(|staged| staged.path.starts_with(path_buf.as_str()));
                    if sub_end == cursor + 1
                        && stage_zero[cursor].mode.is_tree()
                        && stage_zero[cursor].path.as_str() == path_buf.as_str()
                    {
                        if stage_zero[cursor].oid != entry.oid
                            && path_matches_pathspecs(&stage_zero[cursor].path, pathspecs)
                        {
                            push_staged_status(
                                &mut entries,
                                &stage_zero[cursor].path,
                                CODE_MODIFIED,
                            );
                        }
                        cursor = sub_end;
                        continue;
                    }
                    let dir_rel = &path_buf[..dir_rel_len];
                    if !dir_intersects_pathspecs(dir_rel, pathspecs)
                        || cache_tree_subtree_matches(
                            cache_tree,
                            dir_rel,
                            entry.oid,
                            sub_end - cursor,
                        )
                    {
                        cursor = sub_end;
                        continue;
                    }
                    let sub_payload = load_tree_payload(view, &entry.oid)?;
                    descend = Some((next_offset, sub_payload, path_buf.len(), sub_end));
                    break;
                }

                while cursor < frame_hi && stage_zero[cursor].path.as_str() < path_buf.as_str() {
                    if path_matches_pathspecs(&stage_zero[cursor].path, pathspecs) {
                        push_staged_status(&mut entries, &stage_zero[cursor].path, CODE_ADDED);
                        has_added = true;
                    }
                    cursor += 1;
                }
                match stage_zero.get(cursor).filter(|_| cursor < frame_hi) {
                    Some(staged) if staged.path.as_str() == path_buf.as_str() => {
                        if (entry.oid != staged.oid || entry.mode.to_u32() != staged.mode.to_u32())
                            && path_matches_pathspecs(&staged.path, pathspecs)
                        {
                            push_staged_status(&mut entries, &staged.path, CODE_MODIFIED);
                        }
                        cursor += 1;
                    }
                    _ => {
                        if path_matches_pathspecs(&path_buf, pathspecs) {
                            push_staged_status(&mut entries, &path_buf, CODE_DELETED);
                            deleted_entries.insert(
                                path_buf.clone(),
                                TreeEntry {
                                    mode: entry.mode,
                                    oid: entry.oid,
                                },
                            );
                        }
                    }
                }
            }
            descend
        };
        match next_descend {
            Some((next_offset, sub_payload, child_prefix_len, sub_end)) => {
                frame.offset = next_offset;
                stack.push(frame);
                stack.push(StreamTreeFrame {
                    payload: sub_payload,
                    offset: 0,
                    prefix_len: child_prefix_len,
                    hi: sub_end,
                });
            }
            None => {
                while cursor < frame_hi {
                    if path_matches_pathspecs(&stage_zero[cursor].path, pathspecs) {
                        push_staged_status(&mut entries, &stage_zero[cursor].path, CODE_ADDED);
                        has_added = true;
                    }
                    cursor += 1;
                }
            }
        }
    }

    if has_added && !deleted_entries.is_empty() {
        detect_staged_renames_slice(view, stage_zero, &deleted_entries, &mut entries)?;
    }
    Ok(entries)
}

/// Merges conflict stage records matching `pathspecs` into the accumulated status changes map.
fn merge_conflict_entries(
    index: &StagingIndex,
    pathspecs: &[String],
    changes: &mut BTreeMap<String, StatusEntry>,
) {
    for (path, entry) in conflict_entries(index) {
        if path_matches_pathspecs(&path, pathspecs) {
            changes.insert(path, entry);
        }
    }
}

/// Builds the complete status report for `view`, including untracked files (`-unormal`).
pub fn collect_status(view: &RepoView) -> FractalResult<Vec<StatusEntry>> {
    collect_status_entries_with_options(view, &StatusOptions::default())
}

/// Builds the status report for `view`, optionally skipping untracked worktree discovery.
pub fn collect_status_with_untracked(
    view: &RepoView,
    include_untracked: bool,
) -> FractalResult<Vec<StatusEntry>> {
    let options = StatusOptions {
        untracked: if include_untracked {
            UntrackedMode::Normal
        } else {
            UntrackedMode::No
        },
        pathspecs: Vec::new(),
    };
    collect_status_entries_with_options(view, &options)
}

/// Builds the status report for `view` honoring `StatusOptions` (untracked mode & pathspecs).
///
/// Integrates `worktree.txw` (`TREE` cache-tree + `UNTR` cache), daemon FSMonitor incremental
/// deltas, streaming O(1)-RAM hashing, parallel `NeedsHash`, and non-blocking `INDX` stat refresh.
pub fn collect_status_entries_with_options(
    view: &RepoView,
    options: &StatusOptions,
) -> FractalResult<Vec<StatusEntry>> {
    let index = resolve_status_index(view)?;
    let mut stage_zero: Vec<&IndexEntry> = index.entries_at_stage(IndexStage::Normal).collect();
    if !stage_zero
        .windows(2)
        .all(|pair| pair[0].path <= pair[1].path)
    {
        stage_zero.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    }

    let index_fp = compute_stage_zero_fingerprint(&stage_zero, &[]);
    let prev_sidecar = load_sidecar(view, &index_fp);
    let cached_tree_ref = prev_sidecar
        .as_ref()
        .and_then(|sidecar| sidecar.cache_tree.as_ref());

    let mut changes =
        compare_head_tree_to_index_slice(view, &stage_zero, cached_tree_ref, &options.pathspecs)?;

    let has_conflicts = stage_zero.len() < index.entries().len();
    let prev_instance_id = prev_sidecar.as_ref().map_or(0, |s| s.monitor_instance_id);
    let prev_epoch = prev_sidecar.as_ref().map_or(0, |s| s.last_fsmonitor_epoch);
    let fsmon_delta = try_query_daemon_fsmonitor(view.git_dir(), prev_instance_id, prev_epoch);
    let prev_untr = prev_sidecar
        .as_ref()
        .and_then(|sidecar| sidecar.untracked_cache.as_ref());
    let stat_cfg = stat_probe_config(view);
    let global_exclude_hash = compute_global_exclude_hash(view, stat_cfg.trust_ctime);

    let fsmon_gate = FsMonitorGate {
        work_root: view.work_root(),
        options,
        has_conflicts,
        prev_instance_id,
        prev_epoch,
        delta: fsmon_delta.as_ref(),
        prev_untr,
        global_exclude_hash,
    };
    let pass = if can_use_fsmonitor_fast_path(&fsmon_gate) {
        match (fsmon_delta.as_ref(), prev_untr) {
            (Some(delta), Some(untr)) => run_fsmonitor_fast_pass(
                view,
                &stage_zero,
                options,
                stat_cfg,
                delta,
                untr,
                global_exclude_hash,
            )?,
            _ => run_standard_worktree_pass(
                view,
                &index,
                &stage_zero,
                options,
                stat_cfg,
                prev_untr,
                global_exclude_hash,
            )?,
        }
    } else {
        run_standard_worktree_pass(
            view,
            &index,
            &stage_zero,
            options,
            stat_cfg,
            prev_untr,
            global_exclude_hash,
        )?
    };

    let worktree_dirty_count = pass.worktree_entries.len();
    for (path, entry) in pass.worktree_entries {
        merge_side(&mut changes, path, entry);
    }
    if has_conflicts {
        merge_conflict_entries(&index, &options.pathspecs, &mut changes);
    }

    let did_refresh = if pass.refreshed_clean.is_empty() {
        false
    } else {
        try_refresh_index_stats(view, &pass.refreshed_clean).unwrap_or(false)
    };
    let saved_fp = if did_refresh {
        compute_stage_zero_fingerprint(&stage_zero, &pass.refreshed_clean)
    } else {
        index_fp
    };

    let next_cache_tree = match cached_tree_ref.filter(|node| node.is_valid()) {
        Some(existing) => existing.clone(),
        None => build_cache_tree_from_stage_zero(&stage_zero),
    };
    let next_untr = pass.next_untr.or_else(|| prev_untr.cloned());
    let can_anchor_fsmonitor = worktree_dirty_count == 0
        && options.untracked == UntrackedMode::Normal
        && options.pathspecs.is_empty()
        && !has_conflicts
        && next_untr.is_some();
    let (next_instance_id, next_epoch) = if can_anchor_fsmonitor {
        fsmon_delta
            .as_ref()
            .filter(|delta| delta.active)
            .map_or((0, 0), |delta| {
                (delta.monitor_instance_id, delta.current_epoch)
            })
    } else {
        (0, 0)
    };
    let next_sidecar = WorktreeSidecarCache {
        bound_index_fingerprint: saved_fp,
        monitor_instance_id: next_instance_id,
        last_fsmonitor_epoch: next_epoch,
        cache_tree: Some(next_cache_tree),
        untracked_cache: next_untr,
    };
    if prev_sidecar.as_ref() != Some(&next_sidecar) {
        save_sidecar_best_effort(view, &next_sidecar);
    }

    let mut ordered: Vec<StatusEntry> = changes.into_values().collect();
    ordered.extend(pass.untracked_entries);
    Ok(ordered)
}

/// Merges one worktree-side comparison into the accumulated map.
pub fn merge_side(all: &mut BTreeMap<String, StatusEntry>, path: String, entry: StatusEntry) {
    match all.get_mut(&path) {
        Some(existing) => {
            existing.worktree_code = entry.worktree_code;
        }
        None => {
            all.insert(path, entry);
        }
    }
}

/// Builds stage-0 path -> entry map for callers that inspect indexed OIDs by path.
#[cfg(test)]
pub fn stage_zero_map(index: &StagingIndex) -> BTreeMap<String, IndexEntry> {
    index
        .entries_at_stage(IndexStage::Normal)
        .map(|entry| (entry.path.clone(), entry.clone()))
        .collect()
}

/// Classifies every path as staged-added, staged-modified, or staged-deleted.
#[cfg(test)]
pub fn classify_staged(
    index: &StagingIndex,
    head_tree: &BTreeMap<String, TreeEntry>,
) -> BTreeMap<String, StatusEntry> {
    let staged = stage_zero_map(index);
    classify_staged_from_map(&staged, head_tree)
}

/// Classifies from a pre-computed stage-0 map without loop transient allocations.
#[cfg(test)]
pub fn classify_staged_from_map(
    staged: &BTreeMap<String, IndexEntry>,
    head_tree: &BTreeMap<String, TreeEntry>,
) -> BTreeMap<String, StatusEntry> {
    let mut entries = BTreeMap::new();

    let added_and_modified: Vec<(String, StatusEntry)> = staged
        .iter()
        .filter_map(|(path, entry)| match head_tree.get(path) {
            None => Some((
                path.clone(),
                StatusEntry::new(CODE_ADDED, CODE_UNCHANGED, path),
            )),
            Some(existing)
                if existing.oid != entry.oid || existing.mode.to_u32() != entry.mode.to_u32() =>
            {
                Some((
                    path.clone(),
                    StatusEntry::new(CODE_MODIFIED, CODE_UNCHANGED, path),
                ))
            }
            Some(_) => None,
        })
        .collect();

    let deleted: Vec<(String, StatusEntry)> = head_tree
        .keys()
        .filter(|path| !staged.contains_key(*path))
        .map(|path| {
            (
                path.clone(),
                StatusEntry::new(CODE_DELETED, CODE_UNCHANGED, path),
            )
        })
        .collect();

    entries.extend(added_and_modified);
    entries.extend(deleted);
    entries
}

fn collect_candidate_blobs(
    view: &RepoView,
    paths: &[String],
    lookup: impl Fn(&str) -> Option<TreeEntry>,
) -> FractalResult<Vec<SideBlob>> {
    paths
        .iter()
        .filter_map(|path| {
            let entry = lookup(path)?;
            let payload = match view.payload_for(entry.mode, &entry.oid) {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(SideBlob {
                path: path.clone(),
                entry,
                payload,
            }))
        })
        .collect()
}

/// Replaces staged deletion/addition pairs that are the same file with one `R` record.
fn detect_staged_renames_slice(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    head_tree: &BTreeMap<String, TreeEntry>,
    entries: &mut BTreeMap<String, StatusEntry>,
) -> FractalResult<()> {
    let deleted: Vec<String> = entries
        .values()
        .filter(|e| e.index_code == CODE_DELETED)
        .map(|e| e.path.clone())
        .collect();
    let added: Vec<String> = entries
        .values()
        .filter(|e| e.index_code == CODE_ADDED)
        .map(|e| e.path.clone())
        .collect();
    if deleted.is_empty() || added.is_empty() {
        return Ok(());
    }

    let sources = collect_candidate_blobs(view, &deleted, |p| head_tree.get(p).copied())?;
    let dests = collect_candidate_blobs(view, &added, |p| {
        stage_zero
            .binary_search_by(|entry| entry.path.as_str().cmp(p))
            .ok()
            .map(|pos| TreeEntry {
                mode: stage_zero[pos].mode,
                oid: stage_zero[pos].oid,
            })
    })?;

    let source_refs: Vec<BlobRef<'_>> = sources
        .iter()
        .map(|blob| BlobRef {
            path: &blob.path,
            mode: blob.entry.mode,
            oid: blob.entry.oid,
            payload: &blob.payload,
        })
        .collect();
    let dest_refs: Vec<BlobRef<'_>> = dests
        .iter()
        .map(|blob| BlobRef {
            path: &blob.path,
            mode: blob.entry.mode,
            oid: blob.entry.oid,
            payload: &blob.payload,
        })
        .collect();

    let hits = detect_renames(&source_refs, &dest_refs);
    apply_rename_pairs(&hits, &sources, &dests, entries);
    Ok(())
}

fn apply_rename_pairs(
    hits: &[Option<fg_algorithms::RenameHit>],
    sources: &[SideBlob],
    dests: &[SideBlob],
    entries: &mut BTreeMap<String, StatusEntry>,
) {
    let renames: Vec<(String, String, StatusEntry)> = hits
        .iter()
        .enumerate()
        .filter_map(|(dest_index, hit)| {
            let found = hit.as_ref()?;
            let source = &sources[found.source];
            let dest = &dests[dest_index];
            Some((
                source.path.clone(),
                dest.path.clone(),
                StatusEntry::with_rename(
                    CODE_RENAMED,
                    CODE_UNCHANGED,
                    &dest.path,
                    &source.path,
                    found.score,
                ),
            ))
        })
        .collect();

    for (old_path, new_path, entry) in renames {
        entries.remove(&old_path);
        entries.insert(new_path, entry);
    }
}

/// Builds one entry per conflicted path.
fn conflict_entries(index: &StagingIndex) -> BTreeMap<String, StatusEntry> {
    let mut by_path: BTreeMap<&str, BTreeSet<u8>> = BTreeMap::new();
    for entry in index.entries() {
        if entry.stage != IndexStage::Normal {
            by_path
                .entry(entry.path.as_str())
                .or_default()
                .insert(entry.stage.to_u8());
        }
    }

    by_path
        .into_iter()
        .map(|(path, stages)| {
            let (index_code, worktree_code) = conflict_code(&stages);
            (
                path.to_string(),
                StatusEntry::new(index_code, worktree_code, path),
            )
        })
        .collect()
}

/// Maps the set of occupied stages onto Git's two-letter conflict code.
pub fn conflict_code(stages: &BTreeSet<u8>) -> (char, char) {
    let has_base = stages.contains(&STAGE_BASE);
    let has_ours = stages.contains(&STAGE_OURS);
    let has_theirs = stages.contains(&STAGE_THEIRS);
    match (has_base, has_ours, has_theirs) {
        (true, false, false) => ('D', 'D'),
        (false, true, true) => ('A', 'A'),
        (true, true, false) => ('U', 'D'),
        (true, false, true) => ('D', 'U'),
        (false, true, false) => ('A', 'U'),
        (false, false, true) => ('U', 'A'),
        _ => ('U', 'U'),
    }
}

#[cfg(test)]
#[path = "status_collect_tests.rs"]
mod tests;
