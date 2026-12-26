//! Module: taxis_cmd::daemon_fsmonitor_win — Win32 Overlapped Directory Watcher
//! File Path: src/bin/taxis_cmd/daemon_fsmonitor_win.rs
//! Architecture Role: Zero-dependency `kernel32` `ReadDirectoryChangesW` backend feeding
//!   normalized worktree change events into `FsMonitorState`.
//! Dependencies & Triggers: Compiled on Windows targets (`#[cfg(windows)]`) and invoked by
//!   `daemon_fsmonitor::DaemonFsMonitor::start`.
//! Responsibilities: Arm overlapped directory notifications, handle buffer overflow, parse
//!   `FILE_NOTIFY_INFORMATION` records fail-closed, and cancel/drain in-flight IRPs via RAII.
//! Exit Semantics & Design Rationale: Manual-reset completion event + RAII `InFlightIrpGuard`
//!   guarantee the kernel IRP finishes before `buffer` or `overlapped` drops (`FGT-SAF-001`).

use std::ffi::c_void;
use std::path::Path;
use std::ptr;
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[path = "daemon_fsmonitor_win_ffi.rs"]
mod ffi;

use self::ffi::{
    encode_windows_watch_path, parse_notify_records, CreateEventW, CreateFileW, Dword,
    GetLastError, GetOverlappedResult, Handle, InFlightIrpGuard, Overlapped, OwnedHandle,
    ReadDirectoryChangesW, ResetEvent, StopEventHandle, WaitForMultipleObjects, ERROR_IO_PENDING,
    ERROR_OPERATION_ABORTED, FILE_LIST_DIRECTORY, FILE_OPEN_FLAGS, FILE_SHARE_ALL, INFINITE,
    INVALID_HANDLE_VALUE, OPEN_EXISTING, WAIT_OBJECT_0, WAIT_STOP_SIGNALED, WATCH_NOTIFY_FILTER,
};
use super::FsMonitorState;

const NOTIFY_BUF_U32_LEN: usize = 16_384;

pub(super) struct WindowsWatchStop {
    stop_signal: Arc<StopEventHandle>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for WindowsWatchStop {
    fn drop(&mut self) {
        self.stop_signal.signal();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

pub(super) fn start_windows_watcher(
    worktree_root: &Path,
    state: Arc<FsMonitorState>,
) -> Option<WindowsWatchStop> {
    let stop_signal = Arc::new(StopEventHandle::new()?);
    let wide_path = encode_windows_watch_path(worktree_root)?;
    let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
    let stop_clone = Arc::clone(&stop_signal);
    let worker = thread::Builder::new()
        .name(String::from("taxis-fsmonitor"))
        .spawn(move || run_watch_loop(&wide_path, state, (stop_clone, ready_tx)))
        .ok()?;
    match ready_rx.recv_timeout(Duration::from_secs(2)) {
        Ok(true) => Some(WindowsWatchStop {
            stop_signal,
            worker: Some(worker),
        }),
        _ => {
            stop_signal.signal();
            let _ = worker.join();
            None
        }
    }
}

fn run_watch_loop(
    wide_path: &[u16],
    state: Arc<FsMonitorState>,
    control: (Arc<StopEventHandle>, mpsc::SyncSender<bool>),
) {
    let (stop_signal, ready_tx) = control;
    // SAFETY: Preconditions: `wide_path` is NUL-terminated UTF-16 without interior NULs;
    // Invariants: `FILE_OPEN_FLAGS` opens directory with `FILE_FLAG_OVERLAPPED | BACKUP_SEMANTICS`;
    // Postconditions: Return value is checked against null / `INVALID_HANDLE_VALUE` before wrap.
    let raw_dir = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_ALL,
            ptr::null(),
            OPEN_EXISTING,
            FILE_OPEN_FLAGS,
            ptr::null_mut(),
        )
    };
    if raw_dir.is_null() || raw_dir == INVALID_HANDLE_VALUE {
        let _ = ready_tx.send(false);
        return;
    }
    let dir_guard = OwnedHandle(raw_dir);
    // SAFETY: Preconditions: Null attributes/name create an unnamed manual-reset (`1`) event;
    // Invariants: Manual-reset is required by Win32 `OVERLAPPED` / `GetOverlappedResult` contract;
    // Postconditions: Non-null handle is checked and immediately wrapped in `OwnedHandle`.
    let raw_event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if raw_event.is_null() {
        let _ = ready_tx.send(false);
        return;
    }
    let event_guard = OwnedHandle(raw_event);
    let mut buffer = vec![0u32; NOTIFY_BUF_U32_LEN];
    let mut overlapped = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: event_guard.0,
    };
    let mut irp_guard = InFlightIrpGuard {
        dir_handle: dir_guard.0,
        overlapped_ptr: &mut overlapped,
        in_flight: false,
    };
    if issue_read_dir_changes(&mut irp_guard, &mut buffer).is_err() {
        let _ = ready_tx.send(false);
        return;
    }
    state.set_active(true);
    let _ = ready_tx.send(true);
    watch_events(&mut irp_guard, stop_signal.0 .0, (&mut buffer, &state));
    drop(irp_guard);
    state.set_active(false);
}

