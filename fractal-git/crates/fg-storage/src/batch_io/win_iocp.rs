//! Module: fg-storage::batch_io::win_iocp — Win32 Overlapped IOCP Batch Reader
//! File Path: crates/fg-storage/src/batch_io/win_iocp.rs

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use fg_core::error::{FractalError, FractalResult};

use super::{BatchIoStats, ReadRange};

#[path = "win_iocp_sys.rs"]
mod sys;

use sys::{
    drain_after_error, issue_slot_read, CreateFileW, CreateIoCompletionPort,
    GetQueuedCompletionStatusEx, IoSlot, OverlappedEntry, OwnedWinHandle, SubmitOutcome,
    FILE_FLAG_OVERLAPPED, FILE_FLAG_RANDOM_ACCESS, FILE_SHARE_ALL, GENERIC_READ,
    INFINITE_TIMEOUT_MS, INVALID_HANDLE_VALUE, MAX_IN_FLIGHT, OPEN_EXISTING,
};

/// Reads `ranges` concurrently through a Win32 IOCP overlapped queue.
pub(super) fn try_read_ranges_iocp(
    path: &Path,
    ranges: &[ReadRange],
    out: &mut [Vec<u8>],
) -> FractalResult<Option<BatchIoStats>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);

    // SAFETY: Preconditions: `wide` is NUL-terminated UTF-16; Invariants: handle wrapped in RAII;
    // Postconditions: either returns `INVALID_HANDLE_VALUE` error or valid overlapped handle.
    let raw_file = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_ALL,
            core::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | FILE_FLAG_RANDOM_ACCESS,
            core::ptr::null_mut(),
        )
    };
    if raw_file == INVALID_HANDLE_VALUE {
        return Err(FractalError::Io(std::io::Error::last_os_error()));
    }
    let file = OwnedWinHandle(raw_file);

    // SAFETY: Preconditions: `file.0` is valid overlapped handle;
    // Invariants: IOCP handle wrapped immediately in `OwnedWinHandle`;
    // Postconditions: file handle is bound to `iocp`.
    let raw_iocp = unsafe { CreateIoCompletionPort(file.0, core::ptr::null_mut(), 0, 0) };
    if raw_iocp.is_null() {
        return Err(FractalError::Io(std::io::Error::last_os_error()));
    }
    let iocp = OwnedWinHandle(raw_iocp);

    let slot_cap = ranges.len().min(MAX_IN_FLIGHT);
    let mut slots: Vec<Box<IoSlot>> = (0..slot_cap).map(|_| Box::new(IoSlot::idle())).collect();
    let mut next_idx = 0usize;
    let mut in_flight = 0usize;
    let mut completed = 0usize;
    let mut bytes_read = 0u64;

    let result = run_iocp_loop(
        (file.0, iocp.0),
        (ranges, out, &mut slots),
        (
            &mut next_idx,
            &mut in_flight,
            &mut completed,
            &mut bytes_read,
        ),
    );
    if let Err(err) = result {
        drain_after_error((file.0, iocp.0), &mut slots, &mut in_flight);
        return Err(err);
    }

    Ok(Some(BatchIoStats {
        submitted: ranges.len(),
        completed,
        bytes_read,
        used_native_completion: true,
    }))
}

fn fill_idle_slots(
    file_handle: *mut core::ffi::c_void,
    io: (&[ReadRange], &mut [Vec<u8>], &mut [Box<IoSlot>]),
    state: (&mut usize, &mut usize, &mut usize),
) -> FractalResult<()> {
    let (ranges, out, slots) = io;
    let (next_idx, in_flight, completed) = state;
    for slot in slots.iter_mut() {
        if slot.active {
            continue;
        }
        while *next_idx < ranges.len() && ranges[*next_idx].len == 0 {
            *completed += 1;
            *next_idx += 1;
        }
        if *next_idx >= ranges.len() {
            break;
        }
        let idx = *next_idx;
        *next_idx += 1;
        slot.arm(idx, ranges[idx], &mut out[idx]);
        match issue_slot_read(file_handle, slot)? {
            SubmitOutcome::Queued => {
                *in_flight += 1;
            }
            SubmitOutcome::ImmediateEof => {
                slot.active = false;
                return Err(FractalError::CorruptStore(
                    "BatchFileIo IOCP encountered unexpected EOF".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

fn run_iocp_loop(
    handles: (*mut core::ffi::c_void, *mut core::ffi::c_void),
    io: (&[ReadRange], &mut [Vec<u8>], &mut [Box<IoSlot>]),
    counters: (&mut usize, &mut usize, &mut usize, &mut u64),
) -> FractalResult<()> {
    let (file_handle, iocp_handle) = handles;
    let (ranges, out, slots) = io;
    let (next_idx, in_flight, completed, bytes_read) = counters;
    let mut entries = [OverlappedEntry {
        lp_completion_key: 0,
        lp_overlapped: core::ptr::null_mut(),
        internal: 0,
        dw_number_of_bytes_transferred: 0,
    }; MAX_IN_FLIGHT];

    loop {
        fill_idle_slots(
            file_handle,
            (ranges, out, slots),
            (next_idx, in_flight, completed),
        )?;
        if *in_flight == 0 && *next_idx >= ranges.len() {
            break;
        }
        let mut removed = 0u32;
        // SAFETY: Preconditions: `iocp_handle` valid and `entries` holds `MAX_IN_FLIGHT` slots;
        // Invariants: blocks until at least one overlapped packet completes;
        // Postconditions: `entries[..removed]` holds valid completion records.
        let ok = unsafe {
            GetQueuedCompletionStatusEx(
                iocp_handle,
                entries.as_mut_ptr(),
                entries.len() as u32,
                &mut removed,
                INFINITE_TIMEOUT_MS,
                0,
            )
        };
        if ok == 0 {
            return Err(FractalError::Io(std::io::Error::last_os_error()));
        }
        for entry in &entries[..removed as usize] {
            let Some(slot) = slots
                .iter_mut()
                .find(|s| core::ptr::eq(&s.ov, entry.lp_overlapped))
            else {
                continue;
            };
            *in_flight = in_flight.saturating_sub(1);
            let xfer = entry.dw_number_of_bytes_transferred as usize;
            slot.filled = slot.filled.saturating_add(xfer);
            *bytes_read = bytes_read.saturating_add(xfer as u64);
            if slot.filled < slot.target_len {
                if xfer == 0 {
                    slot.active = false;
                    return Err(FractalError::CorruptStore(
                        "BatchFileIo IOCP encountered short EOF".to_owned(),
                    ));
                }
                match issue_slot_read(file_handle, slot)? {
                    SubmitOutcome::Queued => *in_flight += 1,
                    SubmitOutcome::ImmediateEof => {
                        slot.active = false;
                        return Err(FractalError::CorruptStore(
                            "BatchFileIo IOCP hit EOF mid-range".to_owned(),
                        ));
                    }
                }
            } else {
                slot.active = false;
                *completed += 1;
            }
        }
    }
    Ok(())
}
