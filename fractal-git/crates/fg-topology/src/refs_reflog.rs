//! Module: fg-topology — Reflog Persistence & Packed-Ref Pruning
//! File Path: crates/fg-topology/src/refs_reflog.rs
//! Architecture Role: Implements reflog formatting/appending/removal, empty parent directory
//!   pruning, and atomic `packed-refs` entry deletion for [`DiskRefStore`].
//! Dependencies & Triggers: Extended by `crate::refs::DiskRefStore` on ref updates and deletes.
//! Responsibilities: Preserve Git byte-for-byte reflog line syntax and atomic packed-refs rewrites.
//! Exit Semantics & Design Rationale: Keeps reflog degradation observable without masking durable
//!   reference updates, and invalidates the cached packed-refs parse after every rewrite.

use std::fs;
use std::io::Write;
use std::path::Path;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;

use crate::refs::{DiskRefStore, PACKED_REFS_FILE, PEELED_PREFIX};

/// Namespaces Git logs by default when `core.logAllRefUpdates` has its default value.
const REFLOG_NAMESPACES: [&str; 3] = ["refs/heads/", "refs/remotes/", "refs/notes/"];

/// Reference that names the reflog Git maintains for the checked-out position.
pub(crate) const HEAD_NAME: &str = "HEAD";

/// Directory under the git directory that holds reflog files.
const LOGS_DIR: &str = "logs";

impl DiskRefStore {
    /// Reports whether Git logs updates to `ref_name` with its default configuration.
    fn should_log_ref(ref_name: &str) -> bool {
        ref_name == HEAD_NAME
            || ref_name == "refs/stash"
            || REFLOG_NAMESPACES
                .iter()
                .any(|namespace| ref_name.starts_with(namespace))
    }

    /// Reads the actor Git would attribute a reflog line to, honouring the environment overrides.
    fn reflog_identity() -> (String, String) {
        let read = |key: &str, fallback: &str| {
            std::env::var(key)
                .ok()
                .map(|value| value.replace(['\n', '\r', '\t'], " "))
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        (
            read("GIT_COMMITTER_NAME", "Taxis Operator"),
            read("GIT_COMMITTER_EMAIL", "operator@taxis.internal"),
        )
    }

    /// Formats one reflog line as `<old> <new> <actor> <timestamp> <zone>\t<message>`.
    fn format_reflog_line(old: Option<&Oid>, new: &Oid, message: &str) -> String {
        let (actor, email) = Self::reflog_identity();
        let old_hex = old.map_or_else(|| Oid::ZERO.to_hex(), Oid::to_hex);
        let timestamp = chrono::Utc::now().timestamp();
        let offset = chrono::Local::now().offset().local_minus_utc();
        let sign = if offset < 0 { '-' } else { '+' };
        let zone = format!(
            "{}{:02}{:02}",
            sign,
            offset.abs() / 3600,
            (offset.abs() % 3600) / 60
        );
        let message = message.replace(['\n', '\r'], " ");
        let header = format!(
            "{old_hex} {} {actor} <{email}> {timestamp} {zone}",
            new.to_hex()
        );
        if message.is_empty() {
            format!("{header}\n")
        } else {
            format!("{header}\t{message}\n")
        }
    }

    /// Appends one reflog line to `logs/<ref>`, creating the directory tree on demand.
    fn append_reflog(
        &self,
        ref_name: &str,
        old: Option<&Oid>,
        new: &Oid,
        message: &str,
    ) -> FractalResult<()> {
        if !Self::should_log_ref(ref_name) {
            return Ok(());
        }
        let path = self.git_dir.join(LOGS_DIR).join(ref_name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let line = Self::format_reflog_line(old, new, message);
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        file.write_all(line.as_bytes())?;
        Ok(())
    }

    /// Records one reflog line, reporting a failure as a degradation instead of hiding it.
    pub(crate) fn record_reflog(
        &self,
        ref_name: &str,
        old: Option<&Oid>,
        new: &Oid,
        message: &str,
    ) {
        if let Err(log_err) = self.append_reflog(ref_name, old, new, message) {
            eprintln!(
                "warning: '{ref_name}' was updated to {} but its reflog could not be written: {log_err}; the update stands and the reflog is incomplete",
                new.to_hex()
            );
        }
    }

    /// Deletes the reflog Git deletes together with the reference itself.
    pub(crate) fn remove_reflog(&self, ref_name: &str) -> FractalResult<()> {
        if !Self::should_log_ref(ref_name) {
            return Ok(());
        }
        let logs_dir = self.git_dir.join(LOGS_DIR);
        let path = logs_dir.join(ref_name);
        match fs::remove_file(&path) {
            Ok(()) => Self::prune_empty_parents(&path, &logs_dir),
            Err(io_err) if io_err.kind() == std::io::ErrorKind::NotFound => {}
            Err(io_err) => return Err(FractalError::Io(io_err)),
        }
        Ok(())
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

    /// Rewrites `packed-refs` without `ref_name`, preserving headers, comments, and other entries.
    pub(crate) fn remove_packed_entry(&self, ref_name: &str) -> FractalResult<bool> {
        let packed_path = self.git_dir.join(PACKED_REFS_FILE);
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
            let is_peeled = trimmed.starts_with(PEELED_PREFIX);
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
