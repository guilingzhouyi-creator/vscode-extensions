//! Differential & boundary tests for 16-bucket FatTeddyPrefilter and assignment delimiter scanner.

use super::{scan_assignment_delimiters, scan_assignment_delimiters_scalar, FatTeddyPrefilter};

fn generate_random_patterns(count: usize, seed: u64) -> Vec<Vec<u8>> {
    let mut owned = Vec::with_capacity(count);
    let mut state = seed;
    for idx in 0..count {
        let len = 2 + (idx % 7);
        let mut pat = Vec::with_capacity(len);
        for _ in 0..len {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            pat.push(b'a' + ((state >> 56) as u8 % 16));
        }
        owned.push(pat);
    }
    owned
}

fn generate_random_haystack(len: usize, seed: u64) -> Vec<u8> {
    let mut haystack = Vec::with_capacity(len);
    let mut state = seed;
    for _ in 0..len {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        haystack.push(b'a' + ((state >> 56) as u8 % 16));
    }
    haystack
}

fn collect_all_hits<F>(len: usize, mut finder: F) -> Vec<(usize, u16)>
where
    F: FnMut(usize) -> Option<(usize, u16)>,
{
    let mut hits = Vec::new();
    let mut cursor = 0usize;
    while cursor < len {
        let Some((offset, mask)) = finder(cursor) else {
            break;
        };
        assert_ne!(mask, 0);
        hits.push((offset, mask));
        cursor = offset + 1;
    }
    hits
}

