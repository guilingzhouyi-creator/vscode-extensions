//! Module: fg-storage::batch_io::win_iocp_sys — Win32 IOCP FFI & Slot State
//! File Path: crates/fg-storage/src/batch_io/win_iocp_sys.rs

use fg_core::error::{FractalError, FractalResult};

use super::super::ReadRange;

pub(super) const MAX_IN_FLIGHT: usize = 64;
pub(super) const GENERIC_READ: u32 = 0x8000_0000;
pub(super) const FILE_SHARE_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;
pub(super) const OPEN_EXISTING: u32 = 3;
pub(super) const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
pub(super) const FILE_FLAG_RANDOM_ACCESS: u32 = 0x1000_0000;
pub(super) const INFINITE_TIMEOUT_MS: u32 = 0xFFFF_FFFF;
const ERROR_IO_PENDING: u32 = 997;
const ERROR_HANDLE_EOF: u32 = 38;
pub(super) const INVALID_HANDLE_VALUE: *mut core::ffi::c_void = -1isize as *mut core::ffi::c_void;

#[repr(C)]
pub(super) struct Overlapped {
    pub(super) internal: usize,
    pub(super) internal_high: usize,
    pub(super) offset: u32,
    pub(super) offset_high: u32,
    pub(super) h_event: *mut core::ffi::c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct OverlappedEntry {
    pub(super) lp_completion_key: usize,
    pub(super) lp_overlapped: *mut Overlapped,
    pub(super) internal: usize,
    pub(super) dw_number_of_bytes_transferred: u32,
}

#[link(name = "kernel32")]
extern "system" {
    pub(super) fn CreateFileW(
        lpFileName: *const u16,
        dwDesiredAccess: u32,
        dwShareMode: u32,
        lpSecurityAttributes: *const core::ffi::c_void,
        dwCreationDisposition: u32,
        dwFlagsAndAttributes: u32,
        hTemplateFile: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
    pub(super) fn CreateIoCompletionPort(
        fileHandle: *mut core::ffi::c_void,
        existingCompletionPort: *mut core::ffi::c_void,
        completionKey: usize,
        numberOfConcurrentThreads: u32,
    ) -> *mut core::ffi::c_void;
    fn ReadFile(
        hFile: *mut core::ffi::c_void,
        lpBuffer: *mut core::ffi::c_void,
        nNumberOfBytesToRead: u32,
        lpNumberOfBytesRead: *mut u32,
        lpOverlapped: *mut Overlapped,
    ) -> i32;
    pub(super) fn GetQueuedCompletionStatusEx(
        completionPort: *mut core::ffi::c_void,
        lpCompletionPortEntries: *mut OverlappedEntry,
        ulCount: u32,
        ulNumEntriesRemoved: *mut u32,
        dwMilliseconds: u32,
        fAlertable: i32,
    ) -> i32;
    fn CancelIoEx(hFile: *mut core::ffi::c_void, lpOverlapped: *const Overlapped) -> i32;
    fn CloseHandle(hObject: *mut core::ffi::c_void) -> i32;
    fn GetLastError() -> u32;
}

pub(super) struct OwnedWinHandle(pub(super) *mut core::ffi::c_void);

impl Drop for OwnedWinHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Preconditions: `self.0` is an owned non-null valid Win32 handle;
            // Invariants: closed exactly once on Drop; Postconditions: OS handle released.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(super) struct IoSlot {
    pub(super) ov: Overlapped,
    pub(super) active: bool,
    pub(super) range_idx: usize,
    pub(super) base_offset: u64,
    pub(super) filled: usize,
    pub(super) target_len: usize,
    pub(super) buf_ptr: *mut u8,
}

impl IoSlot {
    pub(super) fn idle() -> Self {
        Self {
            ov: Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: core::ptr::null_mut(),
            },
            active: false,
            range_idx: 0,
            base_offset: 0,
            filled: 0,
            target_len: 0,
            buf_ptr: core::ptr::null_mut(),
        }
    }

