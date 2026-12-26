//! Unit tests for 32B SIMD common prefix & suffix length.

use super::{
    common_prefix_len_simd, common_prefix_swar, common_suffix_len_simd, common_suffix_swar,
};

#[test]
fn common_prefix_and_suffix_cover_all_lengths_and_mismatch_offsets() {
    let max_len = if cfg!(miri) { 40usize } else { 130usize };
    for len in 0usize..=max_len {
        let mut base = vec![0u8; len];
        for (idx, slot) in base.iter_mut().enumerate() {
            *slot = ((idx * 37 + 11) & 0xFF) as u8;
        }

        assert_eq!(common_prefix_len_simd(&base, &base), len);
        assert_eq!(common_suffix_len_simd(&base, &base), len);
        assert_eq!(common_prefix_swar(&base, &base), len);
        assert_eq!(common_suffix_swar(&base, &base), len);

        for mismatch in 0..len {
            let mut mutated = base.clone();
            mutated[mismatch] ^= 0x5A;
            assert_eq!(
                common_prefix_len_simd(&base, &mutated),
                mismatch,
                "prefix mismatch at len={len}, offset={mismatch}"
            );
            assert_eq!(
                common_prefix_swar(&base, &mutated),
                mismatch,
                "swar prefix mismatch at len={len}, offset={mismatch}"
            );

            let expected_suffix = len - 1 - mismatch;
            assert_eq!(
                common_suffix_len_simd(&base, &mutated),
                expected_suffix,
                "suffix mismatch at len={len}, offset={mismatch}"
            );
            assert_eq!(
                common_suffix_swar(&base, &mutated),
                expected_suffix,
                "swar suffix mismatch at len={len}, offset={mismatch}"
            );
        }
    }
}

#[test]
fn asymmetric_lengths_and_unaligned_sub_slices_match() {
    let left: Vec<u8> = (0..140u8).collect();
    let mut right = vec![99u8; 7];
    right.extend_from_slice(&left[3..105]);
    assert_eq!(common_prefix_len_simd(&left[3..], &right[7..]), 102);
    assert_eq!(common_suffix_len_simd(&left[..105], &right), 102);
}
