//! Module: fg-core::pe_audit — Pure-Rust Stripped PE32+ & ELF64 Binary Auditor
//! File Path: crates/fg-core/src/pe_audit.rs
//! Architecture Role: Validates compiled release binaries for stripped debug symbols, absence
//!   of COFF/PDB/DWARF artifacts, and structural DebugDirectory hygiene (aligned with Maint).
//! Dependencies & Triggers: Invoked by `taxis-dev verify-prod` and release build gates.
//! Responsibilities: Parse PE32+/ELF64 headers from byte slices safely with zero unsafe code.
//! Exit Semantics & Design Rationale: Rejects truncated headers, COFF symbol tables, CodeView
//!   PDB pointers, and unstripped `.debug_*`/`.symtab` sections fail-closed.

use serde::Serialize;

use crate::error::{FractalError, FractalResult};

/// Non-debug MSVC/Windows DebugDirectory entry types allowed in stripped PE32+ binaries:
/// 12 = POGO, 13 = ILTCG, 16 = REPRO, 20 = EX_DLLCHARACTERISTICS (CET/EHGUARD).
pub const ALLOWED_STRUCTURAL_DEBUG_TYPES: &[u32] = &[12, 13, 16, 20];

const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_ARM64: u16 = 0xAA64;
const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B;

/// Audited summary of a PE32+ binary header and symbol/debug directory metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PeAuditInfo {
    /// Total file size in bytes.
    pub bytes: u64,
    /// Whether the image carries 64-bit PE32+ optional header (`0x020B`) for AMD64/ARM64.
    pub is_pe32_plus: bool,
    /// Non-zero when COFF symbol table offset is present (unstripped GNU/COFF symbols).
    pub pointer_to_symbol_table: u32,
    /// Non-zero when COFF symbol records are present.
    pub number_of_symbols: u32,
    /// Relative virtual address of DataDirectory[6] (DebugDirectory).
    pub debug_rva: u32,
    /// Byte size of DataDirectory[6] (DebugDirectory).
    pub debug_size: u32,
}

impl PeAuditInfo {
    /// Returns `true` when COFF symbols and DebugDirectory are completely empty.
    #[must_use]
    pub const fn is_clean_stripped(&self) -> bool {
        self.is_pe32_plus
            && self.pointer_to_symbol_table == 0
            && self.number_of_symbols == 0
            && self.debug_rva == 0
            && self.debug_size == 0
    }
}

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

fn parse_pe_header_layout(bytes: &[u8], label: &str) -> FractalResult<(PeAuditInfo, usize, u16)> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: missing MZ DOS signature"),
        });
    }
    let pe_off = usize::try_from(read_le_u32(bytes, 0x3C, label)?).map_err(|_| {
        FractalError::InvalidReviewEvidence {
            reason: format!("{label}: e_lfanew overflow"),
        }
    })?;
    let sig = bytes.get(pe_off..pe_off.saturating_add(4)).ok_or_else(|| {
        FractalError::InvalidReviewEvidence {
            reason: format!("{label}: truncated PE signature"),
        }
    })?;
    if sig != b"PE\0\0" {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: missing PE\\0\\0 header"),
        });
    }

    let coff = pe_off + 4;
    let machine = read_le_u16(bytes, coff, label)?;
    let num_sections = read_le_u16(bytes, coff + 2, label)?;
    let pointer_to_symbol_table = read_le_u32(bytes, coff + 8, label)?;
    let number_of_symbols = read_le_u32(bytes, coff + 12, label)?;
    let opt_size = usize::from(read_le_u16(bytes, coff + 16, label)?);
    let opt_off = coff + 20;
    let magic = read_le_u16(bytes, opt_off, label)?;
    let is_pe32_plus = (machine == IMAGE_FILE_MACHINE_AMD64 || machine == IMAGE_FILE_MACHINE_ARM64)
        && magic == IMAGE_NT_OPTIONAL_HDR64_MAGIC;
    if !is_pe32_plus || opt_size < 160 {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!(
                "{label}: expected 64-bit PE32+ image (machine={machine:#x}, magic={magic:#x})"
            ),
        });
    }

    // PE32+: DataDirectory starts at optional_header + 112; index 6 (Debug) is at + 48 = + 160.
    let num_dirs = read_le_u32(bytes, opt_off + 108, label)?;
    let (debug_rva, debug_size) = if num_dirs > 6 {
        (
            read_le_u32(bytes, opt_off + 160, label)?,
            read_le_u32(bytes, opt_off + 164, label)?,
        )
    } else {
        (0, 0)
    };

    let info = PeAuditInfo {
        bytes: bytes.len() as u64,
        is_pe32_plus,
        pointer_to_symbol_table,
        number_of_symbols,
        debug_rva,
        debug_size,
    };
    Ok((info, opt_off + opt_size, num_sections))
}

