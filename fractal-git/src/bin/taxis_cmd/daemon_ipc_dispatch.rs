//! Module: taxis_cmd::daemon_ipc_dispatch — Persistent Stream Auth & IPC Router
//! File Path: src/bin/taxis_cmd/daemon_ipc_dispatch.rs
//! Architecture Role: Authenticates incoming persistent daemon streams and routes IPC frames
//!   to either the background async audit scheduler or `DaemonHotSession`.
//! Dependencies & Triggers: Invoked by `daemon_persistent::accept_next_connection`.
//! Responsibilities: Reject unauthenticated commands, trigger async audits on stage/commit,
//!   and never re-trigger self-owned audit/telemetry refs.
//! Exit Semantics & Design Rationale: Structured `IpcDaemonReceipt` errors protect session locks.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fg_core::models::authority::ct_eq_bytes;
use fractal_git::server::{IpcDaemonReceipt, IpcMessage};
use fractal_git::IpcCodec;

use super::daemon_persistent::ShutdownSignal;
use super::daemon_runtime::DaemonHotSession;
use super::daemon_scheduler::{
    is_self_owned_audit_or_telemetry_ref, query_latest_audit_report, AsyncAuditScheduler,
};
use super::daemon_transport::PlatformListener;

pub(super) struct PersistentStreamContext<'a> {
    pub(super) git_dir: &'a Path,
    pub(super) token_hex: &'a str,
    pub(super) session: &'a DaemonHotSession,
    pub(super) scheduler: &'a AsyncAuditScheduler,
    pub(super) handled_requests: &'a AtomicUsize,
    pub(super) max_requests: Option<usize>,
    pub(super) stop_flag: &'a AtomicBool,
    pub(super) shutdown: &'a ShutdownSignal,
}

impl PersistentStreamContext<'_> {
    pub(super) fn trigger_shutdown(&self) {
        self.stop_flag.store(true, Ordering::Release);
        self.shutdown.trigger();
    }
}

pub(super) fn handle_persistent_stream<S: std::io::Read + std::io::Write>(
    stream: &mut S,
    require_hello_auth: bool,
    ctx: &PersistentStreamContext<'_>,
) -> bool {
    let mut read_buf = Vec::with_capacity(512);
    let mut auth_verified = !require_hello_auth;
    loop {
        if ctx.stop_flag.load(Ordering::Acquire) {
            return false;
        }
        let frame = match IpcCodec::read_bounded_frame(stream, &mut read_buf) {
            Ok(Some(msg)) => msg,
            Ok(None) => return false,
            Err(err) => {
                write_auth_error_receipt(stream, &err);
                return false;
            }
        };
        if let IpcMessage::HelloAuth { token } = frame {
            if !ct_eq_bytes(token.as_bytes(), ctx.token_hex.as_bytes()) {
                write_invalid_token_receipt(stream);
                return false;
            }
            auth_verified = true;
            continue;
        }
        if !auth_verified {
            write_unauth_receipt(stream);
            return false;
        }
        let response = dispatch_persistent_ipc(ctx.git_dir, &frame, ctx.session, ctx.scheduler);
        if PlatformListener::write_response(stream, &response).is_err() {
            return false;
        }
        let done_count = ctx.handled_requests.fetch_add(1, Ordering::AcqRel) + 1;
        if ctx.max_requests.is_some_and(|limit| done_count >= limit) {
            ctx.trigger_shutdown();
            return true;
        }
    }
}

fn write_auth_error_receipt<S: std::io::Write>(stream: &mut S, err: &fg_core::error::FractalError) {
    let err_receipt = build_daemon_error_receipt("auth", &err.to_string());
    let _ = PlatformListener::write_response(
        stream,
        &IpcMessage::DaemonReceipt {
            receipt: err_receipt,
        },
    );
}

fn write_invalid_token_receipt<S: std::io::Write>(stream: &mut S) {
    let err_receipt =
        build_daemon_error_receipt("auth", "invalid loopback daemon authentication token");
    let _ = PlatformListener::write_response(
        stream,
        &IpcMessage::DaemonReceipt {
            receipt: err_receipt,
        },
    );
}

fn write_unauth_receipt<S: std::io::Write>(stream: &mut S) {
    let err_receipt = build_daemon_error_receipt(
        "auth",
        "unauthenticated IPC command rejected prior to HelloAuth",
    );
    let _ = PlatformListener::write_response(
        stream,
        &IpcMessage::DaemonReceipt {
            receipt: err_receipt,
        },
    );
}

fn dispatch_persistent_ipc(
    git_dir: &Path,
    request: &IpcMessage,
    session: &DaemonHotSession,
    scheduler: &AsyncAuditScheduler,
) -> IpcMessage {
    match request {
        IpcMessage::ScheduleAudit { target_ref, force } => {
            let _ = scheduler.notify_trigger(target_ref.as_deref(), *force);
            scheduler.status_message()
        }
        IpcMessage::QueryAuditStatus => scheduler.status_message(),
        IpcMessage::QueryFsMonitorDirty {
            monitor_instance_id,
            since_epoch,
        } => session.query_fsmonitor_dirty(*monitor_instance_id, *since_epoch),
        IpcMessage::QueryAuditReport { target_ref } => {
            match query_latest_audit_report(git_dir, target_ref.as_deref()) {
                Ok(report_msg) => report_msg,
                Err(err) => IpcMessage::DaemonReceipt {
                    receipt: build_daemon_error_receipt("query_audit_report", &err.to_string()),
                },
            }
        }
        other => {
            let trigger_ref = match other {
                IpcMessage::Stage { .. } => Some(None),
                IpcMessage::Commit { target_ref, .. }
                    if !is_self_owned_audit_or_telemetry_ref(target_ref) =>
                {
                    Some(Some(target_ref.as_str()))
                }
                _ => None,
            };
            let receipt = session.execute_concurrent(other);
            if receipt.ok {
                if let Some(target_ref_opt) = trigger_ref {
                    let _ = scheduler.notify_trigger(target_ref_opt, false);
                }
            }
            IpcMessage::DaemonReceipt { receipt }
        }
    }
}

fn build_daemon_error_receipt(command: &str, detail: &str) -> IpcDaemonReceipt {
    IpcDaemonReceipt {
        command: command.to_owned(),
        ok: false,
        latency_us: 0,
        cache_generation: 0,
        cache_hit: false,
        tree_oid: None,
        commit_oid: None,
        target_ref: None,
        entry_count: 0,
        entries: Vec::new(),
        detail: detail.to_owned(),
    }
}
