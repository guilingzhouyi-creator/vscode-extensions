//! Module: taxis_cmd::worktree_lifecycle_target — Target Resolution & Cleanliness Guards
//! File Path: src/bin/taxis_cmd/worktree_lifecycle_target.rs
//! Architecture Role: Resolves registered non-main worktrees against `WKTR`, enforces Path Jail,
//!   CWD, lock, and cleanliness guards before filesystem removal or lock mutations.

use std::fs;
use std::path::{Path, PathBuf};

use fg_native::{RepoDocument, WorktreeMode, WorktreeRecord};
use fractal_git::constants::cli::CliTag;

use super::common::{fail_fatal, fail_io, reject, CliContext};
use super::reclaim::validate_reclaim_target;
use super::repo_view::{resolve_work_root, RepoView};
use super::repo_view_locate::{locate_git_dir, resolve_common_dir};
use super::status::{collect_status, CODE_UNCHANGED, CODE_UNTRACKED};

pub(super) struct ResolvedTarget {
    pub(super) common_dir: PathBuf,
    pub(super) record: WorktreeRecord,
    pub(super) disk_path: PathBuf,
}

#[cold]
fn reject_ambiguous_worktree(normalized: &str) -> ! {
    reject(
        CliTag::ERROR,
        format!("worktree name '{normalized}' is ambiguous; specify the full relative path"),
    )
}

pub(super) fn resolve_registered_target(ctx: &CliContext, raw_target: &str) -> ResolvedTarget {
    let common_dir = resolve_common_dir(&ctx.git_dir);
    let work_root = resolve_work_root(&common_dir);
    let container_path = fg_native::container_path(&common_dir);
    if !container_path.is_file() {
        fail_fatal("cannot resolve worktree without native TAXC container");
    }

    let trimmed = raw_target.trim();
    if is_main_worktree_target(&work_root, trimmed) {
        reject(CliTag::ERROR, "cannot operate on the main working tree");
    }

    let wktr = match RepoDocument::load_wktr_section(&container_path) {
        Ok(loaded) => loaded,
        Err(err) => fail_io(
            format!("load repository container '{}'", container_path.display()),
            err,
        ),
    };

    let normalized = trimmed
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_matches('/')
        .to_owned();
    let matched = wktr
        .get(&normalized)
        .cloned()
        .or_else(|| match_relative_to_work_root(&work_root, trimmed, &wktr))
        .or_else(|| match_unique_basename(&normalized, &wktr));

    let record = match matched {
        Some(found) if !found.path.is_empty() => found,
        Some(_) => reject(CliTag::ERROR, "cannot operate on the main working tree"),
        None => reject(
            CliTag::ERROR,
            format!("'{raw_target}' is not a registered working tree"),
        ),
    };

    let disk_path = match validate_reclaim_target(&common_dir, &work_root, &record.path) {
        Ok(validated) => validated,
        Err(reason) => reject(CliTag::ERROR, reason),
    };

    ResolvedTarget {
        common_dir,
        record,
        disk_path,
    }
}

fn is_main_worktree_target(work_root: &Path, trimmed: &str) -> bool {
    if trimmed.is_empty() || trimmed == "." || trimmed == "./" || trimmed == "/" {
        return true;
    }
    let Ok(canon_root) = fs::canonicalize(work_root) else {
        return false;
    };
    let candidate = Path::new(trimmed);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(candidate)
    } else {
        work_root.join(candidate)
    };
    fs::canonicalize(joined).is_ok_and(|canon| canon == canon_root)
}

fn match_relative_to_work_root(
    work_root: &Path,
    trimmed: &str,
    wktr: &fg_native::WktrSection,
) -> Option<WorktreeRecord> {
    let candidate = Path::new(trimmed);
    let abs = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(candidate)
    };
    let rel = if let Ok(stripped) = abs.strip_prefix(work_root) {
        stripped.to_path_buf()
    } else {
        let canon_root = fs::canonicalize(work_root).ok()?;
        let canon_abs = fs::canonicalize(&abs).ok()?;
        canon_abs.strip_prefix(canon_root).ok()?.to_path_buf()
    };
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let clean = rel_str.trim_matches('/');
    (!clean.is_empty())
        .then(|| wktr.get(clean).cloned())
        .flatten()
}

