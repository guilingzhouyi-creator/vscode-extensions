//! Module: fg-core — Repository-Relative Path Jail
//! File Path: crates/fg-core/src/models/repo_path.rs
//! Architecture Role: Canonical validator and containment joiner for every repository-relative
//!   path that leaves the object database and reaches the worktree filesystem.
//! Dependencies & Triggers: Consumed by checkout materialization, stale-file reclamation,
//!   submodule mount validation, and any command that turns a tree/index path into OS I/O.
//! Responsibilities: Reject absolute, drive-letter, UNC, alternate-data-stream, traversal,
//!   reserved-device, and trailing-dot filenames before any filesystem mutation happens.
//! Exit Semantics & Design Rationale:
//!   - Every rejection surfaces as [`FractalError::PolicyViolation`]; paths are never silently
//!     normalized or trimmed, because a normalized path would materialize a different object.
//!   - [`safe_join`] re-asserts lexical containment after joining so a validator regression still
//!     cannot escape the worktree root.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-ALG-001`: Git plumbing binary equivalence (path bytes are never rewritten)

use std::path::{Path, PathBuf};

use crate::error::{FractalError, FractalResult};

/// Returns `true` when `stem` matches one of the 22 Windows reserved DOS device names
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`) in O(1) without heap allocation.
#[inline]
fn is_windows_reserved_stem(stem: &str) -> bool {
    let b = stem.as_bytes();
    match b.len() {
        3 => matches!(
            [b[0] | 0x20, b[1] | 0x20, b[2] | 0x20],
            [b'c', b'o', b'n'] | [b'p', b'r', b'n'] | [b'a', b'u', b'x'] | [b'n', b'u', b'l']
        ),
        4 => {
            matches!(
                [b[0] | 0x20, b[1] | 0x20, b[2] | 0x20],
                [b'c', b'o', b'm'] | [b'l', b'p', b't']
            ) && matches!(b[3], b'1'..=b'9')
        }
        _ => false,
    }
}

/// Builds the single rejection surface for path-jail violations.
#[cold]
fn violation(path: &str, reason: &str) -> FractalError {
    FractalError::PolicyViolation(format!("repository path '{path}' {reason}"))
}

#[inline]
fn validate_component(path: &str, component: &str) -> FractalResult<()> {
    if component.is_empty() {
        return Err(violation(path, "contains an empty path component"));
    }
    if component == "." || component == ".." {
        return Err(violation(path, "contains a traversal component"));
    }
    if component.ends_with(' ') || component.ends_with('.') {
        return Err(violation(
            path,
            "contains a component ending in a space or dot",
        ));
    }
    let device_stem = match component.split_once('.') {
        Some((head, _)) => head,
        None => component,
    }
    .trim();
    if is_windows_reserved_stem(device_stem) {
        return Err(violation(path, "names a Windows reserved device"));
    }
    Ok(())
}

/// Validates that `path` is a safe repository-relative path.
///
/// A valid path uses `/` separators only, is not absolute, contains no empty, `.` or `..`
/// component, carries no NUL byte, no drive letter or alternate-data-stream colon, and no
/// component that Windows would reinterpret (reserved device name, trailing dot, trailing space).
///
/// # Errors
/// Returns [`FractalError::PolicyViolation`] naming the offending path and the violated rule.
pub fn validate_repo_relative_path(path: &str) -> FractalResult<()> {
    let bytes = path.as_bytes();
    if bytes.is_empty() {
        return Err(violation(path, "cannot be empty"));
    }
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return Err(violation(
            path,
            "must be relative and cannot start with a separator",
        ));
    }
    if bytes[bytes.len() - 1] == b'/' {
        return Err(violation(path, "cannot end with a separator"));
    }

    let mut comp_start = 0usize;
    for (idx, &byte) in bytes.iter().enumerate() {
        match byte {
            b'\\' => {
                return Err(violation(
                    path,
                    "must use '/' separators and cannot contain a backslash",
                ));
            }
            0 => return Err(violation(path, "cannot contain a NUL byte")),
            b':' => {
                return Err(violation(
                    path,
                    "cannot contain ':' (drive letter or alternate data stream)",
                ));
            }
            b'/' => {
                validate_component(path, &path[comp_start..idx])?;
                comp_start = idx + 1;
            }
            _ => {}
        }
    }
    validate_component(path, &path[comp_start..])
}

/// A repository-relative path that already passed [`validate_repo_relative_path`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoPath(String);

impl RepoPath {
    /// Validates and wraps a repository-relative path.
    ///
    /// # Errors
    /// Returns [`FractalError::PolicyViolation`] when the path violates the path jail.
    pub fn parse(path: impl Into<String>) -> FractalResult<Self> {
        let raw = path.into();
        validate_repo_relative_path(&raw)?;
        Ok(Self(raw))
    }

    /// Returns the validated path spelling.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RepoPath {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Validates `rel` and joins it under `root`, rejecting any escape from the worktree.
///
/// # Errors
/// Returns [`FractalError::PolicyViolation`] when `rel` fails validation or the joined path
/// does not start with `root`.
pub fn safe_join(root: &Path, rel: &str) -> FractalResult<PathBuf> {
    validate_repo_relative_path(rel)?;
    let joined = root.join(rel);
    if !joined.starts_with(root) {
        return Err(violation(rel, "escapes the worktree root after joining"));
    }
    Ok(joined)
}

/// Reports whether `candidate` equals `scope` or lies strictly within the directory subtree `scope`,
/// normalizing `'\\'` and `'/'` separators on the fly with zero heap allocation.
///
/// Enforces a strict `'/'` component boundary so `"crates/fg-core-evil"` never matches `"crates/fg-core"`.
/// An empty `scope` (or separator-only `"/"`) matches nothing; `"*"` or `"**"` matches any non-empty
/// candidate. Trailing `"/**"` or `"/*"` on `scope` is treated as subtree containment under the prefix.
#[must_use]
pub fn path_matches_scope(candidate: &str, scope: &str) -> bool {
    let trimmed_scope = scope.trim_matches(['/', '\\']);
    if trimmed_scope.is_empty() {
        return false;
    }
    let trimmed_candidate = candidate.trim_matches(['/', '\\']);
    if trimmed_scope == "*" || trimmed_scope == "**" {
        return !trimmed_candidate.is_empty();
    }
    let clean_scope = trimmed_scope
        .strip_suffix("/**")
        .or_else(|| trimmed_scope.strip_suffix("\\**"))
        .or_else(|| trimmed_scope.strip_suffix("/*"))
        .or_else(|| trimmed_scope.strip_suffix("\\*"))
        .unwrap_or(trimmed_scope)
        .trim_end_matches(['/', '\\']);
    if clean_scope.is_empty() {
        return false;
    }

    let cand_bytes = trimmed_candidate.as_bytes();
    let scope_bytes = clean_scope.as_bytes();
    if cand_bytes.len() < scope_bytes.len() {
        return false;
    }

    for (&cb, &sb) in cand_bytes[..scope_bytes.len()]
        .iter()
        .zip(scope_bytes.iter())
    {
        let cn = if cb == b'\\' { b'/' } else { cb };
        let sn = if sb == b'\\' { b'/' } else { sb };
        if cn != sn {
            return false;
        }
    }

    if cand_bytes.len() == scope_bytes.len() {
        return true;
    }
    matches!(cand_bytes[scope_bytes.len()], b'/' | b'\\')
}

#[cfg(test)]
mod tests {
    use super::{path_matches_scope, safe_join, validate_repo_relative_path, RepoPath};
    use std::path::Path;

    #[test]
    fn test_path_matches_scope_enforces_component_boundary() {
        assert!(path_matches_scope(
            "crates/fg-core/src/lib.rs",
            "crates/fg-core"
        ));
        assert!(path_matches_scope(
            "crates/fg-core/src/lib.rs",
            "crates/fg-core/"
        ));
        assert!(path_matches_scope(
            "crates\\fg-core\\src\\lib.rs",
            "crates/fg-core/**"
        ));
        assert!(path_matches_scope("crates/fg-core", "crates/fg-core"));
        assert!(!path_matches_scope(
            "crates/fg-core-evil/src/lib.rs",
            "crates/fg-core"
        ));
        assert!(!path_matches_scope("crates/fg-core-evil", "crates/fg-core"));
        assert!(!path_matches_scope("crates/fg-core/src/lib.rs", ""));
        assert!(path_matches_scope("crates/fg-core/src/lib.rs", "*"));
    }

    #[test]
    fn test_accepts_ordinary_relative_paths() {
        for path in [
            "a.txt",
            "src/main.rs",
            "src/deep/mod.rs",
            "a b/c-d_e.txt",
            ".gitmodules",
        ] {
            assert!(
                validate_repo_relative_path(path).is_ok(),
                "rejected '{path}'"
            );
        }
    }

    #[test]
    fn test_rejects_escapes_and_absolute_paths() {
        for path in [
            "",
            "/etc/passwd",
            r"\\server\share\file",
            concat!("C:", "/Windows/system32"),
            "src\\main.rs",
            "../outside.txt",
            "src/../../outside.txt",
            "src/./main.rs",
            "src//main.rs",
            "src/",
        ] {
            assert!(
                validate_repo_relative_path(path).is_err(),
                "accepted '{path}'"
            );
        }
    }

    #[test]
    fn test_rejects_windows_reinterpretation() {
        for path in [
            "CON",
            "con.txt",
            "src/aux",
            "LPT9.txt",
            "src/trailing.",
            "src/trailing ",
            "file:stream",
        ] {
            assert!(
                validate_repo_relative_path(path).is_err(),
                "accepted '{path}'"
            );
        }
    }

    #[test]
    fn test_safe_join_stays_under_root() {
        let root = Path::new("/work/repo");
        assert_eq!(
            safe_join(root, "src/main.rs").expect("contained path"),
            root.join("src/main.rs")
        );
        assert!(safe_join(root, "../escape.txt").is_err());
    }

    #[test]
    fn test_repo_path_newtype_round_trip() {
        let path = RepoPath::parse("src/lib.rs").expect("valid path");
        assert_eq!(path.as_str(), "src/lib.rs");
        assert_eq!(path.to_string(), "src/lib.rs");
        assert!(RepoPath::parse("/abs/path").is_err());
    }
}
