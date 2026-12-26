//! Module: taxis_cmd::daemon_fsmonitor_win_ffi — Win32 FFI Bindings & RAII Guards
//! File Path: src/bin/taxis_cmd/daemon_fsmonitor_win_ffi.rs
//! Architecture Role: Declares `kernel32` FFI primitives, Win32 constants, `Overlapped`, RAII
//!   handle/IRP guards (`OwnedHandle`, `StopEventHandle`, `InFlightIrpGuard`), and wide-path
//!   encoding for `daemon_fsmonitor_win`.
//! Exit Semantics & Design Rationale: Explicit `// SAFETY:` contracts enforce handle lifetime and
//!   IRP cancellation before stack buffer/overlapped drops (`FGT-SAF-001`).

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

pub(super) type Handle = *mut c_void;
pub(super) type Bool = i32;
pub(super) type Dword = u32;

pub(super) const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
pub(super) const FILE_LIST_DIRECTORY: Dword = 0x0001;
pub(super) const FILE_SHARE_ALL: Dword = 0x0007;
pub(super) const OPEN_EXISTING: Dword = 3;
pub(super) const FILE_OPEN_FLAGS: Dword = 0x4200_0000;
pub(super) const WATCH_NOTIFY_FILTER: Dword = 0x011F;
pub(super) const INFINITE: Dword = 0xFFFF_FFFF;
pub(super) const WAIT_OBJECT_0: Dword = 0;
pub(super) const WAIT_STOP_SIGNALED: Dword = WAIT_OBJECT_0 + 1;
pub(super) const ERROR_OPERATION_ABORTED: Dword = 995;
pub(super) const ERROR_IO_PENDING: Dword = 997;
const LONG_PATH_THRESHOLD: usize = 240;

#[repr(C)]
pub(super) struct Overlapped {
    pub(super) internal: usize,
    pub(super) internal_high: usize,
    pub(super) offset: u32,
    pub(super) offset_high: u32,
    pub(super) h_event: Handle,
}

#[link(name = "kernel32")]
extern "system" {
    pub(super) fn CreateFileW(
        name: *const u16,
        access: Dword,
        share: Dword,
        sec: *const c_void,
        disp: Dword,
        flags: Dword,
        tmpl: Handle,
    ) -> Handle;
    pub(super) fn ReadDirectoryChangesW(
        dir: Handle,
        buf: *mut c_void,
        len: Dword,
        subtree: Bool,
        filter: Dword,
        bytes: *mut Dword,
        ovl: *mut Overlapped,
        comp: *const c_void,
    ) -> Bool;
    pub(super) fn CreateEventW(
        sec: *const c_void,
        manual: Bool,
        init: Bool,
        name: *const u16,
    ) -> Handle;
    pub(super) fn SetEvent(event: Handle) -> Bool;
    pub(super) fn ResetEvent(event: Handle) -> Bool;
    pub(super) fn WaitForMultipleObjects(
        count: Dword,
        handles: *const Handle,
        all: Bool,
        ms: Dword,
    ) -> Dword;
    pub(super) fn GetOverlappedResult(
        file: Handle,
        ovl: *mut Overlapped,
        bytes: *mut Dword,
        wait: Bool,
    ) -> Bool;
    pub(super) fn CancelIoEx(file: Handle, ovl: *mut Overlapped) -> Bool;
    pub(super) fn CloseHandle(obj: Handle) -> Bool;
    pub(super) fn GetLastError() -> Dword;
}

pub(super) struct OwnedHandle(pub(super) Handle);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Preconditions: `self.0` is a valid non-null Win32 HANDLE;
            // Invariants: `OwnedHandle` exclusively owns this kernel handle;
            // Postconditions: Kernel handle reference is released once on drop.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(super) struct StopEventHandle(pub(super) OwnedHandle);
// SAFETY: Preconditions: Wraps a valid Win32 manual-reset event HANDLE;
// Invariants: Win32 event handles are thread-safe across threads;
// Postconditions: Ownership transfer preserves valid handle lifetime.
unsafe impl Send for StopEventHandle {}
// SAFETY: Preconditions: Shared access only invokes `SetEvent` or `WaitForMultipleObjects`;
// Invariants: Kernel synchronizes concurrent event signaling and waits;
// Postconditions: No unsynchronized Rust memory aliasing occurs.
unsafe impl Sync for StopEventHandle {}

impl StopEventHandle {
    pub(super) fn new() -> Option<Self> {
        // SAFETY: Preconditions: Null attributes/name select default unnamed event;
        // Invariants: Manual-reset (`1`) non-signaled (`0`) event created cleanly;
        // Postconditions: Non-null return is wrapped immediately in `OwnedHandle`.
        let handle = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        (!handle.is_null()).then(|| Self(OwnedHandle(handle)))
    }
    pub(super) fn signal(&self) {
        // SAFETY: Preconditions: `self.0 .0` is an open event HANDLE held by `Arc`;
        // Invariants: Handle stays valid for `&self` borrow;
        // Postconditions: Manual-reset stop event transitions to signaled state.
        unsafe {
            let _ = SetEvent(self.0 .0);
        }
    }
}