fn verify_pattern_set_parity(pattern_count: usize, seed: u64) {
    let owned_patterns = generate_random_patterns(pattern_count, seed);
    let pattern_refs: Vec<&[u8]> = owned_patterns.iter().map(Vec::as_slice).collect();
    let (teddy, buckets) =
        FatTeddyPrefilter::build_with_buckets(&pattern_refs).expect("valid pattern set");

    if pattern_count <= 16 {
        for (idx, &bucket) in buckets.iter().enumerate() {
            assert_eq!(usize::from(bucket), idx, "singleton bucket mismatch");
        }
    }

    let haystack_len = if cfg!(miri) { 192usize } else { 2048usize };
    let mut haystack = generate_random_haystack(haystack_len, seed ^ 0xA5A5_5A5A_1122_3344);
    let inject_offsets: &[usize] = if cfg!(miri) {
        &[0, 15, 16, 31, 32, 33, 64, 180]
    } else {
        &[0, 15, 16, 31, 32, 33, 64, 511, 1900, 2040]
    };
    for (idx, &pos) in inject_offsets.iter().enumerate() {
        let pat = pattern_refs[(idx * 7) % pattern_refs.len()];
        haystack[pos..pos + pat.len()].copy_from_slice(pat);
    }

    let public_hits = collect_all_hits(haystack.len(), |c| teddy.find_candidate(&haystack, c));
    let scalar_hits = collect_all_hits(haystack.len(), |c| {
        teddy.find_candidate_scalar(&haystack, c)
    });
    assert_eq!(
        public_hits, scalar_hits,
        "public vs scalar mismatch for {pattern_count} patterns"
    );

    #[cfg(target_arch = "x86_64")]
    {
        let caps = crate::simd::cpu_caps();
        if caps.ssse3 {
            let ssse3_hits = collect_all_hits(haystack.len(), |c| {
                // SAFETY: Preconditions: `caps.ssse3` checked above and `haystack` is valid;
                // Invariants: `c` stays within bounds;
                // Postconditions: SSSE3 kernel matches scalar reference.
                unsafe { teddy.find_candidate_ssse3(&haystack, c) }
            });
            assert_eq!(ssse3_hits, scalar_hits, "SSSE3 mismatch");
        }
        if caps.avx2 {
            let avx2_hits = collect_all_hits(haystack.len(), |c| {
                // SAFETY: Preconditions: `caps.avx2` checked above and `haystack` is valid;
                // Invariants: `c` stays within bounds;
                // Postconditions: AVX2 kernel matches scalar reference.
                unsafe { teddy.find_candidate_avx2(&haystack, c) }
            });
            assert_eq!(avx2_hits, scalar_hits, "AVX2 mismatch");
        }
    }

    for (pat_idx, pat) in pattern_refs.iter().enumerate() {
        let expected_bit = 1u16 << buckets[pat_idx];
        for pos in 0..=haystack.len() - pat.len() {
            if &haystack[pos..pos + pat.len()] == *pat {
                let found = public_hits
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
fn build_rejects_empty_and_single_byte_patterns() {
    assert!(FatTeddyPrefilter::build(&[]).is_none());
    assert!(FatTeddyPrefilter::build(&[b"ab", b"x"]).is_none());
    assert!(FatTeddyPrefilter::build(&[b""]).is_none());
}

#[test]
fn singleton_buckets_up_to_16_have_zero_cross_product_false_positives() {
    use std::collections::BTreeSet;

    let prefixes: [&[u8]; 16] = [
        b"AK", b"gh", b"sk", b"rk", b"xo", b"ey", b"--", b"AS", b"AI", b"gi", b"rm", b"re", b"fs",
        b"ri", b"de", b"rd",
    ];
    let (teddy, buckets) = FatTeddyPrefilter::build_with_buckets(&prefixes).expect("16 prefixes");
    for (idx, &bucket) in buckets.iter().enumerate() {
        assert_eq!(usize::from(bucket), idx);
    }
    let expected: BTreeSet<[u8; 2]> = prefixes.iter().map(|p| [p[0], p[1]]).collect();
    let mut matched = BTreeSet::new();
    let byte_samples: Vec<u8> = if cfg!(miri) {
        let mut set: BTreeSet<u8> = prefixes.iter().flat_map(|p| [p[0], p[1]]).collect();
        set.extend([0u8, 1, 127, 255]);
        set.into_iter().collect()
    } else {
        (0u8..=u8::MAX).collect()
    };
    for &b0 in &byte_samples {
        for &b1 in &byte_samples {
            let pair = [b0, b1];
            if teddy.find_candidate(&pair, 0).is_some() {
                matched.insert(pair);
            }
        }
    }
    assert_eq!(matched, expected);
}

#[test]
fn parity_and_zero_false_negatives_across_10_16_and_120_patterns() {
    verify_pattern_set_parity(10, 0x1111_2222_3333_4444);
    verify_pattern_set_parity(16, 0x5555_6666_7777_8888);
    if !cfg!(miri) {
        verify_pattern_set_parity(120, 0xCAFE_BABE_1234_5678);
    }
}

#[test]
fn simd_lane_boundaries_0_15_16_31_32_33_match_scalar() {
    let patterns: [&[u8]; 12] = [
        b"01", b"23", b"45", b"67", b"89", b"AB", b"CD", b"EF", b"GH", b"IJ", b"KL", b"MN",
    ];
    let teddy = FatTeddyPrefilter::build(&patterns).expect("valid");
    assert_eq!(teddy.find_candidate(b"", 0), None);
    assert_eq!(teddy.find_candidate(b"0", 0), None);

    for len in [0usize, 15, 16, 31, 32, 33, 48, 64, 65] {
        let mut buf = vec![b'.'; len];
        if len >= 2 {
            let tail_pos = len - 2;
            buf[tail_pos] = b'M';
            buf[tail_pos + 1] = b'N';
            let expected = teddy.find_candidate_scalar(&buf, 0);
            assert_eq!(
                teddy.find_candidate(&buf, 0),
                expected,
                "boundary len={len} mismatch"
            );
            assert_eq!(expected, Some((tail_pos, 1u16 << 11)));
        } else {
            assert_eq!(teddy.find_candidate(&buf, 0), None);
        }
    }
}

#[test]
fn assignment_delimiter_scanner_matches_scalar_across_lengths_and_boundaries() {
    let lengths: &[usize] = if cfg!(miri) {
        &[0, 1, 15, 16, 31, 32, 33, 64]
    } else {
        &[0, 1, 14, 15, 16, 17, 30, 31, 32, 33, 63, 64, 65, 129]
    };
    for &len in lengths {
        let base = vec![b'x'; len];
        assert_eq!(
            scan_assignment_delimiters(&base),
            scan_assignment_delimiters_scalar(&base)
        );
        for eq_pos in [0usize, 15, 16, 31, 32, 33, len.saturating_sub(1)] {
            if eq_pos >= len {
                continue;
            }
            for colon_pos in [0usize, 15, 16, 31, 32, 33, len.saturating_sub(1)] {
                if colon_pos >= len {
                    continue;
                }
                for &quote_byte in b"\"'x" {
                    let mut buf = base.clone();
                    buf[colon_pos] = b':';
                    buf[eq_pos] = b'=';
                    if len > 0 {
                        buf[len - 1] = quote_byte;
                    }
                    let expected = scan_assignment_delimiters_scalar(&buf);
                    assert_eq!(
                        scan_assignment_delimiters(&buf),
                        expected,
                        "delimiter mismatch len={len} eq={eq_pos} colon={colon_pos}"
                    );
                    #[cfg(target_arch = "x86_64")]
                    {
                        let caps = crate::simd::cpu_caps();
                        if caps.sse2 {
                            // SAFETY: Preconditions: `caps.sse2` checked above;
                            // Invariants: `buf` is a valid slice;
                            // Postconditions: SSE2 matches scalar reference.
                            let sse = unsafe { super::scan_assignment_delimiters_sse2(&buf) };
                            assert_eq!(sse, expected);
                        }
                        if caps.avx2 {
                            // SAFETY: Preconditions: `caps.avx2` checked above;
                            // Invariants: `buf` is a valid slice;
                            // Postconditions: AVX2 matches scalar reference.
                            let avx = unsafe { super::scan_assignment_delimiters_avx2(&buf) };
                            assert_eq!(avx, expected);
                        }
                    }
                }
            }
        }
    }
}
