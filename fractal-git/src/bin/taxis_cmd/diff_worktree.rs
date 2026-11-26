//! Module: taxis_cmd::diff_worktree — Fast Worktree & Zero-Copy Revision Diff Paths
//! File Path: src/bin/taxis_cmd/diff_worktree.rs
//! Architecture Role: Implements single-stat parallel worktree-vs-index diffing and zero-copy
//!   `GitTreeRef` cursor comparison for `--quiet` revision probes.
//! Dependencies & Triggers: Called by `taxis_cmd::diff::collect_comparisons`.
//! Responsibilities: Eliminate duplicate `stat` syscalls and unnecessary snapshot map clones.

use std::path::Path;

use fg_algorithms::diff::{TreeDiff, TreeDiffState};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{compute_object_oid, FileMode, IndexStage, ObjectKind, Oid};
use fg_index::AttributeSet;
use fg_object::GitTreeRef;

use super::checkout::plan_worktree_path;
use super::diff::{DiffRequest, FileComparison};
use super::repo_view::RepoView;
use super::status_collect::{
    collect_stat_candidates, entry_is_racy_nanos, has_symlink_ancestor, is_missing_or_not_dir,
    StatProbeOutcome,
};

const SMALL_DIFF_DIRECT_READ_BYTES: u64 = 1024 * 1024;

fn is_missing_worktree_io(work_root: &Path, rel_path: &str, err: &std::io::Error) -> bool {
    is_missing_or_not_dir(err)
        || err.kind() == std::io::ErrorKind::IsADirectory
        || work_root.join(rel_path).is_dir()
}

fn push_deleted_worktree_cmp(
    view: &RepoView,
    staged: &fg_index::IndexEntry,
    skip_payload: bool,
    comparisons: &mut Vec<FileComparison>,
) -> FractalResult<()> {
    let old_text = if skip_payload {
        Some(Vec::new())
    } else {
        Some(view.payload_for(staged.mode, &staged.oid)?)
    };
    comparisons.push(make_worktree_cmp(
        &staged.path,
        old_text,
        None,
        Some(staged.mode),
        None,
    ));
    Ok(())
}

fn push_modified_metadata_cmp(
    path: &str,
    modes: (FileMode, FileMode),
    comparisons: &mut Vec<FileComparison>,
) {
    comparisons.push(make_worktree_cmp(
        path,
        Some(Vec::new()),
        Some(Vec::new()),
        Some(modes.0),
        Some(modes.1),
    ));
}

