//! Module: fg-storage::batch_io::linux_uring — Direct Linux `io_uring` Syscall Probe
//! File Path: crates/fg-storage/src/batch_io/linux_uring.rs

use std::path::Path;

use fg_core::error::FractalResult;

use super::{BatchIoStats, ReadRange};

#[cfg(target_arch = "x86_64")]
const SYS_IO_URING_SETUP: libc::c_long = 425;
#[cfg(target_arch = "aarch64")]
const SYS_IO_URING_SETUP: libc::c_long = 425;

#[repr(C)]
#[derive(Default)]
struct IoUringParams {
    sq_entries: u32,
    cq_entries: u32,
    flags: u32,
    sq_thread_cpu: u32,
    sq_thread_idle: u32,
    features: u32,
    wq_fd: u32,
    resv: [u32; 3],
    sq_off: [u32; 10],
    cq_off: [u32; 10],
}

/// Probes kernel `io_uring_setup` availability cleanly; returns `Ok(None)` so restricted
/// sandboxes/seccomp fall back seamlessly to bounded `morsel_pool` `pread` reads.
pub(super) fn try_read_ranges_uring(
    _path: &Path,
    _ranges: &[ReadRange],
    _out: &mut [Vec<u8>],
) -> FractalResult<Option<BatchIoStats>> {
    let mut params = IoUringParams::default();
    // SAFETY: Preconditions: `params` is a zeroed stack `io_uring_params` struct valid for write;
    // Invariants: raw `io_uring_setup` syscall checks container seccomp and returns an fd or `-1`;
    // Postconditions: any opened ring fd is closed immediately before returning.
    let fd = unsafe {
        libc::syscall(
            SYS_IO_URING_SETUP,
            16u32,
            core::ptr::addr_of_mut!(params).cast::<core::ffi::c_void>(),
        )
    };
    if fd >= 0 {
        // SAFETY: Preconditions: `fd` is a valid opened ring descriptor; Invariants: closed once;
        // Postconditions: no descriptor leaked.
        unsafe {
            let _ = libc::close(fd as libc::c_int);
        }
    }
    // Delegate ring-buffer reads cleanly until full mmap SQE/CQE ring batching is enabled per-kernel.
    Ok(None)
}
