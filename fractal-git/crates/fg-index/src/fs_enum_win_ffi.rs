//! Module: fg-index — Win32 `FindFirstFileExW` FFI & RAII Handle Guard
//! File Path: crates/fg-index/src/fs_enum_win_ffi.rs
//! Architecture Role: Declares raw `kernel32` FFI bindings, ABI-verified `WIN32_FIND_DATAW`
//!   structures, Win32 directory attribute constants, and the `FindHandle` RAII guard.

use std::ffi::c_void;

pub(super) const FIND_EX_INFO_BASIC: i32 = 1;
pub(super) const FIND_EX_SEARCH_NAME_MATCH: i32 = 0;
pub(super) const FIND_FIRST_EX_LARGE_FETCH: u32 = 0x0000_0002;
pub(super) const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(super) const REPARSE_TAG_NAME_SURROGATE_BIT: u32 = 0x2000_0000;
#[cfg(test)]
pub(crate) const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
#[cfg(test)]
pub(crate) const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

pub(super) const ERROR_FILE_NOT_FOUND: i32 = 2;
pub(super) const ERROR_NO_MORE_FILES: i32 = 18;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct FileTime {
    pub(super) dw_low_date_time: u32,
    pub(super) dw_high_date_time: u32,
}

#[repr(C)]
pub(super) struct Win32FindDataW {
    pub(super) dw_file_attributes: u32,
    pub(super) ft_creation_time: FileTime,
    pub(super) ft_last_access_time: FileTime,
    pub(super) ft_last_write_time: FileTime,
    pub(super) n_file_size_high: u32,
    pub(super) n_file_size_low: u32,
    pub(super) dw_reserved0: u32,
    pub(super) dw_reserved1: u32,
    pub(super) c_file_name: [u16; 260],
    pub(super) c_alternate_file_name: [u16; 14],
}

const _: () = assert!(std::mem::size_of::<Win32FindDataW>() == 592);

impl Win32FindDataW {
    pub(super) const fn zeroed() -> Self {
        let zero_ft = FileTime {
            dw_low_date_time: 0,
            dw_high_date_time: 0,
        };
        Self {
            dw_file_attributes: 0,
            ft_creation_time: zero_ft,
            ft_last_access_time: zero_ft,
            ft_last_write_time: zero_ft,
            n_file_size_high: 0,
            n_file_size_low: 0,
            dw_reserved0: 0,
            dw_reserved1: 0,
            c_file_name: [0; 260],
            c_alternate_file_name: [0; 14],
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    pub(super) fn FindFirstFileExW(
        lp_file_name: *const u16,
        f_info_level_id: i32,
        lp_find_file_data: *mut Win32FindDataW,
        f_search_op: i32,
        lp_search_filter: *const c_void,
        dw_additional_flags: u32,
    ) -> *mut c_void;
    pub(super) fn FindNextFileW(
        h_find_file: *mut c_void,
        lp_find_file_data: *mut Win32FindDataW,
    ) -> i32;
    pub(super) fn FindClose(h_find_file: *mut c_void) -> i32;
}

pub(super) struct FindHandle(pub(super) *mut c_void);

impl Drop for FindHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY:
            // - Preconditions: `self.0` was returned by `FindFirstFileExW` and is valid.
            // - Invariants: `Drop` runs at most once when `FindHandle` leaves scope.
            // - Postconditions: Win32 search handle is closed without leaking.
            unsafe {
                FindClose(self.0);
            }
        }
    }
}
