//! Module: taxis_cmd::status_collect — Status Comparison and Collection Engine
//! File Path: src/bin/taxis_cmd/status_collect.rs
//! Architecture Role: Compares `HEAD`, index, and worktree to produce the three-way status model.
//! Dependencies & Triggers: Dispatched by `status::handle_status`, `checkout`, and `stash`.
//! Responsibilities: Tree flattening, staged/unstaged classification, rename detection,
//!   and merge-conflict mapping.
//! Exit Semantics & Design Rationale:
//!   - Decoupled from CLI rendering to keep comparison performance and formatting separate.
//!   - Pre-allocated functional collectors eliminate transient heap churn in hot loops.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use fg_algorithms::{detect_renames, BlobRef};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{compute_object_oid, FileMode, IndexStage, ObjectKind};
use fg_index::{AttributeSet, GitIndex, IgnoreMatcher, IndexEntry};

use super::repo_view::RepoView;
use super::status::{
    StatusEntry, CODE_ADDED, CODE_DELETED, CODE_MODIFIED, CODE_RENAMED, CODE_UNCHANGED,
};
use super::status_untracked::find_untracked;
use super::tree_view::{
    entry_is_racy, flatten_commit_tree, mtime_matches, stat_cache_trusted, worktree_mode, SideBlob,
    TreeEntry,
};

const ABSENT_PATH: &str = "<absent>";
const DIRC_MAGIC: &[u8; 4] = b"DIRC";
const EMPTY_INDEX_CAPACITY: usize = 32;

const STAGE_BASE: u8 = 1;
const STAGE_OURS: u8 = 2;
const STAGE_THEIRS: u8 = 3;

const PARALLEL_STAT_THRESHOLD: usize = 128;
const MAX_STAT_WORKERS: usize = 4;

/// Resolves the repository index or produces an empty placeholder.
fn resolve_status_index(view: &RepoView) -> FractalResult<GitIndex> {
    match view.index()? {
        Some(loaded) => Ok(loaded),
        None => GitIndex::parse(empty_index_bytes(), PathBuf::from(ABSENT_PATH)),
    }
}

/// Resolves and flattens the commit tree at HEAD (falling back to effective cell HEAD).
fn resolve_head_tree(view: &RepoView) -> FractalResult<BTreeMap<String, TreeEntry>> {
    match view.effective_head_commit()? {
        Some((_, commit)) => flatten_commit_tree(view, &commit),
        None => Ok(BTreeMap::new()),
    }
}

/// Verifies in O(1) whether the index matches `HEAD` via the DIRC `TREE` cache-tree extension.
fn index_matches_head_via_cache_tree(view: &RepoView, index: &GitIndex) -> bool {
    let Some((covered, cached_root_oid)) = index.cache_tree_root() else {
        return false;
    };
    if covered != index.entries().len()
        || index
            .entries()
            .iter()
            .any(|entry| entry.stage != IndexStage::Normal || entry.intent_to_add)
    {
        return false;
    }
    let Ok(Some((_, head_commit))) = view.effective_head_commit() else {
        return false;
    };
    let Ok(commit_object) = view.object(&head_commit) else {
        return false;
    };
    let Ok(commit_ref) = fg_object::GitCommitRef::parse(&commit_object.payload) else {
        return false;
    };
    *commit_ref.tree_oid() == cached_root_oid
}

/// Merges worktree changes into the accumulated status changes map.
fn merge_worktree_changes(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
    changes: &mut BTreeMap<String, StatusEntry>,
) -> FractalResult<()> {
    for (path, entry) in compare_worktree_to_index_slice(view, stage_zero)? {
        merge_side(changes, path, entry);
    }
    Ok(())
}

/// Merges conflict stage records into the accumulated status changes map.
fn merge_conflict_entries(index: &GitIndex, changes: &mut BTreeMap<String, StatusEntry>) {
    for (path, entry) in conflict_entries(index) {
        changes.insert(path, entry);
    }
}

/// Builds the complete status report for `view`, including untracked files.
pub fn collect_status(view: &RepoView) -> FractalResult<Vec<StatusEntry>> {
    collect_status_with_untracked(view, true)
}

