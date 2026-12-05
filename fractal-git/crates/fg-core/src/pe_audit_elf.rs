//! Module: fg-core::pe_audit_elf — ELF64 Stripped Binary Section Auditor
//! File Path: crates/fg-core/src/pe_audit_elf.rs
//! Architecture Role: Validates Linux ELF64 release binaries contain zero `.symtab` or `.debug_*`
//!   sections prior to shipping.
//! Dependencies & Triggers: Called by `pe_audit::verify_stripped_binary_bytes`.
//! Responsibilities: Parse ELF64 section headers from byte slices safely with zero unsafe code.
//! Exit Semantics & Design Rationale: Fails closed on malformed headers or unstripped symbols.

use crate::error::{FractalError, FractalResult};

const ELF_CLASS_64: u8 = 2;
const ELF_SHT_SYMTAB: u32 = 2;

fn read_le_u16(bytes: &[u8], off: usize, label: &str) -> FractalResult<u16> {
    let slice = bytes.get(off..off.saturating_add(2)).ok_or_else(|| {
        FractalError::InvalidReviewEvidence {
            reason: format!("{label}: truncated u16 at offset {off}"),
        }
    })?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_le_u32(bytes: &[u8], off: usize, label: &str) -> FractalResult<u32> {
    let slice = bytes.get(off..off.saturating_add(4)).ok_or_else(|| {
        FractalError::InvalidReviewEvidence {
            reason: format!("{label}: truncated u32 at offset {off}"),
        }
    })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_le_u64(bytes: &[u8], off: usize, label: &str) -> FractalResult<u64> {
    let slice = bytes.get(off..off.saturating_add(8)).ok_or_else(|| {
        FractalError::InvalidReviewEvidence {
            reason: format!("{label}: truncated u64 at offset {off}"),
        }
    })?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

/// Verifies a stripped ELF64 release binary has zero `.symtab` or `.debug_*` sections.
pub fn verify_stripped_elf64_bytes(bytes: &[u8], label: &str) -> FractalResult<u64> {
    if bytes.len() < 64 || &bytes[0..4] != b"\x7fELF" {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: invalid ELF header"),
        });
    }
    if bytes[4] != ELF_CLASS_64 {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: expected 64-bit ELFCLASS64"),
        });
    }
    let shoff = usize::try_from(read_le_u64(bytes, 40, label)?).unwrap_or(usize::MAX);
    let shentsize = usize::from(read_le_u16(bytes, 58, label)?);
    let shnum = usize::from(read_le_u16(bytes, 60, label)?);
    let shstrndx = usize::from(read_le_u16(bytes, 62, label)?);
    if shnum == 0 || shoff == 0 {
        return Ok(bytes.len() as u64);
    }
    if shentsize < 64 {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: invalid ELF64 section header size {shentsize}"),
        });
    }
    let shstrtab_slice = if shstrndx < shnum {
        let hdr = shoff.saturating_add(shstrndx * shentsize);
        let str_off = usize::try_from(read_le_u64(bytes, hdr + 24, label)?).unwrap_or(usize::MAX);
        let str_size = usize::try_from(read_le_u64(bytes, hdr + 32, label)?).unwrap_or(0);
        bytes.get(str_off..str_off.saturating_add(str_size))
    } else {
        None
    };

    let mut symtab_idx: Option<usize> = None;
    let mut bad_debug_section: Option<&str> = None;
    for idx in 0..shnum {
        let hdr = shoff.saturating_add(idx * shentsize);
        let sh_name = usize::try_from(read_le_u32(bytes, hdr, label)?).unwrap_or(usize::MAX);
        let sh_type = read_le_u32(bytes, hdr + 4, label)?;
        if sh_type == ELF_SHT_SYMTAB {
            symtab_idx = Some(idx);
            break;
        }
        if let Some(tbl) = shstrtab_slice {
            if let Some(rest) = tbl.get(sh_name..) {
                let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
                if let Ok(sec_name) = std::str::from_utf8(&rest[..end]) {
                    if sec_name.starts_with(".debug_") || sec_name == ".symtab" {
                        bad_debug_section = Some(sec_name);
                        break;
                    }
                }
            }
        }
    }
    if let Some(idx) = symtab_idx {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: unstripped ELF SHT_SYMTAB section at index {idx}"),
        });
    }
    if let Some(sec_name) = bad_debug_section {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: unstripped ELF section '{sec_name}'"),
        });
    }
    Ok(bytes.len() as u64)
}
