//! Module: taxis_cmd::verify_exec_job — Process-Group & Win32 Job-Object Isolation
//! File Path: src/bin/taxis_cmd/verify_exec_job.rs
//! Architecture Role: Ensures `taxis verify --exec` terminates the entire descendant process
//!   tree on timeout or guard drop instead of stranding spawned compilers or test runners.
//! Dependencies & Triggers: Invoked exclusively by `verify_exec_runner`.
//! Responsibilities: Bind child shells to a Win32 Job Object (`KILL_ON_JOB_CLOSE`) or Unix
//!   process group (`pgid`) and provide synchronous tree termination + RAII handle cleanup.
//! Exit Semantics & Design Rationale: Uses direct `kernel32`/`libc` FFI with explicit `// SAFETY:`
//!   contracts (`FGT-SAF-001`) so zero external crate dependencies are introduced.

use std::process::{Child, Command};

#[cfg(windows)]
mod platform {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Child, Command};

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(
            lp_job_attributes: *const core::ffi::c_void,
            lp_name: *const u16,
        ) -> *mut core::ffi::c_void;
        fn SetInformationJobObject(
            h_job: *mut core::ffi::c_void,
            job_object_information_class: i32,
            lp_job_object_information: *const core::ffi::c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(
            h_job: *mut core::ffi::c_void,
            h_process: *mut core::ffi::c_void,
        ) -> i32;
        fn TerminateJobObject(h_job: *mut core::ffi::c_void, u_exit_code: u32) -> i32;
        fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
    }

    const JOB_OBJECT_EXTENDED_LIMIT_INFO_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    pub(super) struct GuardInner {
        job_handle: *mut core::ffi::c_void,
    }

    impl GuardInner {
        pub(super) fn prepare(_cmd: &mut Command) -> Self {
            // SAFETY:
            // - Preconditions: Both security attributes and job name are null for an anonymous job.
            // - Invariants: Win32 creates a fresh private job object or returns null on failure.
            // - Postconditions: Non-null handles are owned exclusively by `GuardInner` until `Drop`.
            let job_handle = unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) };
            if !job_handle.is_null() {
                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let info_len =
                    u32::try_from(size_of::<JobObjectExtendedLimitInformation>()).unwrap_or(0);
                // SAFETY:
                // - Preconditions: `job_handle` is non-null and `info` is validly aligned on the stack.
                // - Invariants: Class 9 matches `JobObjectExtendedLimitInformation` and `info_len` matches its byte size.
                // - Postconditions: Sets `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so handle close terminates descendants.
                let _ = unsafe {
                    SetInformationJobObject(
                        job_handle,
                        JOB_OBJECT_EXTENDED_LIMIT_INFO_CLASS,
                        (&info as *const JobObjectExtendedLimitInformation).cast(),
                        info_len,
                    )
                };
            }
            Self { job_handle }
        }

        pub(super) fn attach(&mut self, child: &Child) {
            if self.job_handle.is_null() {
                return;
            }
            let proc_handle = child.as_raw_handle();
            // SAFETY:
            // - Preconditions: `self.job_handle` is non-null and `child` holds an open process handle.
            // - Invariants: `proc_handle` is borrowed only during this call while `&Child` stays valid.
            // - Postconditions: Root shell and future spawned descendants inherit membership in `self.job_handle`.
            let _ = unsafe { AssignProcessToJobObject(self.job_handle, proc_handle.cast()) };
        }

        pub(super) fn terminate(&self, child: &mut Child) {
            if !self.job_handle.is_null() {
                // SAFETY:
                // - Preconditions: `self.job_handle` is a live kernel job object owned by `self`.
                // - Invariants: Exit code 124 matches POSIX-style timeout termination for all job processes.
                // - Postconditions: Terminates root and descendant processes bound to `self.job_handle`.
                let _ = unsafe { TerminateJobObject(self.job_handle, 124) };
            }
            let _ = child.kill();
        }
    }

    impl Drop for GuardInner {
        fn drop(&mut self) {
            if !self.job_handle.is_null() {
                // SAFETY:
                // - Preconditions: `self.job_handle` is valid and closed at most once during `Drop`.
                // - Invariants: Pointer is cleared immediately to prevent reuse or double-close.
                // - Postconditions: Releases kernel handle and triggers `KILL_ON_JOB_CLOSE` cleanup.
                unsafe {
                    CloseHandle(self.job_handle);
                }
                self.job_handle = core::ptr::null_mut();
            }
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    #[link(name = "c")]
    extern "C" {
        fn kill(pid: core::ffi::c_int, sig: core::ffi::c_int) -> core::ffi::c_int;
    }

    pub(super) struct GuardInner {
        pgid: Option<core::ffi::c_int>,
    }

    impl GuardInner {
        pub(super) fn prepare(cmd: &mut Command) -> Self {
            cmd.process_group(0);
            Self { pgid: None }
        }

        pub(super) fn attach(&mut self, child: &Child) {
            self.pgid = core::ffi::c_int::try_from(child.id()).ok();
        }

        pub(super) fn terminate(&self, child: &mut Child) {
            if let Some(pgid) = self.pgid.filter(|&id| id > 0) {
                const SIGKILL: core::ffi::c_int = 9;
                // SAFETY:
                // - Preconditions: `pgid` was derived from the spawned `Child` leader of a private group.
                // - Invariants: Passing `-pgid` with `pgid > 0` signals only that dedicated process group.
                // - Postconditions: Kills the shell and all descendants spawned inside the isolated group.
                let _ = unsafe { kill(-pgid, SIGKILL) };
            }
            let _ = child.kill();
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    use std::process::{Child, Command};

    pub(super) struct GuardInner;

    impl GuardInner {
        pub(super) fn prepare(_cmd: &mut Command) -> Self {
            Self
        }

        pub(super) fn attach(&mut self, _child: &Child) {}

        pub(super) fn terminate(&self, child: &mut Child) {
            let _ = child.kill();
        }
    }
}

/// RAII process-tree isolation guard bound to one spawned verification command.
pub(super) struct ProcessTreeGuard {
    inner: platform::GuardInner,
}

impl ProcessTreeGuard {
    /// Configures `cmd` before spawning so descendants stay confined to one OS process tree.
    pub(super) fn prepare(cmd: &mut Command) -> Self {
        Self {
            inner: platform::GuardInner::prepare(cmd),
        }
    }

    /// Binds a freshly spawned `child` process into the isolation group or Win32 job object.
    pub(super) fn attach(&mut self, child: &Child) {
        self.inner.attach(child);
    }

    /// Terminates the spawned process and all descendants, falling back to `child.kill()`.
    pub(super) fn terminate(&self, child: &mut Child) {
        self.inner.terminate(child);
    }
}