#[derive(Clone, Copy)]
struct SectionTableSpec {
    sec_off: usize,
    num_sections: u16,
}

fn rva_to_file_offset(bytes: &[u8], sections: SectionTableSpec, rva: u32) -> Option<usize> {
    for idx in 0..usize::from(sections.num_sections) {
        let entry = sections.sec_off.checked_add(idx * 40)?;
        if entry.checked_add(40)? > bytes.len() {
            return None;
        }
        let virt_size = read_le_u32(bytes, entry + 8, "sec").ok()?;
        let virt_addr = read_le_u32(bytes, entry + 12, "sec").ok()?;
        let raw_size = read_le_u32(bytes, entry + 16, "sec").ok()?;
        let raw_ptr = read_le_u32(bytes, entry + 20, "sec").ok()?;
        let span = virt_size.max(raw_size);
        if rva >= virt_addr && rva < virt_addr.saturating_add(span) {
            return usize::try_from(raw_ptr.checked_add(rva - virt_addr)?).ok();
        }
    }
    None
}

fn verify_debug_directory_clean(
    bytes: &[u8],
    sections: SectionTableSpec,
    info: &PeAuditInfo,
    label: &str,
) -> FractalResult<()> {
    if info.debug_rva == 0 || info.debug_size == 0 {
        return Ok(());
    }
    if !info.debug_size.is_multiple_of(28) {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!(
                "{label}: DebugDirectory size {} is not a multiple of 28",
                info.debug_size
            ),
        });
    }
    let file_off = rva_to_file_offset(bytes, sections, info.debug_rva).ok_or_else(|| {
        FractalError::InvalidReviewEvidence {
            reason: format!("{label}: unmapped DebugDirectory RVA {:#x}", info.debug_rva),
        }
    })?;
    let entry_count = usize::try_from(info.debug_size / 28).unwrap_or(usize::MAX);
    let mut forbidden: Option<(usize, u32)> = None;
    for idx in 0..entry_count {
        let off = file_off.saturating_add(idx * 28);
        let entry_type = read_le_u32(bytes, off + 12, label)?;
        if !ALLOWED_STRUCTURAL_DEBUG_TYPES.contains(&entry_type) {
            forbidden = Some((idx, entry_type));
            break;
        }
    }
    if let Some((idx, entry_type)) = forbidden {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!(
                "{label}: forbidden PE DebugDirectory entry type {entry_type} at index {idx}"
            ),
        });
    }
    Ok(())
}

/// Inspects a PE32+ image byte buffer and returns parsed symbol/debug header metadata.
pub fn inspect_pe_bytes(bytes: &[u8], label: &str) -> FractalResult<PeAuditInfo> {
    let (info, _, _) = parse_pe_header_layout(bytes, label)?;
    Ok(info)
}

/// Verifies a Windows PE32+ release binary has zero COFF symbols and zero PDB/CodeView debug entries.
pub fn verify_stripped_pe32_plus_bytes(bytes: &[u8], label: &str) -> FractalResult<PeAuditInfo> {
    let (info, sec_off, num_sections) = parse_pe_header_layout(bytes, label)?;
    if info.pointer_to_symbol_table != 0 || info.number_of_symbols != 0 {
        return Err(FractalError::InvalidReviewEvidence {
            reason: format!(
                "{label}: unstripped COFF symbol table (ptr={}, count={})",
                info.pointer_to_symbol_table, info.number_of_symbols
            ),
        });
    }
    verify_debug_directory_clean(
        bytes,
        SectionTableSpec {
            sec_off,
            num_sections,
        },
        &info,
        label,
    )?;
    Ok(info)
}

/// Verifies a stripped ELF64 release binary has zero `.symtab` or `.debug_*` sections.
pub use crate::pe_audit_elf::verify_stripped_elf64_bytes;

/// Dispatches native executable binary stripping audit (`PE32+` on Windows or `ELF64` on Linux).
pub fn verify_stripped_binary_bytes(bytes: &[u8], label: &str) -> FractalResult<u64> {
    if bytes.starts_with(b"MZ") {
        verify_stripped_pe32_plus_bytes(bytes, label).map(|info| info.bytes)
    } else if bytes.starts_with(b"\x7fELF") {
        verify_stripped_elf64_bytes(bytes, label)
    } else {
        Err(FractalError::InvalidReviewEvidence {
            reason: format!("{label}: unrecognized executable header (expected MZ PE32+ or ELF64)"),
        })
    }
}

#[cfg(test)]
#[path = "pe_audit_tests.rs"]
mod tests;