/// Fast worktree-vs-index diff using single-stat `lstat` probing and lazy ancestor-only
/// `.gitattributes` loading without duplicate `stat` syscalls or temporary `Snapshot` maps.
pub(super) fn collect_worktree_comparisons(
    view: &RepoView,
    request: &DiffRequest,
) -> FractalResult<Vec<FileComparison>> {
    let Some(index) = view.index_cow()? else {
        return Ok(Vec::new());
    };
    let stage_zero: Vec<&fg_index::IndexEntry> = index
        .entries_at_stage(IndexStage::Normal)
        .filter(|entry| {
            entry.mode != FileMode::Gitlink
                && (request.pathspecs.is_empty()
                    || super::path_filter::matches_any_pathspec(&entry.path, &request.pathspecs))
        })
        .collect();
    if stage_zero.is_empty() {
        return Ok(Vec::new());
    }

    let candidates = collect_stat_candidates(view, &stage_zero)?;
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let dirty_paths: Vec<&str> = candidates
        .iter()
        .filter(|(_, outcome)| {
            matches!(
                outcome,
                StatProbeOutcome::Modified(_) | StatProbeOutcome::NeedsHash(_, _)
            )
        })
        .map(|(idx, _)| stage_zero[*idx].path.as_str())
        .collect();
    let attributes = if dirty_paths.is_empty() {
        AttributeSet::default()
    } else {
        AttributeSet::load_for_paths(view.git_dir(), view.work_root(), dirty_paths)?
    };

    let mut comparisons = Vec::with_capacity(candidates.len());
    let quiet_probe = request.quiet && !request.ast_summary && !request.json_mode;
    let metadata_only = (request.name_only || request.name_status)
        && !request.ast_summary
        && !request.stat_only
        && !request.json_mode;
    let skip_payload = quiet_probe || metadata_only;
    let index_timestamp = view.index_file_timestamp_nanos();
    for (idx, outcome) in candidates {
        let staged = stage_zero[idx];
        if request
            .slice
            .as_ref()
            .is_some_and(|slice| !slice.admits(&staged.path))
        {
            continue;
        }
        match outcome {
            StatProbeOutcome::Clean => {}
            StatProbeOutcome::IoError(io_err) => return Err(FractalError::Io(io_err)),
            StatProbeOutcome::Missing => {
                push_deleted_worktree_cmp(view, staged, skip_payload, &mut comparisons)?;
                if quiet_probe {
                    return Ok(comparisons);
                }
            }
            StatProbeOutcome::Modified(mode) | StatProbeOutcome::NeedsHash(mode, _) => {
                plan_worktree_path(view.work_root(), &staged.path)
                    .map_err(FractalError::PolicyViolation)?;
                if has_symlink_ancestor(view.work_root(), &staged.path) {
                    push_deleted_worktree_cmp(view, staged, skip_payload, &mut comparisons)?;
                    if quiet_probe {
                        return Ok(comparisons);
                    }
                    continue;
                }
                let direct_small_read = !skip_payload
                    && !request.stat_only
                    && matches!(
                        outcome,
                        StatProbeOutcome::NeedsHash(_, live_stat)
                            if live_stat.size <= SMALL_DIFF_DIRECT_READ_BYTES
                                && !entry_is_racy_nanos(staged, index_timestamp)
                    );
                if !direct_small_read {
                    let streamed_oid = match view.worktree_blob_oid_streaming(
                        &staged.path,
                        mode,
                        Some(&staged.oid),
                        &attributes,
                    ) {
                        Ok(oid) => oid,
                        Err(FractalError::Io(err))
                            if is_missing_worktree_io(view.work_root(), &staged.path, &err) =>
                        {
                            push_deleted_worktree_cmp(
                                view,
                                staged,
                                skip_payload,
                                &mut comparisons,
                            )?;
                            if quiet_probe {
                                return Ok(comparisons);
                            }
                            continue;
                        }
                        Err(err) => return Err(err),
                    };
                    if mode == staged.mode && streamed_oid == staged.oid {
                        continue;
                    }
                    if quiet_probe {
                        push_modified_metadata_cmp(
                            &staged.path,
                            (staged.mode, mode),
                            &mut comparisons,
                        );
                        return Ok(comparisons);
                    }
                    if metadata_only {
                        push_modified_metadata_cmp(
                            &staged.path,
                            (staged.mode, mode),
                            &mut comparisons,
                        );
                        continue;
                    }
                }
                let payload =
                    match view.worktree_payload(&staged.path, mode, Some(&staged.oid), &attributes)
                    {
                        Ok(bytes) => bytes,
                        Err(FractalError::Io(err))
                            if is_missing_worktree_io(view.work_root(), &staged.path, &err) =>
                        {
                            push_deleted_worktree_cmp(
                                view,
                                staged,
                                skip_payload,
                                &mut comparisons,
                            )?;
                            continue;
                        }
                        Err(err) => return Err(err),
                    };
                let computed = compute_object_oid(ObjectKind::Blob, &payload);
                if mode == staged.mode && computed == staged.oid {
                    continue;
                }
                let old_text = if computed == staged.oid {
                    Some(payload.clone())
                } else {
                    Some(view.payload_for(staged.mode, &staged.oid)?)
                };
                comparisons.push(make_worktree_cmp(
                    &staged.path,
                    old_text,
                    Some(payload),
                    Some(staged.mode),
                    Some(mode),
                ));
            }
        }
    }
    comparisons.sort_by(|left, right| left.new_path.cmp(&right.new_path));
    Ok(comparisons)
}

/// Zero-copy `GitTreeRef` existence check for `--quiet` revision diffs without blob reads.
pub(super) fn try_quiet_revision_diff(
    view: &RepoView,
    request: &DiffRequest,
    left_tree: Option<Oid>,
    right_tree: Option<Oid>,
) -> FractalResult<Vec<FileComparison>> {
    let left_obj = left_tree.map(|oid| view.object(&oid)).transpose()?;
    let right_obj = right_tree.map(|oid| view.object(&oid)).transpose()?;
    let mut state = TreeDiffState::new();
    let mut lookup = |oid: &Oid| view.object(oid).ok().map(|obj| obj.payload);
    TreeDiff::try_compare_canonical_tree_refs(
        left_obj
            .as_ref()
            .zip(left_tree.as_ref())
            .map(|(obj, oid)| (oid, GitTreeRef::from_bytes(&obj.payload))),
        right_obj
            .as_ref()
            .zip(right_tree.as_ref())
            .map(|(obj, oid)| (oid, GitTreeRef::from_bytes(&obj.payload))),
        &mut lookup,
        &mut state,
    )?;
    let changed = state.changes.into_iter().find(|entry| {
        (request.pathspecs.is_empty()
            || super::path_filter::matches_any_pathspec(&entry.path, &request.pathspecs))
            && request
                .slice
                .as_ref()
                .is_none_or(|slice| slice.admits(&entry.path))
    });
    Ok(changed
        .map(|entry| vec![make_worktree_cmp(&entry.path, None, None, None, None)])
        .unwrap_or_default())
}

fn make_worktree_cmp(
    path: &str,
    old_text: Option<Vec<u8>>,
    new_text: Option<Vec<u8>>,
    old_mode: Option<FileMode>,
    new_mode: Option<FileMode>,
) -> FileComparison {
    FileComparison {
        old_path: path.to_owned(),
        new_path: path.to_owned(),
        old_text,
        new_text,
        old_mode,
        new_mode,
        score: None,
    }
}
