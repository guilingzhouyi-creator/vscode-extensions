//! Differential & AVX2 parity tests for 256-line wide bit-parallel Myers/LCS diff.

use super::*;

fn reference_dp_lcs_len(old_h: &[u32], new_h: &[u32]) -> usize {
    let mut dp = vec![0usize; new_h.len() + 1];
    for &ov in old_h {
        let mut prev_diag = 0usize;
        for (j, &nv) in new_h.iter().enumerate() {
            let saved = dp[j + 1];
            dp[j + 1] = if ov == nv {
                prev_diag + 1
            } else {
                dp[j + 1].max(dp[j])
            };
            prev_diag = saved;
        }
    }
    dp[new_h.len()]
}

fn next_rng(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

#[cfg(target_arch = "x86_64")]
#[test]
fn avx2_advance_column_matches_scalar_bit_for_bit() {
    if !fg_core::simd::cpu_caps().avx2 {
        return;
    }
    let edge_patterns: [[u64; 4]; 6] = [
        [0, 0, 0, 0],
        [u64::MAX, u64::MAX, u64::MAX, u64::MAX],
        [u64::MAX, 0, u64::MAX, 0],
        [1u64 << 63, 1u64 << 63, 1u64 << 63, 1u64 << 63],
        [u64::MAX - 1, u64::MAX, u64::MAX, 1],
        [0x8000_0000_0000_0001, 0, 0xFFFF_FFFF_FFFF_FFFF, 0x1234],
    ];
    for &v in &edge_patterns {
        for &p in &edge_patterns {
            let scalar = advance_column_256(v, p);
            // SAFETY: Preconditions: `cpu_caps().avx2` checked above;
            // Invariants: stack arrays `[u64; 4]` are valid;
            // Postconditions: compares AVX2 result against scalar reference.
            let avx2 = unsafe { advance_column_256_avx2(v, p) };
            assert_eq!(avx2, scalar, "edge mismatch for v={v:?}, p={p:?}");
        }
    }

    let mut rng = 0x5EED_CAFE_1234_5678u64;
    for _ in 0..2000 {
        let v = [
            next_rng(&mut rng),
            next_rng(&mut rng),
            next_rng(&mut rng),
            next_rng(&mut rng),
        ];
        let p = [
            next_rng(&mut rng),
            next_rng(&mut rng),
            next_rng(&mut rng),
            next_rng(&mut rng),
        ];
        let scalar = advance_column_256(v, p);
        // SAFETY: Preconditions: `cpu_caps().avx2` checked above;
        // Invariants: stack arrays `[u64; 4]` are valid;
        // Postconditions: compares AVX2 result against scalar reference.
        let avx2 = unsafe { advance_column_256_avx2(v, p) };
        assert_eq!(avx2, scalar, "random mismatch");
    }
}

#[test]
fn wide_diff_exact_across_lengths_1_to_256_and_random_scripts() {
    let mut rng = 0xBADC_0FFE_E0DD_F00Du64;
    for len in 1..=BIT_PARALLEL_WIDE_MAX_LINES {
        let mut old_h = Vec::with_capacity(len);
        for i in 0..len {
            old_h.push(((next_rng(&mut rng) >> 32) as u32 % 48).wrapping_add((i as u32) / 16));
        }
        let mut new_h = old_h.clone();
        let edits = (len / 5).max(1);
        for _ in 0..edits {
            let op = next_rng(&mut rng) % 3;
            if op == 0 && new_h.len() < BIT_PARALLEL_WIDE_MAX_LINES {
                let pos = (next_rng(&mut rng) as usize) % (new_h.len() + 1);
                new_h.insert(pos, (next_rng(&mut rng) >> 40) as u32);
            } else if op == 1 && new_h.len() > 1 {
                let pos = (next_rng(&mut rng) as usize) % new_h.len();
                new_h.remove(pos);
            } else if !new_h.is_empty() {
                let pos = (next_rng(&mut rng) as usize) % new_h.len();
                new_h[pos] = (next_rng(&mut rng) >> 40) as u32;
            }
        }

        let (old_chg, new_chg) = bit_parallel_wide_diff(&old_h, &new_h);
        let matched_old: Vec<u32> = old_h
            .iter()
            .zip(old_chg.iter())
            .filter_map(|(&h, &chg)| (!chg).then_some(h))
            .collect();
        let matched_new: Vec<u32> = new_h
            .iter()
            .zip(new_chg.iter())
            .filter_map(|(&h, &chg)| (!chg).then_some(h))
            .collect();
        assert_eq!(
            matched_old, matched_new,
            "matched subsequence mismatch at len={len}"
        );
        assert_eq!(
            matched_old.len(),
            reference_dp_lcs_len(&old_h, &new_h),
            "suboptimal LCS length at len={len}"
        );
    }
}
