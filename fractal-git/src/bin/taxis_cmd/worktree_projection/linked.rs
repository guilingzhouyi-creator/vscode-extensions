//! Module: taxis_cmd::worktree_projection::linked — Linked Worktree Metadata Provisioner
//! File Path: src/bin/taxis_cmd/worktree_projection/linked.rs
//! Architecture Role: Provisions isolated per-worktree `.taxis` `gitdir:` pointers,
//!   `<common_dir>/projections/<wt_id>/{commondir,gitdir,HEAD,index.txi}` metadata, and
//!   deterministic metadata cleanup during worktree reclamation.
//! Dependencies & Triggers: Called by `worktree::handle_worktree_add` and `reclaim::handle_reclaim`.
//! Responsibilities: Eliminate shared trunk `HEAD`/`INDX` cross-talk across concurrent worktrees.

use std::path::{Path, PathBuf};

use fg_core::models::{IndexStage, Oid};
use fg_index::IndexEntry;
use fg_native::WorktreeMode;
use fg_topology::ScopeProjection;

use super::super::checkout::worktree_stat;
use super::super::common::CliContext;
use super::super::native_index::StagingIndex;
use super::super::repo_view::RepoView;
use super::super::repo_view_locate::resolve_common_dir;
use super::super::tree_view::flatten_commit_tree;
use super::MaterializationPlan;

const PROJECTIONS_DIR_NAME: &str = "projections";
const TAXIS_POINTER_FILE: &str = ".taxis";
const COMMONDIR_BODY: &[u8] = b"../..\n";
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Computes a deterministic single-segment metadata directory name for a worktree path.
#[must_use]
pub fn worktree_metadata_id(normalized_target: &str) -> String {
    let cleaned = normalized_target.trim_matches('/').replace('\\', "/");
    let mut hash = FNV_OFFSET_BASIS;
    for byte in cleaned.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    let slug: String = cleaned
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let prefix = if slug.is_empty() { "wt" } else { &slug };
    format!("{prefix}-{:08x}", (hash >> 32) as u32)
}

/// Strips Windows extended-length (`\\?\`) prefixes so `gitdir` matches `current_dir()` cleanly.
fn strip_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    if let Some(trimmed) = raw.strip_prefix(r"\\?\") {
        return trimmed.to_owned();
    }
    raw.into_owned()
}

/// Parameters for linked worktree metadata provisioning and initial index seeding.
pub struct LinkedProvisionSpec<'a> {
    pub common_dir: &'a Path,
    pub repo_view: Option<&'a RepoView>,
    pub destination: &'a Path,
    pub normalized_target: &'a str,
    pub projection: &'a ScopeProjection,
    pub mode: WorktreeMode,
    pub branch_ref: Option<&'a str>,
    pub base_commit: Option<Oid>,
    pub plan: &'a MaterializationPlan,
}

/// Provisions per-worktree metadata (`commondir`, `gitdir`, `HEAD`, `index.txi`) and `.taxis` pointer.
pub fn provision_linked_worktree(spec: &LinkedProvisionSpec<'_>) -> Result<PathBuf, String> {
    let common_dir = resolve_common_dir(spec.common_dir);
    let wt_id = worktree_metadata_id(spec.normalized_target);
    let wt_git_dir = common_dir.join(PROJECTIONS_DIR_NAME).join(&wt_id);
    std::fs::create_dir_all(&wt_git_dir).map_err(|err| {
        format!(
            "create linked worktree dir '{}': {err}",
            wt_git_dir.display()
        )
    })?;

    fg_core::write_file_atomic(&wt_git_dir.join("commondir"), COMMONDIR_BODY, false)
        .map_err(|err| format!("write linked commondir: {err}"))?;

    let pointer_path = spec.destination.join(TAXIS_POINTER_FILE);
    let gitdir_body = format!("{}\n", strip_verbatim_prefix(&pointer_path));
    fg_core::write_file_atomic(&wt_git_dir.join("gitdir"), gitdir_body.as_bytes(), false)
        .map_err(|err| format!("write linked gitdir: {err}"))?;

    let head_body = if let Some(target_ref) = spec.branch_ref {
        format!("ref: {target_ref}\n")
    } else if let Some(oid) = spec.base_commit {
        format!("{}\n", oid.to_hex())
    } else {
        format!("ref: {}\n", fg_native::DEFAULT_BRANCH_REF)
    };
    fg_core::write_file_atomic(&wt_git_dir.join("HEAD"), head_body.as_bytes(), false)
        .map_err(|err| format!("write linked HEAD: {err}"))?;

    let entries = build_seeded_index_entries(spec)?;
    StagingIndex::save_atomic(&wt_git_dir, &entries)
        .map_err(|err| format!("write linked index.txi: {err}"))?;

    let pointer_body = format!("gitdir: {}\n", strip_verbatim_prefix(&wt_git_dir));
    fg_core::write_file_atomic(&pointer_path, pointer_body.as_bytes(), false)
        .map_err(|err| format!("write worktree '.taxis' pointer: {err}"))?;

    Ok(wt_git_dir)
}

