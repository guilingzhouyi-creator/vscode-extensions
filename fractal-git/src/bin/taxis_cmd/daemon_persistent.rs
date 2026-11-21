//! Module: taxis_cmd::daemon_persistent — Persistent Daemon Lifecycle & Listener Loop
//! File Path: src/bin/taxis_cmd/daemon_persistent.rs
//! Architecture Role: Starts the background async audit scheduler alongside the Token-TCP /
//!   Unix UDS IPC server loop, enforces single-instance liveness, and handles `taxis daemon stop`.
//! Dependencies & Triggers: Dispatched by `taxis daemon {start, stop}` and `--persistent`.
//! Responsibilities: Clean stale orphaned files on startup, serve IPC frames, and drain scheduler.
//! Exit Semantics & Design Rationale: Stops cleanly when `.taxis/daemon.stop`, max-requests, or
//!   max-lifetime thresholds are reached.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_io, find_arg_value, print_json, reject, CliContext};
use super::daemon_ipc_dispatch::{handle_persistent_stream, PersistentStreamContext};
use super::daemon_runtime::DaemonHotSession;
use super::daemon_scheduler::{parse_archetype_flag, AsyncAuditScheduler, SchedulerConfig};
use super::daemon_transport::{
    bind_persistent_listener, cleanup_stale_daemon_files, is_stop_requested, probe_daemon_alive,
    resolve_taxis_runtime_dir, write_daemon_meta_atomic, PlatformListener, DAEMON_STOP_FILENAME,
};

const MAX_IPC_WORKERS: usize = 8;
const IPC_CONN_QUEUE_BOUND: usize = 64;
const IPC_STREAM_IO_TIMEOUT: Duration = Duration::from_secs(15);

enum AcceptedStream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
}

pub(super) fn handle_daemon_stop(ctx: &CliContext) {
    let runtime_dir = resolve_taxis_runtime_dir(&ctx.git_dir);
    if let Err(err) = std::fs::create_dir_all(&runtime_dir) {
        fail_io("create taxis runtime directory for stop signal", err);
    }
    let stop_path = runtime_dir.join(DAEMON_STOP_FILENAME);
    if let Err(err) = std::fs::write(&stop_path, b"stop\n") {
        fail_io("write daemon stop sentinel", err);
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "ok": true,
            "stop_requested": true,
            "stop_file": stop_path.to_string_lossy(),
        }));
    } else {
        println!("[taxis daemon] stop signal written");
    }
}

pub(super) fn run_persistent_daemon(ctx: &CliContext) {
    if let Some(existing) = probe_daemon_alive(&ctx.git_dir) {
        if existing.pid != std::process::id() {
            reject(
                CliTag::ERROR,
                format!(
                    "active Taxis daemon already running (pid={} endpoint={})",
                    existing.pid, existing.endpoint
                ),
            );
        }
    } else {
        cleanup_stale_daemon_files(&ctx.git_dir);
    }

    let explicit_addr = find_arg_value(&ctx.args, &["--addr"]);
    let (listener, meta) = bind_persistent_listener(&ctx.git_dir, explicit_addr)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err.to_string()));
    let _discovery_guard = write_daemon_meta_atomic(&ctx.git_dir, &meta)
        .unwrap_or_else(|err| reject(CliTag::ERROR, err.to_string()));

    let session = Arc::new(RwLock::new(DaemonHotSession::open(&ctx.git_dir)));
    let scheduler_session = session.read().map_or_else(
        |_| DaemonHotSession::open(&ctx.git_dir),
        |guard| guard.clone(),
    );
    let scheduler = AsyncAuditScheduler::spawn(
        ctx.git_dir.clone(),
        Arc::new(Mutex::new(scheduler_session)),
        parse_scheduler_config(&ctx.args),
    );

    if ctx.json_mode {
        print_json(&meta);
    } else {
        println!(
            "[taxis daemon] persistent async audit active ({} @ {})",
            meta.transport, meta.endpoint
        );
    }
    let _ = std::io::stdout().flush();

    let max_requests =
        find_arg_value(&ctx.args, &["--max-requests"]).and_then(|val| val.parse::<usize>().ok());
    let max_lifetime_ms =
        find_arg_value(&ctx.args, &["--max-lifetime-ms"]).and_then(|val| val.parse::<u64>().ok());
    let started = Instant::now();
    let handled_requests = AtomicUsize::new(0);
    let stop_flag = AtomicBool::new(false);
    let stream_ctx = PersistentStreamContext {
        git_dir: &ctx.git_dir,
        token_hex: &meta.token_hex,
        session: &session,
        scheduler: &scheduler,
        handled_requests: &handled_requests,
        max_requests,
        stop_flag: &stop_flag,
    };

    serve_blocking_accept_pool(
        &listener,
        &meta.transport,
        &meta.endpoint,
        started,
        max_lifetime_ms,
        &stream_ctx,
    );

    scheduler.shutdown();
}