fn match_unique_basename(
    normalized: &str,
    wktr: &fg_native::WktrSection,
) -> Option<WorktreeRecord> {
    if normalized.is_empty() || normalized.contains('/') {
        return None;
    }
    let mut found: Option<&WorktreeRecord> = None;
    for rec in wktr.records() {
        if rec.path.is_empty() {
            continue;
        }
        let base_matches = Path::new(&rec.path)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == normalized);
        if base_matches {
            if found.is_some() {
                reject_ambiguous_worktree(normalized);
            }
            found = Some(rec);
        }
    }
    found.cloned()
}

pub(super) fn assert_cwd_outside_target(disk_path: &Path) {
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let Ok(canon_cwd) = fs::canonicalize(cwd) else {
        return;
    };
    let Ok(canon_target) = fs::canonicalize(disk_path) else {
        return;
    };
    if canon_cwd.starts_with(&canon_target) {
        reject(
            CliTag::ERROR,
            format!(
                "cannot remove working tree '{}': current working directory is inside it",
                disk_path.display()
            ),
        );
    }
}

pub(super) fn reject_locked_removal(record: &WorktreeRecord) -> ! {
    match record.lock_reason.as_deref() {
        Some(reason) if !reason.is_empty() => reject(
            CliTag::ERROR,
            format!(
                "cannot remove locked working tree '{}'; reason: {reason}\n\
                 hint: use 'taxis worktree remove -f -f {}' to override the lock",
                record.path, record.path
            ),
        ),
        _ => reject(
            CliTag::ERROR,
            format!(
                "cannot remove locked working tree '{}'\n\
                 hint: use 'taxis worktree remove -f -f {}' to override the lock",
                record.path, record.path
            ),
        ),
    }
}

pub(super) fn assert_worktree_clean(resolved: &ResolvedTarget) {
    let has_meta =
        resolved.disk_path.join(".taxis").exists() || resolved.disk_path.join(".git").exists();
    let wt_git_dir = if has_meta {
        match locate_git_dir(&resolved.disk_path) {
            Ok(dir) => dir,
            Err(_) => reject(
                CliTag::ERROR,
                format!(
                    "'{}' has missing or broken '.taxis' metadata; use '--force' to remove it",
                    resolved.record.path
                ),
            ),
        }
    } else {
        reject(
            CliTag::ERROR,
            format!(
                "'{}' has missing or broken '.taxis' metadata; use '--force' to remove it",
                resolved.record.path
            ),
        );
    };
    let wt_ctx = CliContext {
        git_dir: wt_git_dir,
        json_mode: false,
        args: Vec::new(),
    };
    let Ok(view) = RepoView::open(&wt_ctx) else {
        reject(
            CliTag::ERROR,
            format!(
                "cannot inspect working tree '{}'; use '--force' to remove it",
                resolved.record.path
            ),
        );
    };
    let entries = match collect_status(&view) {
        Ok(items) => items,
        Err(err) => reject(
            CliTag::ERROR,
            format!(
                "cannot check cleanliness of '{}': {err}; use '--force' to remove it",
                resolved.record.path
            ),
        ),
    };
    let is_dirty = if resolved.record.mode == WorktreeMode::Virtual {
        entries.iter().any(|entry| {
            entry.index_code != CODE_UNCHANGED || entry.worktree_code == CODE_UNTRACKED
        })
    } else {
        !entries.is_empty()
    };
    if is_dirty {
        reject(
            CliTag::ERROR,
            format!(
                "'{}' contains modified or untracked files; use '--force' to delete it",
                resolved.record.path
            ),
        );
    }
}
