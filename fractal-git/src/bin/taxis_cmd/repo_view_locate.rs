//! Module: taxis_cmd::repo_view_locate — Repository Directory Discovery
//! File Path: src/bin/taxis_cmd/repo_view_locate.rs
//! Architecture Role: Resolves `.taxis` or `.git` metadata directories and worktree roots from
//!   explicit `--git-dir` inputs or ancestor traversal, including linked worktree pointers.
//! Dependencies & Triggers: Re-exported by `taxis_cmd::repo_view`.
//! Responsibilities: Locate metadata directory, follow `gitdir:` pointers, and derive work root.
//! Exit Semantics & Design Rationale: Fails closed with `FractalError::CorruptStore` when absent.

use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};

const GIT_DIR_NAME: &str = ".git";
const TAXIS_DIR_NAME: &str = ".taxis";

/// Resolves the repository metadata directory from whatever path the caller supplied.
///
/// # Errors
///
/// Returns [`FractalError::CorruptStore`] when `candidate` names no repository and no ancestor does.
pub fn locate_git_dir(candidate: &Path) -> FractalResult<PathBuf> {
    let start = if candidate.as_os_str().is_empty() {
        Path::new(".")
    } else {
        candidate
    };
    if let Some(found) = check_dir_or_children(start)? {
        return Ok(found);
    }
    let mut cursor = start.canonicalize().unwrap_or_else(|_| start.to_path_buf());
    loop {
        if let Some(found) = check_dir_or_children(&cursor)? {
            return Ok(found);
        }
        if !cursor.pop() {
            break;
        }
    }
    Err(FractalError::CorruptStore(format!(
        "no repository found at or above '{}'; looked for '{}' and '{}'",
        candidate.display(),
        GIT_DIR_NAME,
        TAXIS_DIR_NAME
    )))
}

fn check_dir_or_children(dir: &Path) -> FractalResult<Option<PathBuf>> {
    if dir.is_file() {
        return read_gitdir_pointer(dir).map(Some);
    }
    if is_git_dir(dir) {
        return Ok(Some(dir.to_path_buf()));
    }
    for name in [TAXIS_DIR_NAME, GIT_DIR_NAME] {
        let nested = dir.join(name);
        if nested.is_file() {
            return read_gitdir_pointer(&nested).map(Some);
        }
        if is_git_dir(&nested) {
            return Ok(Some(nested));
        }
    }
    Ok(None)
}

fn is_git_dir(path: &Path) -> bool {
    (path.join("HEAD").is_file() && path.join("objects").is_dir())
        || (path.join("HEAD").is_file() && path.join("commondir").is_file())
        || fg_native::container_path(path).is_file()
}

/// Reads a `.git` or `.taxis` `gitdir:` pointer file and validates its target directory.
pub fn read_gitdir_pointer(pointer: &Path) -> FractalResult<PathBuf> {
    let body = fs::read_to_string(pointer)?;
    let line = body.lines().next().unwrap_or("").trim();
    let target = line.strip_prefix("gitdir:").ok_or_else(|| {
        FractalError::CorruptStore(format!(
            "'{}' exists as a file but carries no 'gitdir:' pointer",
            pointer.display()
        ))
    })?;
    let resolved = pointer
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(target.trim());
    if !resolved.is_dir() {
        return Err(FractalError::CorruptStore(format!(
            "'{}' points at '{}', which is not a directory",
            pointer.display(),
            resolved.display()
        )));
    }
    Ok(resolved)
}

/// Returns the shared common metadata directory (resolving `commondir` on linked worktrees).
#[must_use]
pub fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    fg_native::PolicyVaultStore::resolve_common_repo_dir(git_dir)
}

/// Returns `true` when `git_dir` is a linked worktree metadata directory (`<common>/worktrees/<id>`).
#[must_use]
pub fn is_linked_worktree(git_dir: &Path) -> bool {
    git_dir.join("commondir").is_file()
}

/// Returns the worktree root that owns `git_dir`.
pub fn resolve_work_root(git_dir: &Path) -> PathBuf {
    if let Ok(body) = fs::read_to_string(git_dir.join("gitdir")) {
        let trimmed = body.lines().next().unwrap_or("").trim();
        if !trimmed.is_empty() {
            if let Some(parent) = Path::new(trimmed).parent() {
                if !parent.as_os_str().is_empty() {
                    return parent.to_path_buf();
                }
            }
        }
    }
    match git_dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}