fn serve_blocking_accept_pool(
    listener: &PlatformListener,
    transport: &str,
    endpoint: &str,
    started: Instant,
    max_lifetime_ms: Option<u64>,
    stream_ctx: &PersistentStreamContext<'_>,
) {
    let worker_count =
        std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, MAX_IPC_WORKERS));
    let (conn_tx, conn_rx) = mpsc::sync_channel::<AcceptedStream>(IPC_CONN_QUEUE_BOUND);
    let shared_rx = Mutex::new(conn_rx);

    std::thread::scope(|scope| {
        spawn_shutdown_watchdog(
            scope,
            stream_ctx.git_dir,
            transport,
            endpoint,
            started,
            max_lifetime_ms,
            stream_ctx.stop_flag,
        );
        for _ in 0..worker_count {
            let rx_ref = &shared_rx;
            scope.spawn(move || {
                run_worker_loop(rx_ref, transport, endpoint, stream_ctx);
            });
        }
        run_blocking_accept_loop(listener, &conn_tx, stream_ctx);
        stream_ctx.stop_flag.store(true, Ordering::Release);
        drop(conn_tx);
    });
}

fn spawn_shutdown_watchdog<'scope, 'env>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    git_dir: &'env std::path::Path,
    transport: &'env str,
    endpoint: &'env str,
    started: Instant,
    max_lifetime_ms: Option<u64>,
    stop_flag: &'env AtomicBool,
) {
    scope.spawn(move || {
        while !stop_flag.load(Ordering::Acquire) {
            let lifetime_expired =
                max_lifetime_ms.is_some_and(|ms| started.elapsed() >= Duration::from_millis(ms));
            if is_stop_requested(git_dir) || lifetime_expired {
                stop_flag.store(true, Ordering::Release);
                wake_accept_loop(transport, endpoint);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });
}

fn run_worker_loop(
    shared_rx: &Mutex<mpsc::Receiver<AcceptedStream>>,
    transport: &str,
    endpoint: &str,
    ctx: &PersistentStreamContext<'_>,
) {
    loop {
        let next_conn = {
            let Ok(guard) = shared_rx.lock() else {
                return;
            };
            guard.recv()
        };
        let Ok(accepted) = next_conn else {
            return;
        };
        let should_wake = dispatch_accepted_stream(accepted, ctx);
        if should_wake {
            wake_accept_loop(transport, endpoint);
        }
    }
}

fn dispatch_accepted_stream(accepted: AcceptedStream, ctx: &PersistentStreamContext<'_>) -> bool {
    match accepted {
        AcceptedStream::Tcp(mut stream) => {
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(IPC_STREAM_IO_TIMEOUT));
            let _ = stream.set_write_timeout(Some(IPC_STREAM_IO_TIMEOUT));
            handle_persistent_stream(&mut stream, true, ctx)
        }
        #[cfg(unix)]
        AcceptedStream::Unix(mut stream) => {
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(IPC_STREAM_IO_TIMEOUT));
            let _ = stream.set_write_timeout(Some(IPC_STREAM_IO_TIMEOUT));
            handle_persistent_stream(&mut stream, true, ctx)
        }
    }
}

fn run_blocking_accept_loop(
    listener: &PlatformListener,
    conn_tx: &mpsc::SyncSender<AcceptedStream>,
    ctx: &PersistentStreamContext<'_>,
) {
    while !ctx.stop_flag.load(Ordering::Acquire) {
        if is_stop_requested(ctx.git_dir)
            || ctx
                .max_requests
                .is_some_and(|limit| ctx.handled_requests.load(Ordering::Acquire) >= limit)
        {
            ctx.stop_flag.store(true, Ordering::Release);
            break;
        }
        let Ok(conn) = accept_next_connection(listener) else {
            continue;
        };
        if ctx.stop_flag.load(Ordering::Acquire) {
            break;
        }
        if conn_tx.send(conn).is_err() {
            break;
        }
    }
}

fn wake_accept_loop(transport: &str, endpoint: &str) {
    #[cfg(unix)]
    if transport == "unix" {
        let _ = std::os::unix::net::UnixStream::connect(endpoint);
        return;
    }
    let _ = transport;
    if let Ok(addr) = endpoint.parse::<std::net::SocketAddr>() {
        let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(100));
    } else {
        let _ = TcpStream::connect(endpoint);
    }
}

fn parse_scheduler_config(args: &[String]) -> SchedulerConfig {
    let quiet_ms = find_arg_value(args, &["--quiet-ms"])
        .and_then(|val| val.parse::<u64>().ok())
        .unwrap_or(400);
    let heartbeat_ms = find_arg_value(args, &["--heartbeat-ms"])
        .and_then(|val| val.parse::<u64>().ok())
        .unwrap_or(60_000);
    let archetype = parse_archetype_flag(args);
    SchedulerConfig {
        quiet_ms,
        heartbeat_ms,
        archetype,
    }
}

fn accept_next_connection(listener: &PlatformListener) -> std::io::Result<AcceptedStream> {
    match listener {
        PlatformListener::Tcp(tcp_listener) => tcp_listener
            .accept()
            .map(|(stream, _)| AcceptedStream::Tcp(stream)),
        #[cfg(unix)]
        PlatformListener::Unix(unix_listener) => unix_listener
            .accept()
            .map(|(stream, _)| AcceptedStream::Unix(stream)),
    }
}