fn watch_events(
    irp_guard: &mut InFlightIrpGuard,
    stop_handle: Handle,
    io_ctx: (&mut [u32], &FsMonitorState),
) {
    let (buffer, state) = io_ctx;
    // SAFETY: Preconditions: `irp_guard.overlapped_ptr` points to live stack `Overlapped`;
    // Invariants: `h_event` is immutable for the lifetime of `watch_events`;
    // Postconditions: `handles` holds `[overlapped_event, stop_event]`.
    let handles = [unsafe { (*irp_guard.overlapped_ptr).h_event }, stop_handle];
    let mut path_buf = String::with_capacity(256);
    let mut batch_paths = Vec::with_capacity(64);
    loop {
        // SAFETY: Preconditions: Both entries of `handles` are valid Win32 event HANDLEs;
        // Invariants: `WaitForMultipleObjects` waits for I/O completion or stop signal;
        // Postconditions: Only `WAIT_OBJECT_0` proceeds to `GetOverlappedResult`.
        let wait_rc = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        if wait_rc == WAIT_STOP_SIGNALED {
            return;
        }
        if wait_rc != WAIT_OBJECT_0 {
            state.mark_overflow();
            return;
        }
        let mut bytes_transferred: Dword = 0;
        // SAFETY: Preconditions: `irp_guard.in_flight` is true and `WAIT_OBJECT_0` signaled;
        // Invariants: `bWait = 1` ensures IRP completes before reading `buffer` or re-arming;
        // Postconditions: IRP is no longer in flight regardless of `ok`.
        let ok = unsafe {
            GetOverlappedResult(
                irp_guard.dir_handle,
                irp_guard.overlapped_ptr,
                &mut bytes_transferred,
                1,
            )
        };
        irp_guard.in_flight = false;
        // SAFETY: Preconditions: Follows failing `GetOverlappedResult` on this thread;
        // Invariants: Reads thread-local Win32 error code without mutating memory;
        // Postconditions: `ERROR_OPERATION_ABORTED` exits cleanly without false overflow.
        if ok == 0 && unsafe { GetLastError() } == ERROR_OPERATION_ABORTED {
            return;
        }
        if ok == 0
            || bytes_transferred == 0
            || (bytes_transferred as usize) > std::mem::size_of_val(buffer)
        {
            state.mark_overflow();
        } else {
            let valid_len = bytes_transferred as usize;
            let ptr = buffer.as_ptr().cast::<u8>();
            // SAFETY: Preconditions: 4-byte aligned buffer and IRP completed;
            // Invariants/Postconditions: `valid_len <= size_of_val(buffer)`, immutable view.
            let byte_slice = unsafe { std::slice::from_raw_parts(ptr, valid_len) };
            if parse_notify_records(byte_slice, &mut path_buf, &mut batch_paths).is_err() {
                state.mark_overflow();
            } else {
                state.record_batch(&mut batch_paths);
            }
        }
        if issue_read_dir_changes(irp_guard, buffer).is_err() {
            state.mark_overflow();
            return;
        }
    }
}

fn issue_read_dir_changes(
    irp_guard: &mut InFlightIrpGuard,
    buffer: &mut [u32],
) -> Result<(), Dword> {
    debug_assert!(!irp_guard.in_flight);
    let byte_len = std::mem::size_of_val(buffer) as Dword;
    // SAFETY: Preconditions: `!irp_guard.in_flight`, so no kernel IRP accesses `overlapped_ptr`
    //   or `buffer`; `dir_handle` uses `FILE_FLAG_OVERLAPPED` and manual-reset `h_event`;
    // Invariants: `ResetEvent` clears manual-reset event before re-arming; `lpBytesReturned` is null;
    // Postconditions: On `Ok(())`, `irp_guard.in_flight` is set true before returning.
    let ok = unsafe {
        let ovl = &mut *irp_guard.overlapped_ptr;
        let event_handle = ovl.h_event;
        if ResetEvent(event_handle) == 0 {
            return Err(GetLastError());
        }
        *ovl = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            h_event: event_handle,
        };
        ReadDirectoryChangesW(
            irp_guard.dir_handle,
            buffer.as_mut_ptr().cast::<c_void>(),
            byte_len,
            1,
            WATCH_NOTIFY_FILTER,
            ptr::null_mut(),
            ovl,
            ptr::null(),
        )
    };
    if ok != 0 {
        irp_guard.in_flight = true;
        return Ok(());
    }
    // SAFETY: Preconditions: Immediately follows failing `ReadDirectoryChangesW` on this thread;
    // Invariants: Reads thread-local Win32 error code;
    // Postconditions: `ERROR_IO_PENDING` marks `irp_guard.in_flight = true`.
    let err = unsafe { GetLastError() };
    if err == ERROR_IO_PENDING {
        irp_guard.in_flight = true;
        Ok(())
    } else {
        Err(err)
    }
}
