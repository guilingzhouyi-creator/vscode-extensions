//! Module: fg-topology — Reference Validation & Physical Protection Helpers
//! File Path: crates/fg-topology/src/refs_protection.rs
//! Architecture Role: Enforces Git `check-ref-format` safety invariants, stack-allocated
//!   reference segment splitting, and OS-level read-only / append-only telemetry file protection.
//! Dependencies & Triggers: Consumed by `crate::refs`.
//! Responsibilities: Reject path-escaping reference names before filesystem join, split ref
//!   segments without heap allocation, and toggle read-only telemetry protection cleanly.
//! Exit Semantics & Design Rationale: Fails closed with `FractalError::RefConflict` on any
//!   malformed or path-escaping reference name before touching the filesystem.

use std::fs;
use std::path::{Component, Path};

use fg_core::error::{FractalError, FractalResult};

/// Characters `git check-ref-format` forbids anywhere in a reference name.
const FORBIDDEN_REF_CHARS: [char; 8] = [' ', '~', '^', ':', '?', '*', '[', '\\'];

/// Suffix Git reserves for lock files, so no reference component may end with it.
pub(crate) const LOCK_SUFFIX: &str = ".lock";

/// Names Git stores directly below the git directory instead of below `refs/`.
const PSEUDO_REFS: [&str; 9] = [
    "HEAD",
    "ORIG_HEAD",
    "FETCH_HEAD",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
    "AUTO_MERGE",
    "BISECT_HEAD",
];

/// Validates a reference name against Git's `check-ref-format` rules.
///
/// The store refuses every name Git refuses, plus every name whose OS path syntax could leave the
/// git directory: `..`, `//`, absolute paths, Windows drive prefixes, and backslashes are all
/// rejected before a single path is joined, so a caller-supplied name can never address another
/// repository or the worktree.
///
/// # Errors
///
/// Returns [`FractalError::RefConflict`] naming the first violated rule.
pub fn validate_ref_name(name: &str) -> FractalResult<()> {
    let refuse = |reason: &str| {
        FractalError::RefConflict(format!("invalid reference name '{name}': {reason}"))
    };
    if name.is_empty() {
        return Err(refuse("the name is empty"));
    }
    if name.chars().any(char::is_control) {
        return Err(refuse("it contains a control character"));
    }
    if let Some(forbidden) = name.chars().find(|ch| FORBIDDEN_REF_CHARS.contains(ch)) {
        return Err(refuse(&format!("it contains '{forbidden}'")));
    }
    if name.contains("..") {
        return Err(refuse("it contains '..'"));
    }
    if name.contains("@{") {
        return Err(refuse("it contains '@{'"));
    }
    if name == "@" {
        return Err(refuse("'@' alone is not a reference name"));
    }
    for component in name.split('/') {
        if component.is_empty() {
            return Err(refuse("it contains an empty path component"));
        }
        if component.starts_with('.') {
            return Err(refuse("a path component starts with '.'"));
        }
        if component.ends_with('.') {
            return Err(refuse("a path component ends with '.'"));
        }
        if component.ends_with(LOCK_SUFFIX) {
            return Err(refuse("a path component ends with '.lock'"));
        }
    }
    if !name.starts_with("refs/") && !PSEUDO_REFS.contains(&name) {
        return Err(refuse(
            "only 'HEAD'-style pseudo-references or names below 'refs/' are addressable",
        ));
    }
    let escapes_os_path = Path::new(name)
        .components()
        .any(|component| !matches!(component, Component::Normal(_)));
    if escapes_os_path {
        return Err(refuse(
            "it carries path syntax that could escape the git directory",
        ));
    }
    Ok(())
}

/// Applies OS-level physical protection to telemetry ledger and reference files (Task 1.3).
///
/// On Windows, sets file permissions to read-only.
/// On Unix/Linux, sets read-only mode (0o444) and best-effort invokes `chattr +a` (append-only).
pub fn apply_os_telemetry_protection(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }

    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(path)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o444));
        let path_str = path.to_string_lossy();
        let _ = std::process::Command::new("chattr")
            .args(["+a", &path_str])
            .output();
    }

    Ok(())
}

/// Resets a file's permissions to normal writable status before replacing or removing it.
pub fn reset_file_write_permission(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }

    #[cfg(windows)]
    {
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut permissions = fs::metadata(path)?.permissions();
            if permissions.readonly() {
                permissions.set_readonly(false);
                fs::set_permissions(path, permissions)?;
            }
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o644));
    }

    Ok(())
}

/// Splits a reference name on `/` into a stack buffer of up to 12 components without allocating.
pub(crate) fn split_ref_segments(input: &str) -> Option<([&str; 12], usize)> {
    let mut parts = [""; 12];
    let mut len = 0;
    for seg in input.split('/') {
        if len >= parts.len() {
            return None;
        }
        parts[len] = seg;
        len += 1;
    }
    Some((parts, len))
}

/// Removes now-empty directories between `path` and `stop`, leaving `stop` in place.
pub(crate) fn prune_empty_parents(path: &Path, stop: &Path) {
    let mut current = path.parent();
    while let Some(directory) = current {
        if directory == stop || !directory.starts_with(stop) {
            break;
        }
        if fs::remove_dir(directory).is_err() {
            break;
        }
        current = directory.parent();
    }
}

impl crate::refs::DiskRefStore {
    /// Rewrites `packed-refs` without `ref_name`, preserving headers, comments, and other entries.
    pub(crate) fn remove_packed_entry(&self, ref_name: &str) -> FractalResult<bool> {
        let packed_path = self.git_dir.join(crate::refs::PACKED_REFS_FILE);
        let body = match fs::read_to_string(&packed_path) {
            Ok(body) => body,
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(io_err) => return Err(FractalError::Io(io_err)),
        };
        let mut rewritten = String::with_capacity(body.len());
        let mut removed = false;
        let mut drop_peeled = false;
        for raw_line in body.split_inclusive('\n') {
            let content = raw_line.trim_end_matches(['\r', '\n']);
            let trimmed = content.trim();
            let is_peeled = trimmed.starts_with(crate::refs::PEELED_PREFIX);
            if drop_peeled && is_peeled {
                continue;
            }
            if !is_peeled {
                drop_peeled = false;
            }
            let entry_name = if is_peeled || trimmed.starts_with('#') || trimmed.is_empty() {
                None
            } else {
                trimmed.split_once(' ').map(|(_, name)| name.trim())
            };
            if entry_name == Some(ref_name) {
                removed = true;
                drop_peeled = true;
                continue;
            }
            rewritten.push_str(raw_line);
        }
        if !removed {
            return Ok(false);
        }
        self.write_atomic(&packed_path, rewritten, false)?;
        let mut guard = self
            .packed_cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = None;
        Ok(true)
    }
}
