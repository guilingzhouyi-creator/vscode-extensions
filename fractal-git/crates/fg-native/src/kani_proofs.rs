//! Formal Kani model-checking proof harnesses for `fg-native` binary boundaries (`#[cfg(kani)]`).

use crate::constants::{
    MAX_SECTION_COUNT, MAX_SECTION_PAYLOAD_LEN, SECTION_ALIGNMENT, TRAILER_LEN,
};
use crate::container::{align_up_checked, tag_slot, ContainerHeader, SectionEntry};
use crate::sections::indx_flat::decode_entry_at;
use crate::{ContainerView, SectionTag};

#[kani::proof]
#[kani::unwind(2)]
fn prove_container_header_and_body_bounds_no_panic() {
    let raw: [u8; 40] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());
    let slice = &raw[..len];

    match ContainerView::check_total_length_len(slice.len()) {
        Ok(()) => match ContainerView::decode_header(slice) {
            Ok(header) => {
                if let Err(err) = ContainerView::check_body_length_len(slice.len() as u64, &header)
                {
                    std::mem::forget(err);
                }
                if let Err(err) = ContainerView::check_header_flags(&header) {
                    std::mem::forget(err);
                }
            }
            Err(err) => std::mem::forget(err),
        },
        Err(err) => std::mem::forget(err),
    }

    let v: u64 = kani::any();
    match align_up_checked(v) {
        Ok(aligned) => {
            assert!(aligned >= v);
            assert!(aligned % SECTION_ALIGNMENT == 0);
            assert!(aligned - v < SECTION_ALIGNMENT);
        }
        Err(err) => std::mem::forget(err),
    }
}

#[kani::proof]
#[kani::unwind(12)]
fn prove_container_section_bounds_and_layout_no_panic() {
    let raw_tag: [u8; 4] = kani::any();
    match SectionTag::from_bytes(raw_tag) {
        Ok(tag) => assert_eq!(tag.as_bytes(), raw_tag),
        Err(err) => std::mem::forget(err),
    }

    let actual_len: u64 = kani::any();
    let section_count: u32 = kani::any();
    kani::assume(section_count <= MAX_SECTION_COUNT);
    let tag_idx: usize = kani::any();
    kani::assume(tag_idx < SectionTag::ALL.len());

    let header = ContainerHeader {
        format_version: kani::any(),
        flags: kani::any(),
        section_count,
        body_len: kani::any(),
    };
    let entry = SectionEntry {
        tag: SectionTag::ALL[tag_idx],
        offset: kani::any(),
        length: kani::any(),
        crc32c: kani::any(),
        flags: kani::any(),
    };

    match ContainerView::check_entry_bounds(actual_len, &header, &entry) {
        Ok(()) => {
            assert_eq!(entry.flags, 0);
            assert!(entry.length <= MAX_SECTION_PAYLOAD_LEN);
            assert!(entry.offset % SECTION_ALIGNMENT == 0);
            assert!(entry.offset + entry.length <= actual_len - TRAILER_LEN as u64);
        }
        Err(err) => std::mem::forget(err),
    }

    let mut entries: [Option<SectionEntry>; 10] = [None; 10];
    for tag in SectionTag::ALL {
        if kani::any() {
            entries[tag_slot(tag)] = Some(SectionEntry {
                tag,
                offset: 0,
                length: 0,
                crc32c: 0,
                flags: 0,
            });
        }
    }
    if let Err(err) = ContainerView::check_mandatory_sections(&entries) {
        std::mem::forget(err);
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn prove_flat_indx_record_decode_no_panic() {
    let raw: [u8; 92] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());
    let offset: usize = kani::any();
    kani::assume(offset <= len);
    if offset + 2 <= len {
        kani::assume(u16::from_le_bytes([raw[offset], raw[offset + 1]]) <= 4);
    }

    if let Some(entry) = decode_entry_at(&raw[..len], offset) {
        assert!(entry.path.len() <= 4);
    }
}
