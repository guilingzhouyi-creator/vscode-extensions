//! Unit tests for `fg_core::pe_audit` stripped binary header verification.

use super::{inspect_pe_bytes, verify_stripped_binary_bytes, verify_stripped_pe32_plus_bytes};

fn build_synthetic_pe32_plus(
    coff_sym_ptr: u32,
    coff_sym_count: u32,
    debug_rva: u32,
    debug_types: &[u32],
) -> Vec<u8> {
    let mut img = vec![0u8; 0x600];
    img[0..2].copy_from_slice(b"MZ");
    img[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());

    let pe = 0x80usize;
    img[pe..pe + 4].copy_from_slice(b"PE\0\0");
    let coff = pe + 4;
    img[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes()); // AMD64
    img[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes()); // 1 section
    img[coff + 8..coff + 12].copy_from_slice(&coff_sym_ptr.to_le_bytes());
    img[coff + 12..coff + 16].copy_from_slice(&coff_sym_count.to_le_bytes());
    img[coff + 16..coff + 18].copy_from_slice(&240u16.to_le_bytes()); // opt header size

    let opt = coff + 20;
    img[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
    img[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes()); // 16 dirs
    if !debug_types.is_empty() {
        let dir_size = (debug_types.len() * 28) as u32;
        img[opt + 160..opt + 164].copy_from_slice(&debug_rva.to_le_bytes());
        img[opt + 164..opt + 168].copy_from_slice(&dir_size.to_le_bytes());
    }

    // Section .rdata mapped RVA 0x2000 -> file offset 0x400, span 0x200.
    let sec = opt + 240;
    img[sec..sec + 6].copy_from_slice(b".rdata");
    img[sec + 8..sec + 12].copy_from_slice(&0x200u32.to_le_bytes());
    img[sec + 12..sec + 16].copy_from_slice(&0x2000u32.to_le_bytes());
    img[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes());
    img[sec + 20..sec + 24].copy_from_slice(&0x400u32.to_le_bytes());

    if debug_rva >= 0x2000 {
        let file_off = 0x400usize + usize::try_from(debug_rva - 0x2000).unwrap_or(0);
        for (idx, &dtype) in debug_types.iter().enumerate() {
            let entry = file_off + idx * 28;
            img[entry + 12..entry + 16].copy_from_slice(&dtype.to_le_bytes());
        }
    }
    img
}

#[test]
fn clean_pe32_plus_passes_inspection_and_verification() {
    let img = build_synthetic_pe32_plus(0, 0, 0, &[]);
    let info = inspect_pe_bytes(&img, "taxis.exe").expect("inspect clean PE32+");
    assert!(info.is_clean_stripped());
    assert!(verify_stripped_pe32_plus_bytes(&img, "taxis.exe").is_ok());
    assert!(verify_stripped_binary_bytes(&img, "taxis.exe").is_ok());
}

#[test]
fn pe32_plus_allows_structural_msvc_debug_types_only() {
    let structural = build_synthetic_pe32_plus(0, 0, 0x2000, &[12, 13, 16, 20]);
    assert!(verify_stripped_pe32_plus_bytes(&structural, "repro.exe").is_ok());

    let codeview = build_synthetic_pe32_plus(0, 0, 0x2000, &[2]); // IMAGE_DEBUG_TYPE_CODEVIEW
    assert!(verify_stripped_pe32_plus_bytes(&codeview, "pdb_leak.exe").is_err());

    let coff_syms = build_synthetic_pe32_plus(0x500, 12, 0, &[]);
    assert!(verify_stripped_pe32_plus_bytes(&coff_syms, "coff.exe").is_err());
}

#[test]
fn elf64_audit_rejects_symtab_and_debug_sections() {
    let mut elf = vec![0u8; 0x200];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 2; // ELFCLASS64
    elf[40..48].copy_from_slice(&64u64.to_le_bytes()); // shoff = 64
    elf[58..60].copy_from_slice(&64u16.to_le_bytes()); // shentsize = 64
    elf[60..62].copy_from_slice(&2u16.to_le_bytes()); // shnum = 2
    elf[62..64].copy_from_slice(&1u16.to_le_bytes()); // shstrndx = 1

    // Section 0: SHT_PROGBITS (1), Section 1: .shstrtab (offset 0x180, ".debug_info\0")
    elf[64 + 4..64 + 8].copy_from_slice(&1u32.to_le_bytes());
    elf[128 + 24..128 + 32].copy_from_slice(&0x180u64.to_le_bytes());
    elf[128 + 32..128 + 40].copy_from_slice(&16u64.to_le_bytes());
    assert!(verify_stripped_binary_bytes(&elf, "taxis-clean").is_ok());

    // Now mark section 0 as SHT_SYMTAB (2) -> must reject
    elf[64 + 4..64 + 8].copy_from_slice(&2u32.to_le_bytes());
    assert!(verify_stripped_binary_bytes(&elf, "taxis-symtab").is_err());
}
