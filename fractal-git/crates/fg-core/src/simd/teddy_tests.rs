//! Unit tests for Teddy 2-byte SIMD multi-pattern prefilter.

use super::TeddyPrefilter;

#[test]
fn build_rejects_empty_and_single_byte_patterns() {
    assert!(TeddyPrefilter::build(&[]).is_none());
    assert!(TeddyPrefilter::build(&[b"ab", b"x"]).is_none());
    assert!(TeddyPrefilter::build(&[b""]).is_none());
}

#[test]
fn zero_false_negatives_across_120_patterns_and_random_haystack() {
    let pat_count = if cfg!(miri) { 24usize } else { 120usize };
    let mut owned_patterns = Vec::with_capacity(pat_count);
    let mut state = 0xCAFE_BABE_1234_5678u64;
    for idx in 0..pat_count {
        let len = 2 + (idx % 7);
        let mut pat = Vec::with_capacity(len);
        for _ in 0..len {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            pat.push(b'a' + ((state >> 56) as u8 % 16));
        }
        owned_patterns.push(pat);
    }
    let pattern_refs: Vec<&[u8]> = owned_patterns.iter().map(Vec::as_slice).collect();
    let teddy = TeddyPrefilter::build(&pattern_refs).expect("valid pattern set");

    let haystack_len = if cfg!(miri) { 192usize } else { 2048usize };
    let mut haystack = Vec::with_capacity(haystack_len);
    for _ in 0..haystack_len {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        haystack.push(b'a' + ((state >> 56) as u8 % 16));
    }
    // Inject explicit occurrences at SSE/AVX boundary offsets.
    let offsets: &[usize] = if cfg!(miri) {
        &[0, 15, 16, 31, 32, 33, 64, 180]
    } else {
        &[0, 15, 16, 31, 32, 33, 64, 511, 1900, 2040]
    };
    let stride = if cfg!(miri) { 2usize } else { 11usize };
    for (idx, &pos) in offsets.iter().enumerate() {
        let pat = pattern_refs[(idx * stride) % pattern_refs.len()];
        haystack[pos..pos + pat.len()].copy_from_slice(pat);
    }

    let mut simd_hits = Vec::new();
    let mut cursor = 0usize;
    while let Some((offset, mask)) = teddy.find_candidate(&haystack, cursor) {
        assert_ne!(mask, 0);
        simd_hits.push((offset, mask));
        cursor = offset + 1;
    }

    let mut scalar_hits = Vec::new();
    let mut s_cursor = 0usize;
    while let Some((offset, mask)) = teddy.find_candidate_scalar(&haystack, s_cursor) {
        scalar_hits.push((offset, mask));
        s_cursor = offset + 1;
    }
    assert_eq!(simd_hits, scalar_hits);

    for (pat_idx, pat) in pattern_refs.iter().enumerate() {
        let expected_bit = 1u8 << (pat_idx & 7);
        for pos in 0..=haystack.len() - pat.len() {
            if &haystack[pos..pos + pat.len()] == *pat {
                let found = simd_hits
                    .iter()
                    .find(|&&(off, mask)| off == pos && (mask & expected_bit) != 0);
                assert!(
                    found.is_some(),
                    "false negative for pattern {pat_idx} at offset {pos}"
                );
            }
        }
    }
}

#[test]
fn short_haystacks_and_tail_offsets_behave_cleanly() {
    let teddy = TeddyPrefilter::build(&[b"xy", b"wz"]).expect("valid");
    assert_eq!(teddy.find_candidate(b"", 0), None);
    assert_eq!(teddy.find_candidate(b"x", 0), None);
    assert_eq!(teddy.find_candidate(b"xy", 0), Some((0, 0b01)));
    assert_eq!(teddy.find_candidate(b"xy", 1), None);
    assert_eq!(teddy.find_candidate(b"xy", 5), None);

    let mut long = vec![b'a'; 100];
    long[98] = b'w';
    long[99] = b'z';
    assert_eq!(teddy.find_candidate(&long, 0), Some((98, 0b10)));
}