/// Builds the status report for `view`, optionally skipping untracked worktree discovery.
pub fn collect_status_with_untracked(
    view: &RepoView,
    include_untracked: bool,
) -> FractalResult<Vec<StatusEntry>> {
    let index = resolve_status_index(view)?;

    let stage_zero: Vec<&IndexEntry> = index.entries_at_stage(IndexStage::Normal).collect();
    let mut changes = if index_matches_head_via_cache_tree(view, &index) {
        BTreeMap::new()
    } else {
        let head_tree = resolve_head_tree(view)?;
        let index_map = stage_zero_map(&index);
        compare_index_to_head(view, &index_map, &head_tree)?
    };

    merge_worktree_changes(view, &stage_zero, &mut changes)?;
    merge_conflict_entries(&index, &mut changes);

    let mut ordered: Vec<StatusEntry> = changes.into_values().collect();
    if include_untracked {
        let mut tracked: Vec<&str> = index
            .entries()
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        if !tracked.windows(2).all(|pair| pair[0] <= pair[1]) {
            tracked.sort_unstable();
        }
        let root_matcher = IgnoreMatcher::load_root(view.git_dir(), view.work_root())?;
        ordered.extend(find_untracked(view, &tracked, &root_matcher)?.into_values());
    }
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

/// Produces the bytes of an index with zero entries.
pub fn empty_index_bytes() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(EMPTY_INDEX_CAPACITY);
    bytes.extend_from_slice(DIRC_MAGIC);
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(&[0u8; 20]);
    bytes
}

/// Keeps only stage-0 entries, the ones a worktree comparison can use.
pub fn stage_zero_map(index: &GitIndex) -> BTreeMap<String, IndexEntry> {
    index
        .entries_at_stage(IndexStage::Normal)
        .map(|entry| (entry.path.clone(), entry.clone()))
        .collect()
}

/// Compares the index against the `HEAD` tree, then folds rename pairs into single records.
fn compare_index_to_head(
    view: &RepoView,
    index_map: &BTreeMap<String, IndexEntry>,
    head_tree: &BTreeMap<String, TreeEntry>,
) -> FractalResult<BTreeMap<String, StatusEntry>> {
    let mut entries = classify_staged_from_map(index_map, head_tree);
    detect_staged_renames(view, index_map, head_tree, &mut entries)?;
    Ok(entries)
}

/// Classifies every path as staged-added, staged-modified, or staged-deleted.
#[cfg(test)]
pub fn classify_staged(
    index: &GitIndex,
    head_tree: &BTreeMap<String, TreeEntry>,
) -> BTreeMap<String, StatusEntry> {
    let staged = stage_zero_map(index);
    classify_staged_from_map(&staged, head_tree)
}

/// Classifies from a pre-computed stage-0 map without loop transient allocations.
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
fn detect_staged_renames(
    view: &RepoView,
    staged: &BTreeMap<String, IndexEntry>,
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
        staged.get(p).map(|f| TreeEntry {
            mode: f.mode,
            oid: f.oid,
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

pub(super) enum StatProbeOutcome {
    Clean,
    Missing,
    Modified,
    NeedsHash,
    IoError(std::io::Error),
}

fn probe_worktree_stat(
    work_root: &std::path::Path,
    staged: &IndexEntry,
    trust_exec: bool,
    index_timestamp: Option<u64>,
) -> StatProbeOutcome {
    if staged.mode == FileMode::Gitlink {
        return StatProbeOutcome::Clean;
    }
    let absolute = work_root.join(&staged.path);
    let metadata = match fs::symlink_metadata(&absolute) {
        Ok(found) => found,
        Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => {
            return StatProbeOutcome::Missing;
        }
        Err(io_err) => return StatProbeOutcome::IoError(io_err),
    };
    let mode_changed = worktree_mode(&metadata, staged.mode, trust_exec) != staged.mode;
    if mode_changed {
        return StatProbeOutcome::Modified;
    }
    if stat_cache_trusted(staged, &metadata, index_timestamp) {
        return StatProbeOutcome::Clean;
    }
    if metadata.len() != u64::from(staged.size) && staged.size != 0 {
        return StatProbeOutcome::Modified;
    }
    if metadata.len() == u64::from(staged.size)
        && mtime_matches(staged, &metadata)
        && !entry_is_racy(staged, index_timestamp)
    {
        return StatProbeOutcome::Clean;
    }
    StatProbeOutcome::NeedsHash
}

fn probe_chunk_candidates(
    work_root: &std::path::Path,
    chunk: &[&IndexEntry],
    base_offset: usize,
    trust_exec: bool,
    index_timestamp: Option<u64>,
) -> Vec<(usize, StatProbeOutcome)> {
    let mut candidates = Vec::new();
    for (local_idx, staged) in chunk.iter().enumerate() {
        let outcome = probe_worktree_stat(work_root, staged, trust_exec, index_timestamp);
        if !matches!(outcome, StatProbeOutcome::Clean) {
            candidates.push((base_offset + local_idx, outcome));
        }
    }
    candidates
}

pub(super) fn collect_stat_candidates(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
) -> Vec<(usize, StatProbeOutcome)> {
    let work_root = view.work_root();
    let trust_exec = view.config().trust_executable_bit();
    let index_timestamp = view.index_file_timestamp();
    let workers = if stage_zero.len() >= PARALLEL_STAT_THRESHOLD {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, MAX_STAT_WORKERS)
    } else {
        1
    };
    if workers <= 1 {
        return probe_chunk_candidates(work_root, stage_zero, 0, trust_exec, index_timestamp);
    }

    let chunk_size = stage_zero.len().div_ceil(workers);
    let mut per_worker: Vec<Vec<(usize, StatProbeOutcome)>> = Vec::with_capacity(workers);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for (chunk_idx, chunk) in stage_zero.chunks(chunk_size).enumerate() {
            let base_offset = chunk_idx * chunk_size;
            handles.push(scope.spawn(move || {
                probe_chunk_candidates(work_root, chunk, base_offset, trust_exec, index_timestamp)
            }));
        }
        for handle in handles {
            if let Ok(found) = handle.join() {
                per_worker.push(found);
            }
        }
    });
    let mut merged = Vec::new();
    for part in per_worker {
        merged.extend(part);
    }
    merged
}

