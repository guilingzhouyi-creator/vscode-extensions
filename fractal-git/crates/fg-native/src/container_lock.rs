//! Module: fg-native — TAXC Container Advisory File Lock
//! File Path: crates/fg-native/src/container_lock.rs
//! Architecture Role: Cross-process exclusive advisory locking on `<repo.txc>.lock` used to
//!   serialize concurrent TAXC container mutations and blackboard updates.
//! Dependencies & Triggers: Consumed by `container.rs`, `document_patch.rs`, and `fg-topology`.
//! Responsibilities: Acquire and release OS advisory locks (`LockFileEx` on Windows, `flock` on
//!   Unix) with bounded exponential backoff and leak-free RAII `Drop` release.
//! Exit Semantics & Design Rationale:
//!   - Preserves existing lock-file contents without truncation (`OPEN_ALWAYS` / `truncate(false)`),
//!     because peers may hold an open descriptor on the same inode.
//!   - Every `unsafe` FFI block carries an explicit 3-part `// SAFETY:` proof (`FGT-SAF-001`).

use std::path::Path;

use crate::error::{NativeError, NativeResult};

/// Properly aligned Win32 `OVERLAPPED` ABI structure required by `LockFileEx` on 64-bit Windows.
#[cfg(windows)]
#[repr(C)]
struct Win32Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: *mut core::ffi::c_void,
}

/// Cross-process advisory lock ensuring atomic concurrent access to repository container files.
#[cfg(windows)]
pub struct ContainerFileLock {
    handle: *mut core::ffi::c_void,
}

#[cfg(windows)]
mod win_lock_ffi {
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
        pub(super) fn LockFileEx(
            hFile: *mut core::ffi::c_void,
            dwFlags: u32,
            dwReserved: u32,
            nNumberOfBytesToLockLow: u32,
            nNumberOfBytesToLockHigh: u32,
            lpOverlapped: *mut super::Win32Overlapped,
        ) -> i32;
        pub(super) fn UnlockFile(
            hFile: *mut core::ffi::c_void,
            dwFileOffsetLow: u32,
            dwFileOffsetHigh: u32,
            nNumberOfBytesToUnlockLow: u32,
            nNumberOfBytesToUnlockHigh: u32,
        ) -> i32;
        pub(super) fn CloseHandle(hObject: *mut core::ffi::c_void) -> i32;
    }
}

#[cfg(windows)]
fn open_win_lock_handle(path: &Path) -> NativeResult<*mut core::ffi::c_void> {
    use std::os::windows::ffi::OsStrExt;

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_ALWAYS: u32 = 4;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
    const INVALID_HANDLE_VALUE: *mut core::ffi::c_void = -1isize as *mut core::ffi::c_void;

    let mut wide_path: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide_path.push(0);

    // SAFETY:
    // - Preconditions: `wide_path` is a valid NUL-terminated UTF-16 buffer.
    // - Invariants: Security/template pointers are null; Win32 does not retain `wide_path`.
    // - Postconditions: Returns either `INVALID_HANDLE_VALUE` or a valid open file handle.
    let handle = unsafe {
        win_lock_ffi::CreateFileW(
            wide_path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(NativeError::Io(std::io::Error::last_os_error()));
    }
    Ok(handle)
}

#[cfg(windows)]
fn try_win_lock_handle(handle: *mut core::ffi::c_void) -> NativeResult<bool> {
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;
    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;

    let mut overlapped = Win32Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        event: std::ptr::null_mut(),
    };
    // SAFETY:
    // - Preconditions: `handle` is an open handle; `overlapped` is `#[repr(C)]` zeroed.
    // - Invariants: Synchronous `LOCKFILE_FAIL_IMMEDIATELY` finishes before `overlapped` drops.
    // - Postconditions: Non-zero return guarantees byte 0 is exclusively locked by `handle`.
    let locked = unsafe {
        win_lock_ffi::LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if locked != 0 {
        return Ok(true);
    }
    let err = std::io::Error::last_os_error();
    if matches!(
        err.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    ) {
        return Ok(false);
    }
    Err(NativeError::Io(err))
}

#[cfg(windows)]
fn close_win_lock_handle(handle: *mut core::ffi::c_void) {
    // SAFETY:
    // - Preconditions: `handle` was opened by `CreateFileW` and is not wrapped in `ContainerFileLock`.
    // - Invariants: Closed once before returning on contention or error.
    // - Postconditions: Kernel descriptor is released without leaking.
    unsafe {
        win_lock_ffi::CloseHandle(handle);
    }
}

#[cfg(windows)]
impl ContainerFileLock {
    /// Attempts a single non-blocking exclusive advisory lock acquisition on `path`.
    ///
    /// Returns `Ok(None)` immediately without sleeping or retrying when the lock is held.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] on non-contention Win32 open/lock failures.
    pub fn try_acquire(path: &Path) -> NativeResult<Option<Self>> {
        let handle = open_win_lock_handle(path)?;
        match try_win_lock_handle(handle) {
            Ok(true) => Ok(Some(Self { handle })),
            Ok(false) => {
                close_win_lock_handle(handle);
                Ok(None)
            }
            Err(err) => {
                close_win_lock_handle(handle);
                Err(err)
            }
        }
    }

    /// Acquires an exclusive advisory file lock on `path` within `timeout_ms`.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] on Win32 open failures or `TimedOut` after `timeout_ms`.
    pub fn acquire(path: &Path, timeout_ms: u64) -> NativeResult<Self> {
        let handle = open_win_lock_handle(path)?;
        let start = std::time::Instant::now();
        let timeout = std::time::Duration::from_millis(timeout_ms);
        let mut sleep_ms = 0u64;

        loop {
            match try_win_lock_handle(handle) {
                Ok(true) => return Ok(Self { handle }),
                Ok(false) => {}
                Err(err) => {
                    close_win_lock_handle(handle);
                    return Err(err);
                }
            }

            if start.elapsed() >= timeout {
                break;
            }

            if sleep_ms == 0 {
                std::thread::yield_now();
                sleep_ms = 1;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                sleep_ms = (sleep_ms * 2).min(50);
            }
        }

        close_win_lock_handle(handle);
        Err(NativeError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "timed out waiting for container lock on '{}'",
                path.display()
            ),
        )))
    }
}

