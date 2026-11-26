//! Module: taxis_cmd::worktree_projection::scope — Active Worktree Scope & Staged Path Enforcer
//! File Path: src/bin/taxis_cmd/worktree_projection/scope.rs
//! Architecture Role: Resolves the active non-full worktree record for `add` / `commit` / `daemon`
//!   and enforces scope projection + native binary taxonomy rules on staged paths.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fg_core::models::{FileMode, IndexStage, ProjectionTier};
use fg_core::traits::OdbStore;
use fg_gate::WorktreeScopeInput;
use fg_index::IndexEntry;
use fg_native::WorktreeRecord;
use fg_storage::LooseOdb;
use fg_topology::ScopeProjection;

use super::super::native_index::StagingIndex;
use super::super::repo_view::RepoView;
use super::load_policy_taxonomy_and_limits;
use super::parent::load_common_wktr;

/// Binary sniff ceiling aligned with `gate_slice` and Git (`xdiff-interface.c`).
const BINARY_SNIFF_LIMIT: usize = 8000;

/// Inputs required to evaluate worktree scope projection and TOCTOU-safe blob taxonomy.
pub struct WorktreeScopeRequest<'a> {
    /// Active repository `.taxis` / `.git` metadata directory.
    pub git_dir: &'a Path,
    /// Root path of the working tree being inspected.
    pub work_root: &'a Path,
    /// Normalized repository-relative staged paths to validate.
    pub staged_files: &'a [String],
    /// Whether Strict governance rules apply to this evaluation.
    pub is_strict: bool,
    /// Permits empty staged path lists when operating on trunk (`--allow-empty`).
    pub allow_empty_on_trunk: bool,
    /// Optional pre-opened repository view for zero-reopen blob lookup.
    pub repo_view: Option<&'a RepoView>,
    /// Optional cached staging index avoiding redundant disk reads.
    pub cached_index: Option<&'a StagingIndex>,
    /// Optional preloaded staged blob contents keyed by repository-relative path.
    pub staged_blobs: Option<&'a BTreeMap<String, Vec<u8>>>,
}

/// Resolves the non-full [`WorktreeRecord`] owning `work_root` (or the current working directory).
#[must_use]
pub fn resolve_active_worktree_record(git_dir: &Path, work_root: &Path) -> Option<WorktreeRecord> {
    let wktr = load_common_wktr(git_dir)?;
    let common_dir = super::super::repo_view::resolve_common_dir(git_dir);
    let trunk_root = common_dir.parent()?;
    let canon_work = normalize_for_match(work_root);
    let canon_cwd = std::env::current_dir()
        .ok()
        .map(|cwd| normalize_for_match(&cwd));

    let mut best: Option<(usize, &WorktreeRecord)> = None;
    for rec in wktr.records() {
        if rec.is_full || rec.path.is_empty() {
            continue;
        }
        let rec_path = Path::new(&rec.path);
        let full_rec_path = if rec_path.is_absolute() {
            rec_path.to_path_buf()
        } else {
            trunk_root.join(rec_path)
        };
        let canon_rec = normalize_for_match(&full_rec_path);
        let matches_root = canon_work == canon_rec || canon_work.starts_with(&canon_rec);
        let matches_cwd = canon_cwd
            .as_ref()
            .is_some_and(|cwd| *cwd == canon_rec || cwd.starts_with(&canon_rec));
        if matches_root || matches_cwd {
            let depth = canon_rec.as_os_str().len();
            if best.is_none_or(|(prev_depth, _)| depth >= prev_depth) {
                best = Some((depth, rec));
            }
        }
    }
    best.map(|(_, rec)| rec.clone())
}

/// Builds a mandatory [`WorktreeScopeInput`] when executing inside an allocated non-full worktree
/// (or on trunk when staged paths exist and taxonomy checks apply), deriving file size and binary
/// classification from the staged ODB payload rather than mutable worktree disk state.
pub fn build_active_worktree_scope_input(
    req: &WorktreeScopeRequest<'_>,
) -> Option<WorktreeScopeInput> {
    let (taxonomy, _) = load_policy_taxonomy_and_limits(req.git_dir);
    let active_record = resolve_active_worktree_record(req.git_dir, req.work_root);

    if active_record.is_none() && req.allow_empty_on_trunk && req.staged_files.is_empty() {
        return None;
    }

    let (worktree_path, projection_tier, scope) = match active_record {
        Some(ref rec) => {
            let tier = rec.projection_tier.unwrap_or(ProjectionTier::SubAgent);
            let proj = ScopeProjection::scoped(rec.scopes.clone())
                .with_excludes(rec.exclude_patterns.clone());
            (rec.path.clone(), tier, proj)
        }
        None => (
            String::new(),
            ProjectionTier::SystemTrunk,
            ScopeProjection::full(),
        ),
    };

    let owned_index;
    let loaded_idx: Option<&StagingIndex> = match req.cached_index {
        Some(idx) => Some(idx),
        None => {
            owned_index = StagingIndex::load(req.git_dir).ok().flatten();
            owned_index.as_ref()
        }
    };
    let mut fallback_odb: Option<LooseOdb> = None;

    let mut staged_file_meta = Vec::with_capacity(req.staged_files.len());
    for rel_path in req.staged_files {
        if let Some((bytes_len, is_bin)) =
            inspect_staged_file_meta(req, (loaded_idx, &mut fallback_odb), rel_path)
        {
            push_file_meta(&mut staged_file_meta, (rel_path, bytes_len, is_bin));
        }
    }

    Some(WorktreeScopeInput {
        worktree_path,
        projection_tier,
        scope,
        staged_paths: req.staged_files.to_vec(),
        staged_file_meta,
        taxonomy,
        is_strict: req.is_strict,
    })
}

