//! Module: taxis_cmd::daemon_cli_bridge — Transparent CLI-to-Daemon Hot-Session Bridge
//! File Path: src/bin/taxis_cmd/daemon_cli_bridge.rs
//! Architecture Role: Opportunistically forwards hot `add`, `commit`, and cached index read
//!   operations to a running `taxis daemon` (`DaemonHotSession`) over local authenticated IPC,
//!   eliminating repeated container parsing and lock contention while preserving disk fallback.
//! Dependencies & Triggers: Invoked by `stage`, `commit`, and `list_files` when `.taxis/daemon.json` exists.
//! Responsibilities: Fast connection probe, entry serialization, and silent fallback on stale daemons.
//! Exit Semantics & Design Rationale: Never stalls longer than `FAST_BRIDGE_TIMEOUT_MS`; returns
//!   `None` on unavailable or rejected fast-paths so callers seamlessly execute local disk logic.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation in hot loops
//! - `FGT-TRN-001`: Local IPC transport framing guard

use std::fs;
use std::path::Path;
use std::time::Duration;

use fg_core::constants::git::OBJ_BLOB;
use fg_core::traits::OdbStore;
use fg_index::IgnoreMatcher;
use fractal_git::server::{IpcDaemonReceipt, IpcMessage, IpcStageEntry};
use fractal_git::{FractalRef, LooseOdb};

use super::common::CliContext;
use super::daemon::daemon_transport::{read_daemon_meta, send_daemon_ipc_request_with_timeout};
use super::repo_view::RepoView;

const FAST_BRIDGE_TIMEOUT_MS: u64 = 300;

/// Attempts to forward one IPC message to a live local `taxis daemon`.
///
/// Returns `None` immediately when `.taxis/daemon.json` is absent or unreachable, or when
/// the daemon returns a non-ok receipt so the CLI can execute its exact fallback path.
pub(crate) fn forward_daemon_ipc(git_dir: &Path, request: &IpcMessage) -> Option<IpcDaemonReceipt> {
    read_daemon_meta(git_dir)?;
    let timeout = Duration::from_millis(FAST_BRIDGE_TIMEOUT_MS);
    match send_daemon_ipc_request_with_timeout(git_dir, request, timeout) {
        Ok(IpcMessage::DaemonReceipt { receipt }) if receipt.ok => Some(receipt),
        _ => None,
    }
}

/// Attempts to query cached tracked file entries from a live daemon's warm `InMemoryIndexTree`.
pub(crate) fn try_forward_cached_entries(git_dir: &Path) -> Option<IpcDaemonReceipt> {
    if !fg_native::container_path(git_dir).is_file() {
        return None;
    }
    forward_daemon_ipc(git_dir, &IpcMessage::Status { scope_prefix: None })
}

/// Attempts to stage explicit existing regular files through the active daemon hot session.
pub(crate) fn try_forward_add(
    view: &RepoView,
    matcher: &IgnoreMatcher,
    pathspecs: &[String],
) -> Option<IpcDaemonReceipt> {
    if pathspecs.is_empty()
        || super::repo_view_locate::is_linked_worktree(view.git_dir())
        || !fg_native::container_path(view.git_dir()).is_file()
        || read_daemon_meta(view.git_dir()).is_none()
    {
        return None;
    }
    let odb = LooseOdb::new(view.git_dir());
    let work_root = view.work_root();
    let entries = pathspecs
        .iter()
        .map(|rel| build_regular_stage_entry(work_root, &odb, matcher, rel))
        .collect::<Option<Vec<IpcStageEntry>>>()?;
    forward_daemon_ipc(view.git_dir(), &IpcMessage::Stage { entries })
}

fn build_regular_stage_entry(
    work_root: &Path,
    odb: &LooseOdb,
    matcher: &IgnoreMatcher,
    rel_path: &str,
) -> Option<IpcStageEntry> {
    if matcher.is_ignored(rel_path, false) {
        return None;
    }
    let full_path = work_root.join(rel_path);
    let meta = fs::symlink_metadata(&full_path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let bytes = fs::read(&full_path).ok()?;
    let oid = odb.write_object(OBJ_BLOB, &bytes).ok()?;
    let mode = if is_executable_meta(&meta) {
        "100755"
    } else {
        "100644"
    };
    Some(IpcStageEntry {
        path: rel_path.to_owned(),
        mode: mode.to_owned(),
        content: None,
        oid: Some(oid.to_hex()),
    })
}

#[cfg(unix)]
fn is_executable_meta(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    (meta.permissions().mode() & 0o111) != 0
}

#[cfg(not(unix))]
fn is_executable_meta(_meta: &fs::Metadata) -> bool {
    false
}

/// Attempts to materialize a commit through the active daemon hot session.
pub(crate) fn try_forward_commit(
    ctx: &CliContext,
    target_ref: &FractalRef,
    parent_oids: &[String],
    message: &str,
    author: (&str, &str),
) -> Option<IpcDaemonReceipt> {
    if super::repo_view_locate::is_linked_worktree(&ctx.git_dir)
        || !fg_native::container_path(&ctx.git_dir).is_file()
        || read_daemon_meta(&ctx.git_dir).is_none()
    {
        return None;
    }
    let request = IpcMessage::Commit {
        target_ref: target_ref.to_git_ref(),
        parent_oids: parent_oids.to_vec(),
        entries: Vec::new(),
        message: message.to_owned(),
        author_name: author.0.to_owned(),
        author_email: author.1.to_owned(),
        timestamp_sec: None,
        tz_offset: None,
    };
    forward_daemon_ipc(&ctx.git_dir, &request)
}