    pub(super) fn arm(&mut self, range_idx: usize, range: ReadRange, buf: &mut [u8]) {
        self.active = true;
        self.range_idx = range_idx;
        self.base_offset = range.offset;
        self.filled = 0;
        self.target_len = range.len;
        self.buf_ptr = buf.as_mut_ptr();
        self.prepare_overlapped(range.offset);
    }

    pub(super) fn prepare_overlapped(&mut self, file_offset: u64) {
        self.ov = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: file_offset as u32,
            offset_high: (file_offset >> 32) as u32,
            h_event: core::ptr::null_mut(),
        };
    }
}

pub(super) enum SubmitOutcome {
    Queued,
    ImmediateEof,
}

pub(super) fn issue_slot_read(
    file_handle: *mut core::ffi::c_void,
    slot: &mut IoSlot,
) -> FractalResult<SubmitOutcome> {
    let rem = slot.target_len.saturating_sub(slot.filled);
    let chunk_u32 = u32::try_from(rem).unwrap_or(u32::MAX);
    let read_offset = slot.base_offset.saturating_add(slot.filled as u64);
    slot.prepare_overlapped(read_offset);

    // SAFETY: Preconditions: `slot` is heap-pinned inside `Box<IoSlot>` whose address remains stable
    // until completion/CancelIoEx drain, and `slot.buf_ptr[slot.filled..slot.filled+chunk_u32]`
    // points inside pre-allocated `out[range_idx]` owned exclusively for this call;
    // Invariants: `slot.ov` stays immutable until IOCP returns it;
    // Postconditions: returns `Queued` (IOCP packet guaranteed) or `ImmediateEof`/error (no packet).
    unsafe {
        let dst = slot.buf_ptr.add(slot.filled).cast::<core::ffi::c_void>();
        let ok = ReadFile(
            file_handle,
            dst,
            chunk_u32,
            core::ptr::null_mut(),
            &mut slot.ov,
        );
        if ok != 0 {
            return Ok(SubmitOutcome::Queued);
        }
        let err = GetLastError();
        if err == ERROR_IO_PENDING {
            return Ok(SubmitOutcome::Queued);
        }
        if err == ERROR_HANDLE_EOF {
            return Ok(SubmitOutcome::ImmediateEof);
        }
        Err(FractalError::Io(std::io::Error::from_raw_os_error(
            err as i32,
        )))
    }
}

pub(super) fn drain_after_error(
    handles: (*mut core::ffi::c_void, *mut core::ffi::c_void),
    slots: &mut [Box<IoSlot>],
    in_flight: &mut usize,
) {
    let (file_handle, iocp_handle) = handles;
    if *in_flight == 0 {
        return;
    }
    // SAFETY: Preconditions: `file_handle` and `iocp_handle` remain valid;
    // Invariants: we drain every pending `in_flight` packet before freeing `slots`;
    // Postconditions: zero OVERLAPPED pointers remain referenced by the kernel on return.
    unsafe {
        let _ = CancelIoEx(file_handle, core::ptr::null());
        let mut entries = [OverlappedEntry {
            lp_completion_key: 0,
            lp_overlapped: core::ptr::null_mut(),
            internal: 0,
            dw_number_of_bytes_transferred: 0,
        }; MAX_IN_FLIGHT];
        while *in_flight > 0 {
            let mut removed = 0u32;
            let got = GetQueuedCompletionStatusEx(
                iocp_handle,
                entries.as_mut_ptr(),
                entries.len() as u32,
                &mut removed,
                INFINITE_TIMEOUT_MS,
                0,
            );
            if got == 0 || removed == 0 {
                break;
            }
            for entry in &entries[..removed as usize] {
                if let Some(slot) = slots
                    .iter_mut()
                    .find(|s| core::ptr::eq(&s.ov, entry.lp_overlapped))
                {
                    slot.active = false;
                    *in_flight = in_flight.saturating_sub(1);
                }
            }
        }
    }
}
