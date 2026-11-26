//! Unit tests for `bit_parallel_wide` verifying 256-bit LCS parity against scalar DP.

use crate::diff::bit_parallel::bit_parallel_diff;
use crate::diff::bit_parallel_wide::{
    bit_parallel_wide_diff, bit_parallel_wide_diff_with_state, BitParallelWideState,
    BIT_PARALLEL_WIDE_MAX_LINES,
};

fn scalar_lcs_len(left: &[u32], right: &[u32]) -> usize {
    let mut prev = vec![0usize; right.len() + 1];
    let mut curr = vec![0usize; right.len() + 1];
    for &lhs in left {
        for (j, &rhs) in right.iter().enumerate() {
            curr[j + 1] = if lhs == rhs {
                prev[j] + 1
            } else {
                prev[j + 1].max(curr[j])
            };
        }
        core::mem::swap(&mut prev, &mut curr);
        curr.fill(0);
    }
    prev[right.len()]
}

fn assert_lcs_alignment_valid(
    old: &[u32],
    new: &[u32],
    old_changed: &[bool],
    new_changed: &[bool],
) {
    assert_eq!(old.len(), old_changed.len());
    assert_eq!(new.len(), new_changed.len());
    let matched_old: Vec<u32> = old
        .iter()
        .zip(old_changed.iter())
        .filter(|&(_, &changed)| !changed)
        .map(|(&val, _)| val)
        .collect();
    let matched_new: Vec<u32> = new
        .iter()
        .zip(new_changed.iter())
        .filter(|&(_, &changed)| !changed)
        .map(|(&val, _)| val)
        .collect();
    assert_eq!(matched_old, matched_new);
    assert_eq!(matched_old.len(), scalar_lcs_len(old, new));
}

#[test]
fn wide_matches_64bit_parity_for_lengths_1_to_64() {
    for len in 1..=64usize {
        let old: Vec<u32> = (0..len).map(|idx| ((idx * 7) % 19) as u32).collect();
        let new: Vec<u32> = (0..len).map(|idx| ((idx * 5 + 3) % 19) as u32).collect();
        let (old_64, new_64) = bit_parallel_diff(&old, &new);
        let (old_wide, new_wide) = bit_parallel_wide_diff(&old, &new);
        assert_lcs_alignment_valid(&old, &new, &old_wide, &new_wide);
        let lcs_64 = old_64.iter().filter(|&&c| !c).count();
        let lcs_wide = old_wide.iter().filter(|&&c| !c).count();
        assert_eq!(lcs_64, lcs_wide, "mismatch at len={len}");
        assert_eq!(new_64.iter().filter(|&&c| !c).count(), lcs_wide);
    }
}

#[test]
fn wide_handles_word_boundaries_and_max_256() {
    let boundary_lengths = [65, 127, 128, 129, 191, 192, 193, 255, 256];
    let mut state = BitParallelWideState::new();
    for &len in &boundary_lengths {
        let old: Vec<u32> = (0..len).map(|idx| (idx % 23) as u32).collect();
        let mut new = old.clone();
        // Flip elements specifically around word boundaries 63..65, 127..129, 191..193.
        for &boundary in &[63usize, 64, 127, 128, 191, 192] {
            if boundary < new.len() {
                new[boundary] = 9_000 + boundary as u32;
            }
        }
        bit_parallel_wide_diff_with_state(&old, &new, &mut state);
        assert_lcs_alignment_valid(&old, &new, &state.old_changed, &state.new_changed);
    }
}

#[test]
fn wide_identical_disjoint_reversed_and_boundary_carries() {
    let identical: Vec<u32> = (100..356).collect();
    let (old_id, new_id) = bit_parallel_wide_diff(&identical, &identical);
    assert!(old_id.iter().all(|&c| !c));
    assert!(new_id.iter().all(|&c| !c));

    let disjoint_a: Vec<u32> = (0..256).collect();
    let disjoint_b: Vec<u32> = (1000..1256).collect();
    let (old_dj, new_dj) = bit_parallel_wide_diff(&disjoint_a, &disjoint_b);
    assert!(old_dj.iter().all(|&c| c));
    assert!(new_dj.iter().all(|&c| c));

    let rev_a: Vec<u32> = (0..200).collect();
    let rev_b: Vec<u32> = (0..200).rev().collect();
    let (old_rev, new_rev) = bit_parallel_wide_diff(&rev_a, &rev_b);
    assert_lcs_alignment_valid(&rev_a, &rev_b, &old_rev, &new_rev);

    // Trigger carry across bits 63->64, 127->128, 191->192 with dense runs of identical tokens.
    let dense_old = vec![42u32; BIT_PARALLEL_WIDE_MAX_LINES];
    let mut dense_new = vec![42u32; BIT_PARALLEL_WIDE_MAX_LINES];
    dense_new[63] = 7;
    dense_new[64] = 8;
    dense_new[127] = 9;
    dense_new[128] = 10;
    dense_new[191] = 11;
    dense_new[192] = 12;
    let (old_dense, new_dense) = bit_parallel_wide_diff(&dense_old, &dense_new);
    assert_lcs_alignment_valid(&dense_old, &dense_new, &old_dense, &new_dense);
}

#[test]
fn wide_empty_and_over_capacity_fall_back_gracefully() {
    let (empty_old, empty_new) = bit_parallel_wide_diff(&[], &[1, 2]);
    assert!(empty_old.is_empty());
    assert_eq!(empty_new, vec![true, true]);

    let over = vec![1u32; BIT_PARALLEL_WIDE_MAX_LINES + 1];
    let (over_old, over_new) = bit_parallel_wide_diff(&over, &over);
    assert!(over_old.iter().all(|&c| c));
    assert!(over_new.iter().all(|&c| c));
}
