//! Module: fg-storage — UStar TAR Header Parser & Validator
//! File Path: crates/fg-storage/src/in_place/tar_header.rs
//! Architecture Role: Parses fixed 512-byte UStar/V7 tar headers, validates octal numeric fields,
//!   verifies UStar header checksums, and rejects unsafe non-regular member typeflags.
//! Dependencies & Triggers: Consumed by `crate::in_place::tar_extractor`.
//!
//! Domain Governance Rules: FGT-STO-001, FGT-COR-001, FGT-SAF-001.

use fg_core::error::{FractalError, FractalResult};

/// Size of a fixed-layout UStar header block, in bytes.
pub(crate) const TAR_BLOCK_SIZE: usize = 512;

/// Description of an indexed Tar archive member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TarMember {
    /// Relative path inside the tar archive.
    pub name: String,
    /// Absolute byte offset of the 512-byte header block from file start.
    pub header_offset: u64,
    /// Payload byte size.
    pub size: u64,
    /// Total block size including 512-byte header and 512-byte alignment padding.
    pub total_span: u64,
    /// POSIX file mode.
    pub mode: u32,
    /// Modification timestamp.
    pub mtime: i64,
    /// Whether this entry is a directory.
    pub is_dir: bool,
}

/// Fixed-layout UStar fields shared by on-disk indexing and in-memory stream extraction.
pub(crate) struct TarHeaderFields {
    /// Relative path inside the tar archive.
    pub(crate) name: String,
    /// POSIX file mode.
    pub(crate) mode: u32,
    /// Payload byte size.
    pub(crate) size: u64,
    /// Modification timestamp.
    pub(crate) mtime: i64,
    /// Whether this entry is a directory.
    pub(crate) is_dir: bool,
}

/// Parses null/space-terminated octal numbers in tar headers, rejecting non-octal characters.
pub fn parse_tar_octal(octal_bytes: &[u8]) -> Option<u64> {
    let raw_str = std::str::from_utf8(octal_bytes).ok()?;
    let trimmed = raw_str.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if trimmed.is_empty() {
        return Some(0);
    }
    if !trimmed.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return None;
    }
    u64::from_str_radix(trimmed, 8).ok()
}

/// Parses a required octal field, failing with `CorruptStore` on invalid encoding or overflow.
fn parse_header_octal(field: &[u8], field_name: &str, member_name: &str) -> FractalResult<u64> {
    parse_tar_octal(field).ok_or_else(|| {
        FractalError::CorruptStore(format!(
            "tar member '{member_name}' has invalid octal {field_name} field"
        ))
    })
}

/// Reads a NUL-terminated UTF-8 string slice from a fixed-width tar header field.
fn read_nul_terminated_field(slice: &[u8]) -> String {
    let len = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..len]).into_owned()
}

/// Validates the UStar checksum when UStar magic (`ustar`) is present in bytes `257..262`.
fn validate_ustar_checksum(header: &[u8; TAR_BLOCK_SIZE], member_name: &str) -> FractalResult<()> {
    if &header[257..262] != b"ustar" {
        return Ok(());
    }
    let checksum_field = &header[148..156];
    let raw_chk = std::str::from_utf8(checksum_field).map_err(|_| {
        FractalError::CorruptStore(format!(
            "tar member '{member_name}' has non-UTF-8 UStar checksum"
        ))
    })?;
    if raw_chk
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .is_empty()
    {
        return Err(FractalError::CorruptStore(format!(
            "tar member '{member_name}' is missing UStar header checksum"
        )));
    }
    let stored_sum = parse_header_octal(checksum_field, "checksum", member_name)?;
    let expected_sum: u64 = header[..148]
        .iter()
        .chain(header[156..].iter())
        .map(|&b| u64::from(b))
        .sum::<u64>()
        + 8 * u64::from(b' ');
    if stored_sum != expected_sum {
        return Err(FractalError::CorruptStore(format!(
            "tar member '{member_name}' UStar checksum mismatch ({stored_sum:#o} != {expected_sum:#o})"
        )));
    }
    Ok(())
}

/// Parses and validates the fixed-layout 512-byte UStar/V7 header block into its semantic fields.
pub(crate) fn parse_tar_header_block(
    header: &[u8; TAR_BLOCK_SIZE],
) -> FractalResult<TarHeaderFields> {
    let base_name = read_nul_terminated_field(&header[0..100]);
    let name = if &header[257..262] == b"ustar" && header[345] != 0 {
        let prefix = read_nul_terminated_field(&header[345..500]);
        if prefix.is_empty() {
            base_name
        } else {
            format!("{prefix}/{base_name}")
        }
    } else {
        base_name
    };

    validate_ustar_checksum(header, &name)?;

    let mode_u64 = parse_header_octal(&header[100..108], "mode", &name)?;
    let mode = u32::try_from(mode_u64).map_err(|_| {
        FractalError::CorruptStore(format!("tar member '{name}' mode overflows u32"))
    })?;
    let _uid = parse_header_octal(&header[108..116], "uid", &name)?;
    let _gid = parse_header_octal(&header[116..124], "gid", &name)?;
    let size = parse_header_octal(&header[124..136], "size", &name)?;
    let mtime_u64 = parse_header_octal(&header[136..148], "mtime", &name)?;
    let mtime = i64::try_from(mtime_u64).map_err(|_| {
        FractalError::CorruptStore(format!("tar member '{name}' mtime overflows i64"))
    })?;

    let typeflag = header[156];
    let is_dir = match typeflag {
        b'0' | 0 => {
            if name.ends_with('/') {
                if size != 0 {
                    return Err(FractalError::CorruptStore(format!(
                        "tar directory member '{name}' declares non-zero payload size {size}"
                    )));
                }
                true
            } else {
                false
            }
        }
        b'5' => {
            if size != 0 {
                return Err(FractalError::CorruptStore(format!(
                    "tar directory member '{name}' declares non-zero payload size {size}"
                )));
            }
            true
        }
        other => {
            return Err(FractalError::PolicyViolation(format!(
                "tar member '{name}' uses unsupported or unsafe typeflag '{}'",
                char::from(other).escape_default()
            )));
        }
    };

    Ok(TarHeaderFields {
        name,
        mode,
        size,
        mtime,
        is_dir,
    })
}