/// Removes per-worktree metadata under `<common_dir>/projections/<wt_id>` when reclaiming a worktree.
pub fn cleanup_linked_worktree_metadata(common_dir: &Path, normalized_target: &str) {
    let wt_id = worktree_metadata_id(normalized_target);
    let projections_root = common_dir.join(PROJECTIONS_DIR_NAME);
    let wt_git_dir = projections_root.join(wt_id);
    if wt_git_dir.exists() {
        let _ = super::super::worktree_lifecycle::remove_tree_clearing_readonly(&wt_git_dir);
        let _ = std::fs::remove_dir(projections_root);
    }
}

fn build_seeded_index_entries(spec: &LinkedProvisionSpec<'_>) -> Result<Vec<IndexEntry>, String> {
    if spec.base_commit.is_some() && matches!(spec.mode, WorktreeMode::Cow | WorktreeMode::Full) {
        if let MaterializationPlan::Odb(plan_entries) = spec.plan {
            let mut entries = Vec::with_capacity(plan_entries.len());
            for item in plan_entries {
                let skip_worktree = !(spec.projection.is_full || item.in_scope);
                let stat = if !skip_worktree {
                    fg_core::safe_join(spec.destination, &item.rel_path)
                        .ok()
                        .filter(|full| full.is_file())
                        .map_or_else(fg_index::entry::EntryStat::default, |full| {
                            worktree_stat(&full, 0)
                        })
                } else {
                    fg_index::entry::EntryStat::default()
                };
                entries.push(IndexEntry {
                    path: item.rel_path.clone(),
                    mode: item.mode,
                    oid: item.oid,
                    stage: IndexStage::Normal,
                    size: stat.size,
                    mtime_seconds: stat.mtime_seconds,
                    mtime_nanos: stat.mtime_nanos,
                    ctime_seconds: stat.ctime_seconds,
                    ctime_nanos: stat.ctime_nanos,
                    dev: stat.dev,
                    ino: stat.ino,
                    assume_valid: false,
                    skip_worktree,
                    intent_to_add: false,
                });
            }
            return Ok(entries);
        }
    }

    let Some(commit_oid) = spec.base_commit else {
        return Ok(Vec::new());
    };
    let fallback_view;
    let view = match spec.repo_view {
        Some(existing) => existing,
        None => {
            let view_ctx = CliContext {
                git_dir: spec.common_dir.to_path_buf(),
                args: Vec::new(),
                json_mode: false,
            };
            fallback_view = RepoView::open(&view_ctx)
                .map_err(|err| format!("open common repo view for linked index: {err}"))?;
            &fallback_view
        }
    };
    let tree = flatten_commit_tree(view, &commit_oid)
        .map_err(|err| format!("flatten base commit '{}': {err}", commit_oid.to_hex()))?;

    let mut entries = Vec::with_capacity(tree.len());
    for (rel_path, tree_entry) in tree {
        let in_scope = spec.projection.is_full || spec.projection.contains_path(&rel_path);
        let skip_worktree = !in_scope;
        let stat = if !skip_worktree && spec.mode != WorktreeMode::Virtual {
            fg_core::safe_join(spec.destination, &rel_path)
                .ok()
                .filter(|full| full.is_file())
                .map_or_else(fg_index::entry::EntryStat::default, |full| {
                    worktree_stat(&full, 0)
                })
        } else {
            fg_index::entry::EntryStat::default()
        };
        entries.push(IndexEntry {
            path: rel_path,
            mode: tree_entry.mode,
            oid: tree_entry.oid,
            stage: IndexStage::Normal,
            size: stat.size,
            mtime_seconds: stat.mtime_seconds,
            mtime_nanos: stat.mtime_nanos,
            ctime_seconds: stat.ctime_seconds,
            ctime_nanos: stat.ctime_nanos,
            dev: stat.dev,
            ino: stat.ino,
            assume_valid: false,
            skip_worktree,
            intent_to_add: false,
        });
    }
    Ok(entries)
}