pub(super) struct InFlightIrpGuard {
    pub(super) dir_handle: Handle,
    pub(super) overlapped_ptr: *mut Overlapped,
    pub(super) in_flight: bool,
}

impl Drop for InFlightIrpGuard {
    fn drop(&mut self) {
        if self.in_flight {
            let mut ignored: Dword = 0;
            // SAFETY: Preconditions: `dir_handle` is open and `overlapped_ptr` points to stack
            //   storage dropped strictly after this guard (reverse declaration order);
            // Invariants: `in_flight` tracks whether a kernel IRP owns `overlapped_ptr` + `buffer`;
            // Postconditions: Pending IRP is canceled and drained before buffer/overlapped drop.
            unsafe {
                let _ = CancelIoEx(self.dir_handle, self.overlapped_ptr);
                let _ = GetOverlappedResult(self.dir_handle, self.overlapped_ptr, &mut ignored, 1);
            }
            self.in_flight = false;
        }
    }
}

pub(super) fn encode_windows_watch_path(worktree_root: &Path) -> Option<Vec<u16>> {
    let abs_owned;
    let target = if worktree_root.is_absolute() {
        worktree_root
    } else {
        abs_owned = std::env::current_dir().ok()?.join(worktree_root);
        abs_owned.as_path()
    };
    let mut normalized: Vec<u16> = Vec::with_capacity(target.as_os_str().len() + 16);
    for unit in target.as_os_str().encode_wide() {
        if unit == 0 {
            return None;
        }
        normalized.push(if unit == u16::from(b'/') {
            u16::from(b'\\')
        } else {
            unit
        });
    }
    let bs = u16::from(b'\\');
    let has_prefix = normalized.starts_with(&[bs, bs, u16::from(b'?'), bs])
        || normalized.starts_with(&[bs, bs, u16::from(b'.'), bs]);
    if !has_prefix && normalized.len() >= LONG_PATH_THRESHOLD {
        let mut extended = Vec::with_capacity(normalized.len() + 9);
        if normalized.starts_with(&[bs, bs]) {
            extended.extend(r"\\?\UNC\".encode_utf16());
            extended.extend_from_slice(&normalized[2..]);
        } else {
            extended.extend(r"\\?\".encode_utf16());
            extended.extend_from_slice(&normalized);
        }
        extended.push(0);
        return Some(extended);
    }
    normalized.push(0);
    Some(normalized)
}

pub(super) fn parse_notify_records(
    slice: &[u8],
    path_buf: &mut String,
    out_paths: &mut Vec<String>,
) -> Result<(), ()> {
    out_paths.clear();
    let mut offset = 0usize;
    while offset < slice.len() {
        let record = slice
            .get(offset..)
            .filter(|rem| rem.len() >= 12)
            .ok_or(())?;
        let next_offset = u32::from_le_bytes([record[0], record[1], record[2], record[3]]) as usize;
        let name_bytes =
            u32::from_le_bytes([record[8], record[9], record[10], record[11]]) as usize;
        if !name_bytes.is_multiple_of(2) {
            return Err(());
        }
        let name_end = 12usize.checked_add(name_bytes).ok_or(())?;
        let utf16_slice = record.get(12..name_end).ok_or(())?;
        decode_and_push_path(utf16_slice, path_buf, out_paths)?;
        if next_offset == 0 {
            return Ok(());
        }
        let next = offset.checked_add(next_offset).ok_or(())?;
        if next_offset < name_end || next <= offset || next >= slice.len() {
            return Err(());
        }
        offset = next;
    }
    Ok(())
}

fn decode_and_push_path(
    utf16_bytes: &[u8],
    path_buf: &mut String,
    out_paths: &mut Vec<String>,
) -> Result<(), ()> {
    path_buf.clear();
    let (pairs, remainder) = utf16_bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(());
    }
    for decoded in char::decode_utf16(pairs.iter().map(|pair| u16::from_le_bytes(*pair))) {
        match decoded {
            Ok('\\') => path_buf.push('/'),
            Ok(ch) => path_buf.push(ch),
            Err(_) => return Err(()),
        }
    }
    let mut trimmed = path_buf.as_str();
    while let Some(rest) = trimmed
        .strip_prefix("./")
        .or_else(|| trimmed.strip_prefix('/'))
    {
        trimmed = rest;
    }
    if !trimmed.is_empty()
        && (super::super::is_cookie_rel_path(trimmed)
            || !super::super::is_ignored_watch_rel_path(trimmed))
    {
        out_paths.push(String::from(trimmed));
    }
    Ok(())
}