#[cfg(windows)]
impl Drop for ContainerFileLock {
    fn drop(&mut self) {
        // SAFETY:
        // - Preconditions: `self.handle` holds the 1-byte lock at offset 0.
        // - Invariants: `Drop` executes once at end of `ContainerFileLock` lifetime.
        // - Postconditions: Byte lock is released and kernel handle is closed.
        unsafe {
            win_lock_ffi::UnlockFile(self.handle, 0, 0, 1, 0);
            win_lock_ffi::CloseHandle(self.handle);
        }
    }
}

/// Cross-process advisory lock ensuring atomic concurrent access to repository container files.
#[cfg(not(windows))]
pub struct ContainerFileLock {
    file: std::fs::File,
}

#[cfg(not(windows))]
fn open_unix_lock_file(path: &Path) -> NativeResult<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o644)
        .open(path)?;
    Ok(file)
}

#[cfg(not(windows))]
fn try_unix_flock(file: &std::fs::File) -> NativeResult<bool> {
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;

    // SAFETY:
    // - Preconditions: `file` is a valid open `File` whose raw fd outlives the call.
    // - Invariants: `LOCK_EX | LOCK_NB` requests a non-blocking advisory lock.
    // - Postconditions: Return `0` guarantees exclusive advisory lock acquisition.
    let lock_status = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if lock_status == 0 {
        return Ok(true);
    }
    let err = std::io::Error::last_os_error();
    if matches!(
        err.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
    ) {
        return Ok(false);
    }
    Err(NativeError::Io(err))
}

#[cfg(not(windows))]
impl ContainerFileLock {
    /// Attempts a single non-blocking exclusive advisory lock acquisition on `path`.
    ///
    /// Returns `Ok(None)` immediately without sleeping or retrying when the lock is held.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] on non-contention open or `flock` failures.
    pub fn try_acquire(path: &Path) -> NativeResult<Option<Self>> {
        let file = open_unix_lock_file(path)?;
        if try_unix_flock(&file)? {
            Ok(Some(Self { file }))
        } else {
            Ok(None)
        }
    }

    /// Acquires an exclusive advisory file lock on `path` within `timeout_ms`.
    ///
    /// # Errors
    ///
    /// Returns [`NativeError::Io`] on open failures or `TimedOut` after `timeout_ms`.
    pub fn acquire(path: &Path, timeout_ms: u64) -> NativeResult<Self> {
        let file = open_unix_lock_file(path)?;
        let start = std::time::Instant::now();
        let timeout = std::time::Duration::from_millis(timeout_ms);
        let mut sleep_ms = 0u64;

        loop {
            if try_unix_flock(&file)? {
                return Ok(Self { file });
            }

            if start.elapsed() >= timeout {
                break;
            }

            if sleep_ms == 0 {
                std::thread::yield_now();
                sleep_ms = 1;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                sleep_ms = (sleep_ms * 2).min(50);
            }
        }

        Err(NativeError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "timed out waiting for container lock on '{}'",
                path.display()
            ),
        )))
    }
}

#[cfg(not(windows))]
impl Drop for ContainerFileLock {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;

        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }

        const LOCK_UN: i32 = 8;
        // SAFETY:
        // - Preconditions: `self.file` is a live open descriptor holding the advisory lock.
        // - Invariants: `Drop` runs once before `self.file` is closed.
        // - Postconditions: Advisory lock on the descriptor is released.
        unsafe {
            flock(self.file.as_raw_fd(), LOCK_UN);
        }
    }
}
