//! Module: taxis_cmd::repo_mode — Immutable Repository Mode Enforcement
//! File Path: src/bin/taxis_cmd/repo_mode.rs
//! Architecture Role: Resolves the immutable [`RepoMode`] stored in `META` of `.taxis/repo.txc`
//!   and enforces fail-closed feature gating and runtime non-switchability across the CLI.
//! Dependencies & Triggers: Consulted by `dispatch`, `commit`, `branch`, `worktree`, `config`,
//!   `doctor`, and `view_cmd`.
//! Responsibilities: Inspect `META.repo_mode` without decoding heavy sections, reject `StrictOnly`
//!   operations in `Normal` Git-equivalent repositories, and refuse runtime mode switching.
//! Exit Semantics & Design Rationale: Fails closed with `CliTag::ERROR` when a caller invokes a
//!   strict feature on a `Normal` repo or tries to alter `repo_mode` after `taxis init`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use fg_core::models::RepoMode;
use fg_native::{container_path, RepoDocument};
use fractal_git::constants::cli::CliTag;

use super::common::reject;
use super::repo_view_locate::resolve_common_dir;

#[derive(Clone, PartialEq, Eq)]
struct CachedModeEntry {
    container_path: PathBuf,
    mtime_nanos: Option<(u64, u32)>,
    file_len: u64,
    repo_mode: RepoMode,
}

static MODE_CACHE: OnceLock<Mutex<Option<CachedModeEntry>>> = OnceLock::new();

fn container_stamp(path: &Path) -> Option<(Option<(u64, u32)>, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()));
    Some((mtime_nanos, meta.len()))
}

/// Attempts to read the immutable [`RepoMode`] from the repository's native `META` section.
///
/// Returns `Ok(None)` when the path does not point at a TAXC container (for example an external
/// `.git` directory or before `taxis init`).
///
/// # Errors
///
/// Propagates native decode/CRC errors if `.taxis/repo.txc` exists on disk but is corrupt.
pub(crate) fn try_resolve_repo_mode(git_dir: &Path) -> fg_native::NativeResult<Option<RepoMode>> {
    let common_dir = resolve_common_dir(git_dir);
    let container = container_path(&common_dir);
    let Some((mtime_nanos, file_len)) = container_stamp(&container) else {
        return Ok(None);
    };
    let cache = MODE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some(entry) = guard.as_ref() {
            if entry.container_path == container
                && entry.mtime_nanos == mtime_nanos
                && entry.file_len == file_len
            {
                return Ok(Some(entry.repo_mode));
            }
        }
    }
    let meta = RepoDocument::load_meta_section(&container)?;
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CachedModeEntry {
            container_path: container,
            mtime_nanos,
            file_len,
            repo_mode: meta.repo_mode,
        });
    }
    Ok(Some(meta.repo_mode))
}

/// Resolves the immutable [`RepoMode`] when a TAXC container exists, returning `None` otherwise.
pub(crate) fn resolve_repo_mode(git_dir: &Path) -> Option<RepoMode> {
    try_resolve_repo_mode(git_dir).ok().flatten()
}

/// Refuses execution if the target repository is immutably configured in `RepoMode::Normal`.
pub(crate) fn assert_strict_mode_or_reject(git_dir: &Path, feature_name: &str) {
    match try_resolve_repo_mode(git_dir) {
        Ok(Some(RepoMode::Normal)) => reject(
            CliTag::ERROR,
            format!(
                "'{feature_name}' requires 'strict' repository mode, but this repository was \
                 initialized in immutable 'normal' (Git-equivalent) mode. Repository mode is \
                 fixed at 'taxis init' and cannot be switched at runtime."
            ),
        ),
        Ok(Some(RepoMode::Strict) | None) => {}
        Err(err) => reject(
            CliTag::ERROR,
            format!("cannot verify repository mode for '{feature_name}': {err}"),
        ),
    }
}

/// Rejects any `taxis config` mutation targeting reserved immutable repository-mode keys.
pub(crate) fn reject_if_immutable_mode_config(section: &str, subsection: Option<&str>, name: &str) {
    if subsection.is_some() {
        return;
    }
    let reserved = (section.eq_ignore_ascii_case("core")
        && (name.eq_ignore_ascii_case("repomode") || name.eq_ignore_ascii_case("repo-mode")))
        || (section.eq_ignore_ascii_case("taxis")
            && (name.eq_ignore_ascii_case("mode")
                || name.eq_ignore_ascii_case("repomode")
                || name.eq_ignore_ascii_case("repo-mode")));
    if reserved {
        reject(
            CliTag::ERROR,
            format!(
                "'{section}.{name}' is read-only: repository mode is immutably set during \
                 'taxis init' and cannot be switched at runtime"
            ),
        );
    }
}
