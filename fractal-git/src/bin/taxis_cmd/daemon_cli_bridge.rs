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
use fg_core::models::{FileMode, IndexStage, Oid};
use fg_index::{AttributeSet, IgnoreMatcher};
use fractal_git::server::{IpcDaemonReceipt, IpcMessage, IpcStageEntry};
use fractal_git::{FractalRef, LooseOdb};

use super::common::CliContext;
use super::daemon::daemon_transport::{read_daemon_meta, send_daemon_ipc_request_with_timeout};
use super::daemon_fsmonitor::FsMonitorDelta;
use super::repo_view::RepoView;

/// Attempts to forward one IPC message to a live local `taxis daemon`.
///
/// Returns `None` immediately when `.taxis/daemon.json` is absent or unreachable, or when
/// the daemon returns a non-ok receipt so the CLI can execute its exact fallback path.
pub(crate) fn forward_daemon_ipc(git_dir: &Path, request: &IpcMessage) -> Option<IpcDaemonReceipt> {
    read_daemon_meta(git_dir)?;
    let timeout = Duration::from_millis(
        fg_core::constants::DaemonRuntimeLimits::from_env().fast_bridge_timeout_ms,
    );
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

/// Attempts to resolve one revision expression via a live daemon's warm ODB/refs session.
pub(crate) fn try_forward_rev_parse(git_dir: &Path, rev: &str) -> Option<String> {
    let resolved_git_dir = super::repo_view_locate::locate_git_dir(git_dir).ok()?;
    if super::repo_view_locate::is_linked_worktree(&resolved_git_dir)
        || !fg_native::container_path(&resolved_git_dir).is_file()
    {
        return None;
    }
    forward_daemon_ipc(
        &resolved_git_dir,
        &IpcMessage::RevParse {
            rev: rev.to_owned(),
        },
    )
    .and_then(|receipt| receipt.commit_oid)
}

/// Attempts to evaluate `taxis view commits` via a live daemon's resident commit-graph and ODB.
pub(crate) fn try_forward_view_commits(
    git_dir: &Path,
    query: (&str, Option<&str>, usize, bool),
) -> Option<IpcDaemonReceipt> {
    let resolved_git_dir = super::repo_view_locate::locate_git_dir(git_dir).ok()?;
    if super::repo_view_locate::is_linked_worktree(&resolved_git_dir)
        || !fg_native::container_path(&resolved_git_dir).is_file()
    {
        return None;
    }
    let (revset, fileset, limit, ids_only) = query;
    forward_daemon_ipc(
        &resolved_git_dir,
        &IpcMessage::ViewCommits {
            revset: revset.to_owned(),
            fileset: fileset.map(str::to_owned),
            limit,
            ids_only,
        },
    )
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
    let attributes = AttributeSet::load_for_paths(
        view.git_dir(),
        view.work_root(),
        pathspecs.iter().map(String::as_str),
    )
    .ok()?;
    let odb = LooseOdb::new(view.common_dir());
    let entries = view
        .with_flat_indx(|flat| {
            let built = pathspecs
                .iter()
                .map(|rel| {
                    let existing = flat
                        .find_by_path(rel, IndexStage::Normal)
                        .map(|rec| (rec.mode, Oid::from_bytes(*rec.oid)));
                    build_regular_stage_entry((view, &odb, &attributes), matcher, (rel, existing))
                })
                .collect::<Option<Vec<IpcStageEntry>>>();
            Ok(built)
        })
        .ok()
        .flatten()
        .flatten()?;
    LooseOdb::sync_objects_dir(view.common_dir());
    forward_daemon_ipc(view.git_dir(), &IpcMessage::Stage { entries })
}

fn build_regular_stage_entry(
    ctx: (&RepoView, &LooseOdb, &AttributeSet),
    matcher: &IgnoreMatcher,
    target: (&str, Option<(FileMode, Oid)>),
) -> Option<IpcStageEntry> {
    let (view, odb, attributes) = ctx;
    let (rel_path, existing) = target;
    if matcher.is_ignored(rel_path, false) {
        return None;
    }
    let full_path = super::checkout::plan_worktree_path(view.work_root(), rel_path).ok()?;
    let meta = fs::symlink_metadata(&full_path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let prev_mode = existing.map_or(FileMode::RegularFile, |(mode, _)| mode);
    let file_mode =
        super::tree_view::worktree_mode(&meta, prev_mode, view.config().trust_executable_bit());
    let staged_oid = existing.map(|(_, oid)| oid);
    let bytes = view
        .worktree_payload(rel_path, file_mode, staged_oid.as_ref(), attributes)
        .ok()?;
    let oid = odb.write_object_nosync(OBJ_BLOB, &bytes).ok()?;
    let mode_str = match file_mode {
        FileMode::ExecutableFile => "100755",
        _ => "100644",
    };
    Some(IpcStageEntry {
        path: rel_path.to_owned(),
        mode: mode_str.to_owned(),
        content: None,
        oid: Some(oid.to_hex()),
    })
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

/// Queries the live daemon's OS-native FSMonitor for incremental worktree changes since
/// `(since_instance_id, since_epoch)`.
///
/// Returns `None` silently when `.taxis/daemon.json` is absent or unreachable so offline CLI
/// invocations pay near-zero overhead.
#[must_use]
pub(crate) fn try_query_daemon_fsmonitor(
    git_dir: &Path,
    since_instance_id: u64,
    since_epoch: u64,
) -> Option<FsMonitorDelta> {
    read_daemon_meta(git_dir)?;
    let timeout =
        Duration::from_millis(fg_core::constants::DaemonRuntimeLimits::from_env().probe_timeout_ms);
    let request = IpcMessage::QueryFsMonitorDirty {
        monitor_instance_id: since_instance_id,
        since_epoch,
    };
    match send_daemon_ipc_request_with_timeout(git_dir, &request, timeout) {
        Ok(IpcMessage::FsMonitorDirtyReply {
            active,
            monitor_instance_id,
            current_epoch,
            full_rescan_required,
            dirty_paths,
            dirty_dirs,
        }) => Some(FsMonitorDelta {
            active,
            monitor_instance_id,
            current_epoch,
            full_rescan_required,
            dirty_paths,
            dirty_dirs,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    use fractal_git::IpcCodec;

    use super::super::daemon::daemon_transport::{
        resolve_taxis_runtime_dir, DaemonRuntimeMeta, DAEMON_META_FILENAME,
    };
    use super::super::daemon::DaemonHotSession;

    #[test]
    fn try_query_daemon_fsmonitor_returns_none_offline_and_queries_authenticated_daemon() {
        let dir = tempfile::tempdir().expect("tempdir");
        let taxis_dir = dir.path().join(".taxis");
        std::fs::create_dir_all(&taxis_dir).expect("mkdir .taxis");
        assert!(try_query_daemon_fsmonitor(dir.path(), 0, 0).is_none());

        let session = DaemonHotSession::open(&taxis_dir);
        let (instance_id, initial) = match session.query_fsmonitor_dirty(0, 0) {
            IpcMessage::FsMonitorDirtyReply {
                monitor_instance_id,
                current_epoch,
                ..
            } => (monitor_instance_id, current_epoch),
            other => panic!("unexpected reply: {other:?}"),
        };
        #[cfg(windows)]
        assert!(instance_id != 0 && initial >= 1);
        #[cfg(not(windows))]
        assert!(instance_id == 0 && initial == 0);

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let endpoint = listener.local_addr().expect("addr").to_string();
        let token_hex = String::from("0123456789abcdef0123456789abcdef");
        let meta = DaemonRuntimeMeta {
            pid: std::process::id(),
            transport: String::from("tcp"),
            endpoint,
            token_hex: token_hex.clone(),
            manages_async_audit: true,
            started_at_ms: 1,
        };
        std::fs::write(
            resolve_taxis_runtime_dir(&taxis_dir).join(DAEMON_META_FILENAME),
            serde_json::to_vec(&meta).expect("serialize meta"),
        )
        .expect("write meta");

        std::fs::write(dir.path().join("changed.txt"), b"hello").expect("write watched file");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = Vec::new();
            let auth = IpcCodec::read_bounded_frame(&mut stream, &mut buf)
                .expect("read auth")
                .expect("auth frame");
            assert_eq!(auth, IpcMessage::HelloAuth { token: token_hex });
            let req = IpcCodec::read_bounded_frame(&mut stream, &mut buf)
                .expect("read req")
                .expect("req frame");
            let (req_instance_id, since_epoch) = match req {
                IpcMessage::QueryFsMonitorDirty {
                    monitor_instance_id,
                    since_epoch,
                } => (monitor_instance_id, since_epoch),
                other => panic!("unexpected request: {other:?}"),
            };
            let reply = session.query_fsmonitor_dirty(req_instance_id, since_epoch);
            let encoded = IpcCodec::encode(&reply).expect("encode reply");
            std::io::Write::write_all(&mut stream, &encoded).expect("write reply");
        });

        let delta = try_query_daemon_fsmonitor(&taxis_dir, instance_id, initial)
            .expect("delta from daemon");
        assert_eq!(delta.monitor_instance_id, instance_id);
        #[cfg(windows)]
        {
            assert!(delta.active);
            assert!(!delta.full_rescan_required);
            assert!(delta.current_epoch >= initial);
            assert!(delta.dirty_paths.iter().any(|p| p == "changed.txt"));
        }
        #[cfg(not(windows))]
        {
            assert!(!delta.active);
            assert!(delta.full_rescan_required);
        }
        server.join().expect("server thread");
    }
}