fn find_staged_entry<'a>(entries: &'a [IndexEntry], rel_path: &str) -> Option<&'a IndexEntry> {
    let pos = entries.partition_point(|entry| entry.path.as_str() < rel_path);
    entries[pos..]
        .iter()
        .take_while(|entry| entry.path.as_str() == rel_path)
        .find(|entry| entry.stage == IndexStage::Normal)
        .or_else(|| entries.get(pos).filter(|entry| entry.path == rel_path))
}

fn inspect_staged_file_meta(
    req: &WorktreeScopeRequest<'_>,
    index_and_odb: (Option<&StagingIndex>, &mut Option<LooseOdb>),
    rel_path: &str,
) -> Option<(u64, bool)> {
    if let Some(bytes) = req.staged_blobs.and_then(|blobs| blobs.get(rel_path)) {
        let is_bin = bytes.iter().take(BINARY_SNIFF_LIMIT).any(|&b| b == 0);
        return Some((bytes.len() as u64, is_bin));
    }

    let (loaded_idx, fallback_odb) = index_and_odb;
    if let Some(entry) = loaded_idx.and_then(|idx| find_staged_entry(idx.entries(), rel_path)) {
        if !matches!(entry.mode, FileMode::RegularFile | FileMode::ExecutableFile) {
            return Some((entry.size, false));
        }
        if let Some(view) = req.repo_view {
            if let Ok(Some((_, shared))) = view.object_shared(&entry.oid) {
                let is_bin = shared.iter().take(BINARY_SNIFF_LIMIT).any(|&b| b == 0);
                return Some((shared.len() as u64, is_bin));
            }
        }
        let odb = fallback_odb.get_or_insert_with(|| LooseOdb::new(req.git_dir));
        if let Ok(raw) = odb.read_object(&entry.oid) {
            if let Ok((_, body)) = fg_core::models::parse_loose_header(&raw) {
                let is_bin = body.iter().take(BINARY_SNIFF_LIMIT).any(|&b| b == 0);
                return Some((body.len() as u64, is_bin));
            }
        }
        return Some((entry.size, false));
    }

    if loaded_idx.is_none()
        && fg_core::safe_join(req.work_root, rel_path).is_ok_and(|path| path.is_file())
    {
        return Some(inspect_worktree_file_meta(req.work_root, rel_path));
    }
    None
}

/// Verifies explicitly staged CLI pathspecs fall inside active worktree scope and allowed taxonomy.
pub fn assert_paths_within_active_worktree(
    git_dir: &Path,
    work_root: &Path,
    rel_paths: &[&str],
    is_strict: bool,
) -> Result<(), String> {
    let active = resolve_active_worktree_record(git_dir, work_root);
    let (taxonomy, _) = load_policy_taxonomy_and_limits(git_dir);
    let hygiene_caps = super::super::pipeline_hooks::load_vault_hook_bundle(git_dir)
        .hygiene
        .unwrap_or_else(|| fg_core::models::HygieneProfile::Strict.default_capabilities());

    for raw in rel_paths {
        if let Some(ref rec) = active {
            if !rec.permits(raw) {
                return Err(format!(
                    "FGT-TOP-001: path '{raw}' is outside active worktree '{}' scope projection",
                    rec.path
                ));
            }
        }
        if is_strict {
            let (file_bytes, is_binary) = inspect_worktree_file_meta(work_root, raw);
            if fg_core::safe_join(work_root, raw).is_ok_and(|path| path.is_file()) {
                let policy = taxonomy.classify_for_hygiene(raw, is_binary, hygiene_caps);
                if !policy.allow_commit_in_strict {
                    return Err(format!(
                        "FGT-POL-001: path '{raw}' (class '{}', audit='{}', projection='{}', binary={is_binary}) is forbidden by native file taxonomy under Strict governance",
                        policy.kind.as_str(),
                        policy.audit_treatment.as_str(),
                        policy.projection_treatment.as_str(),
                    ));
                }
                if policy.max_file_bytes > 0 && file_bytes > policy.max_file_bytes {
                    return Err(format!(
                        "FGT-POL-001: path '{raw}' ({file_bytes} B) exceeds configured taxonomy ceiling ({} B)",
                        policy.max_file_bytes
                    ));
                }
            }
        }
    }
    Ok(())
}

fn push_file_meta(out: &mut Vec<(String, u64, bool)>, entry: (&str, u64, bool)) {
    let (path, bytes, is_bin) = entry;
    out.push((path.to_owned(), bytes, is_bin));
}

fn inspect_worktree_file_meta(work_root: &Path, rel_path: &str) -> (u64, bool) {
    let Ok(full) = fg_core::safe_join(work_root, rel_path) else {
        return (0, false);
    };
    let Ok(meta) = std::fs::metadata(&full) else {
        return (0, false);
    };
    let len = meta.len();
    let is_bin = if let Ok(mut file) = std::fs::File::open(&full) {
        use std::io::Read as _;
        let mut buf = [0u8; BINARY_SNIFF_LIMIT];
        match file.read(&mut buf) {
            Ok(read_n) => buf[..read_n].contains(&0),
            Err(_) => false,
        }
    } else {
        false
    };
    (len, is_bin)
}

fn normalize_for_match(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