/// Compares the worktree against stage-0 index entries using parallel `lstat` probing and lazy
/// ancestor-only loading for `.gitattributes` and `.gitignore`.
fn compare_worktree_to_index_slice(
    view: &RepoView,
    stage_zero: &[&IndexEntry],
) -> FractalResult<BTreeMap<String, StatusEntry>> {
    let candidates = collect_stat_candidates(view, stage_zero);
    if candidates.is_empty() {
        return Ok(BTreeMap::new());
    }

    let missing_paths: Vec<&str> = candidates
        .iter()
        .filter(|(_, outcome)| matches!(outcome, StatProbeOutcome::Missing))
        .map(|(idx, _)| stage_zero[*idx].path.as_str())
        .collect();
    let lazy_matcher = if missing_paths.is_empty() {
        None
    } else {
        Some(IgnoreMatcher::load_for_paths(
            view.git_dir(),
            view.work_root(),
            missing_paths,
        )?)
    };

    let hash_paths: Vec<&str> = candidates
        .iter()
        .filter(|(_, outcome)| matches!(outcome, StatProbeOutcome::NeedsHash))
        .map(|(idx, _)| stage_zero[*idx].path.as_str())
        .collect();
    let lazy_attributes = if hash_paths.is_empty() {
        None
    } else {
        Some(AttributeSet::load_for_paths(
            view.git_dir(),
            view.work_root(),
            hash_paths,
        )?)
    };

    let mut results = BTreeMap::new();
    for (idx, outcome) in candidates {
        let staged = stage_zero[idx];
        match outcome {
            StatProbeOutcome::Clean => {}
            StatProbeOutcome::IoError(io_err) => return Err(FractalError::Io(io_err)),
            StatProbeOutcome::Missing => {
                let ignored = lazy_matcher
                    .as_ref()
                    .is_some_and(|matcher| matcher.is_ignored(&staged.path, false));
                if !ignored {
                    results.insert(
                        staged.path.clone(),
                        StatusEntry::new(CODE_UNCHANGED, CODE_DELETED, &staged.path),
                    );
                }
            }
            StatProbeOutcome::Modified => {
                results.insert(
                    staged.path.clone(),
                    StatusEntry::new(CODE_UNCHANGED, CODE_MODIFIED, &staged.path),
                );
            }
            StatProbeOutcome::NeedsHash => {
                if let Some(attributes) = lazy_attributes.as_ref() {
                    if !hash_matches(view, staged, attributes)? {
                        results.insert(
                            staged.path.clone(),
                            StatusEntry::new(CODE_UNCHANGED, CODE_MODIFIED, &staged.path),
                        );
                    }
                }
            }
        }
    }
    Ok(results)
}

/// Reports whether a worktree file still hashes to the staged id.
fn hash_matches(
    view: &RepoView,
    staged: &IndexEntry,
    attributes: &AttributeSet,
) -> FractalResult<bool> {
    let payload =
        view.worktree_payload(&staged.path, staged.mode, Some(&staged.oid), attributes)?;
    Ok(compute_object_oid(ObjectKind::Blob, &payload) == staged.oid)
}

/// Builds one entry per conflicted path.
fn conflict_entries(index: &GitIndex) -> BTreeMap<String, StatusEntry> {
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
