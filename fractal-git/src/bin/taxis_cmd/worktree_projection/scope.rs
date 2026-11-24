//! Module: taxis_cmd::worktree_projection::scope — Active Worktree Scope & Staged Path Enforcer
//! File Path: src/bin/taxis_cmd/worktree_projection/scope.rs
//! Architecture Role: Resolves the active non-full worktree record for `add` / `commit` / `daemon`
//!   and enforces scope projection + native binary taxonomy rules on staged paths.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fg_core::models::ProjectionTier;
use fg_gate::WorktreeScopeInput;
use fg_native::WorktreeRecord;
use fg_topology::ScopeProjection;

use super::load_policy_taxonomy_and_limits;
use super::parent::load_common_wktr;

/// Binary sniff ceiling aligned with `gate_slice` and Git (`xdiff-interface.c`).
const BINARY_SNIFF_LIMIT: usize = 8000;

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
/// (or on trunk when staged paths exist and taxonomy checks apply).
pub fn build_active_worktree_scope_input(
    git_dir: &Path,
    work_root: &Path,
    staged_files: &[String],
    is_strict: bool,
    allow_empty_on_trunk: bool,
) -> Option<WorktreeScopeInput> {
    let (taxonomy, _) = load_policy_taxonomy_and_limits(git_dir);
    let active_record = resolve_active_worktree_record(git_dir, work_root);

    if active_record.is_none() && allow_empty_on_trunk && staged_files.is_empty() {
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

    let index_paths: Option<HashSet<String>> =
        super::super::native_index::StagingIndex::load(git_dir)
            .ok()
            .flatten()
            .map(|indx| {
                indx.entries()
                    .iter()
                    .map(|entry| entry.path.replace('\\', "/"))
                    .collect()
            });

    let mut staged_file_meta = Vec::with_capacity(staged_files.len());
    for rel_path in staged_files {
        let is_deleted = index_paths
            .as_ref()
            .is_some_and(|set| !set.contains(rel_path.as_str()))
            || (index_paths.is_none() && !work_root.join(rel_path).is_file());
        if !is_deleted {
            let (bytes_len, is_bin) = inspect_worktree_file_meta(work_root, rel_path);
            push_file_meta(&mut staged_file_meta, (rel_path, bytes_len, is_bin));
        }
    }

    Some(WorktreeScopeInput {
        worktree_path,
        projection_tier,
        scope,
        staged_paths: staged_files.to_vec(),
        staged_file_meta,
        taxonomy,
        is_strict,
    })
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
            let disk_path = work_root.join(raw);
            if disk_path.is_file() {
                let policy = taxonomy.classify_path(raw, is_binary);
                if !policy.allow_commit_in_strict {
                    return Err(format!(
                        "FGT-POL-001: path '{raw}' (class '{}', binary={is_binary}) is forbidden by native file taxonomy under Strict governance",
                        policy.kind.as_str()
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
        let sniff_cap = usize::try_from(len)
            .unwrap_or(BINARY_SNIFF_LIMIT)
            .min(BINARY_SNIFF_LIMIT);
        let mut buf = vec![0u8; sniff_cap];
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
