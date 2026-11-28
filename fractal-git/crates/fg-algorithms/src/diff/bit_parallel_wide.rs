//! Module: fg-algorithms::diff::bit_parallel_wide — 256-Bit Multi-Word Bit-Parallel Myers/LCS
//! File Path: crates/fg-algorithms/src/diff/bit_parallel_wide.rs
//! Architecture Role: Extends 64-bit register-level bit-parallel Myers/Crochemore LCS alignment
//!   to 256 lines using 4-word (`[u64; 4]`) arithmetic with explicit carry propagation.

/// Maximum line count supported by the 4-word 256-bit bit-parallel engine.
pub const BIT_PARALLEL_WIDE_MAX_LINES: usize = 256;

const PEQ_SLOTS: usize = 512;
const PEQ_MASK: usize = PEQ_SLOTS - 1;

#[derive(Debug, Clone)]
struct PeqTableWide {
    keys: [u32; PEQ_SLOTS],
    masks: [[u64; 4]; PEQ_SLOTS],
    occupied: [u64; 8],
}

impl PeqTableWide {
    fn new() -> Self {
        Self {
            keys: [0u32; PEQ_SLOTS],
            masks: [[0u64; 4]; PEQ_SLOTS],
            occupied: [0u64; 8],
        }
    }

    #[inline(always)]
    fn insert(&mut self, hash: u32, row_index: usize) {
        let (row_word, row_bit) = (row_index >> 6, 1u64 << (row_index & 63));
        let mut slot = (hash as usize) & PEQ_MASK;
        loop {
            let (occ_word, occ_bit) = (slot >> 6, 1u64 << (slot & 63));
            if (self.occupied[occ_word] & occ_bit) == 0 {
                self.occupied[occ_word] |= occ_bit;
                self.keys[slot] = hash;
                self.masks[slot] = [0u64; 4];
                self.masks[slot][row_word] = row_bit;
                return;
            }
            if self.keys[slot] == hash {
                self.masks[slot][row_word] |= row_bit;
                return;
            }
            slot = (slot + 1) & PEQ_MASK;
        }
    }

    #[inline(always)]
    fn get(&self, hash: u32) -> [u64; 4] {
        let mut slot = (hash as usize) & PEQ_MASK;
        loop {
            let (occ_word, occ_bit) = (slot >> 6, 1u64 << (slot & 63));
            if (self.occupied[occ_word] & occ_bit) == 0 {
                return [0u64; 4];
            }
            if self.keys[slot] == hash {
                return self.masks[slot];
            }
            slot = (slot + 1) & PEQ_MASK;
        }
    }
}

/// Reusable scratch state for 256-line bit-parallel diff, eliminating per-call allocations.
#[derive(Debug, Clone)]
pub struct BitParallelWideState {
    /// Reusable deleted-line mask for the old sequence.
    pub old_changed: Vec<bool>,
    /// Reusable added-line mask for the new sequence.
    pub new_changed: Vec<bool>,
    peq: PeqTableWide,
    column_bitmasks: Vec<[u64; 4]>,
}

impl Default for BitParallelWideState {
    fn default() -> Self {
        Self::new()
    }
}

impl BitParallelWideState {
    /// Creates pre-allocated scratch buffers sized for up to 256-line diffs.
    pub fn new() -> Self {
        Self {
            old_changed: Vec::with_capacity(BIT_PARALLEL_WIDE_MAX_LINES),
            new_changed: Vec::with_capacity(BIT_PARALLEL_WIDE_MAX_LINES),
            peq: PeqTableWide::new(),
            column_bitmasks: Vec::with_capacity(BIT_PARALLEL_WIDE_MAX_LINES),
        }
    }

    fn reset_outputs(&mut self, old_count: usize, new_count: usize, fill_val: bool) {
        self.old_changed.clear();
        self.old_changed.resize(old_count, fill_val);
        self.new_changed.clear();
        self.new_changed.resize(new_count, fill_val);
    }
}

/// Computes the LCS alignment for sequences up to 256 elements using reusable `state`.
pub fn bit_parallel_wide_diff_with_state(
    old_hashes: &[u32],
    new_hashes: &[u32],
    state: &mut BitParallelWideState,
) {
    let (old_count, new_count) = (old_hashes.len(), new_hashes.len());
    let over_cap =
        old_count > BIT_PARALLEL_WIDE_MAX_LINES || new_count > BIT_PARALLEL_WIDE_MAX_LINES;
    if old_count == 0 || new_count == 0 || over_cap {
        state.reset_outputs(old_count, new_count, true);
        return;
    }

    state.peq.occupied = [0u64; 8];
    for (row_index, &old_hash) in old_hashes.iter().enumerate() {
        state.peq.insert(old_hash, row_index);
    }
    state.column_bitmasks.clear();
    state.column_bitmasks.resize(new_count, [0u64; 4]);

    let mut vertical = [0u64; 4];
    #[cfg(target_arch = "x86_64")]
    let use_avx2 = fg_core::simd::cpu_caps().avx2;
    #[cfg(not(target_arch = "x86_64"))]
    let use_avx2 = false;

    if use_avx2 {
        #[cfg(target_arch = "x86_64")]
        for (col_idx, &new_hash) in new_hashes.iter().enumerate() {
            let peq_mask = state.peq.get(new_hash);
            // SAFETY: Preconditions: `cpu_caps().avx2` verified once before the loop;
            // Invariants: `vertical` and `peq_mask` are aligned stack `[u64; 4]` values;
            // Postconditions: Returns bit-exact 256-bit vertical delta mask for `col_idx`.
            vertical = unsafe { advance_column_256_avx2(vertical, peq_mask) };
            state.column_bitmasks[col_idx] = vertical;
        }
    } else {
        for (col_idx, &new_hash) in new_hashes.iter().enumerate() {
            vertical = advance_column_256(vertical, state.peq.get(new_hash));
            state.column_bitmasks[col_idx] = vertical;
        }
    }

    state.reset_outputs(old_count, new_count, false);
    backtrack_wide(old_hashes, new_hashes, state);
}

/// Computes exact LCS alignment for sequences up to 256 elements via 4-word bit-parallel Myers.
pub fn bit_parallel_wide_diff(old_hashes: &[u32], new_hashes: &[u32]) -> (Vec<bool>, Vec<bool>) {
    let mut state = BitParallelWideState::new();
    bit_parallel_wide_diff_with_state(old_hashes, new_hashes, &mut state);
    (state.old_changed, state.new_changed)
}

#[inline(always)]
fn advance_column_256(vertical: [u64; 4], peq_mask: [u64; 4]) -> [u64; 4] {
    let (mut eq_or_vert, mut neg_shifted, mut prev_hi) = ([0u64; 4], [0u64; 4], 1u64);
    for lane in 0..4 {
        eq_or_vert[lane] = peq_mask[lane] | vertical[lane];
        neg_shifted[lane] = !((vertical[lane] << 1) | prev_hi);
        prev_hi = vertical[lane] >> 63;
    }
    let subtracted = add_256(eq_or_vert, neg_shifted, true);
    let mut next_v = [0u64; 4];
    for lane in 0..4 {
        next_v[lane] = eq_or_vert[lane] & (subtracted[lane] ^ eq_or_vert[lane]);
    }
    next_v
}

#[inline(always)]
fn add_256(lhs: [u64; 4], rhs: [u64; 4], carry_in: bool) -> [u64; 4] {
    let (mut out, mut carry) = ([0u64; 4], carry_in);
    for idx in 0..4 {
        let (sum1, carry1) = lhs[idx].overflowing_add(rhs[idx]);
        let (sum2, carry2) = sum1.overflowing_add(carry as u64);
        out[idx] = sum2;
        carry = carry1 | carry2;
    }
    out
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified `cpu_caps().avx2` and valid `[u64; 4]` operands;
// Invariants: unaligned 256-bit loads/stores remain strictly inside 32-byte `[u64; 4]` stack arrays;
// Postconditions: returns bit-exact 256-bit Myers/LCS vertical column update matching scalar fallback.
unsafe fn advance_column_256_avx2(vertical: [u64; 4], peq_mask: [u64; 4]) -> [u64; 4] {
    use std::arch::x86_64::{
        __m256i, _mm256_add_epi64, _mm256_and_si256, _mm256_blend_epi32, _mm256_castsi256_pd,
        _mm256_cmpeq_epi64, _mm256_cmpgt_epi64, _mm256_loadu_si256, _mm256_movemask_pd,
        _mm256_or_si256, _mm256_permute4x64_epi64, _mm256_set1_epi64x, _mm256_set_epi64x,
        _mm256_setr_epi64x, _mm256_slli_epi64, _mm256_srli_epi64, _mm256_storeu_si256,
        _mm256_xor_si256,
    };

    // SAFETY: Preconditions: caller verified `cpu_caps().avx2` and valid `[u64; 4]` operands;
    // Invariants: unaligned 256-bit loads/store stay strictly within 32-byte `[u64; 4]` arrays;
    // Postconditions: computes `eq_or_vert & ((eq_or_vert - ((vertical << 1) | 1)) ^ eq_or_vert)`.
    unsafe {
        let v = _mm256_loadu_si256(vertical.as_ptr().cast::<__m256i>());
        let p = _mm256_loadu_si256(peq_mask.as_ptr().cast::<__m256i>());
        let eq_or_vert = _mm256_or_si256(p, v);

        let v_shl1 = _mm256_slli_epi64::<1>(v);
        let v_hi = _mm256_srli_epi64::<63>(v);
        let v_hi_shifted = _mm256_permute4x64_epi64::<0b10_01_00_11>(v_hi);
        let lane0_one = _mm256_setr_epi64x(1, 0, 0, 0);
        let carries_in_shift = _mm256_blend_epi32::<0b0000_0011>(v_hi_shifted, lane0_one);
        let shifted_v = _mm256_or_si256(v_shl1, carries_in_shift);
        let neg_shifted = _mm256_xor_si256(shifted_v, _mm256_set1_epi64x(-1));

        let sum0 = _mm256_add_epi64(eq_or_vert, neg_shifted);
        let sign_flip = _mm256_set1_epi64x(i64::MIN);
        let gen_mask = _mm256_cmpgt_epi64(
            _mm256_xor_si256(eq_or_vert, sign_flip),
            _mm256_xor_si256(sum0, sign_flip),
        );
        let prop_mask = _mm256_cmpeq_epi64(sum0, _mm256_set1_epi64x(-1));

        let g = _mm256_movemask_pd(_mm256_castsi256_pd(gen_mask)) as u32;
        let pr = _mm256_movemask_pd(_mm256_castsi256_pd(prop_mask)) as u32;
        let c1 = (g & 1) | (pr & 1);
        let c2 = ((g >> 1) & 1) | (((pr >> 1) & 1) & c1);
        let c3 = ((g >> 2) & 1) | (((pr >> 2) & 1) & c2);
        let carry_vec = _mm256_set_epi64x(c3 as i64, c2 as i64, c1 as i64, 1);
        let subtracted = _mm256_add_epi64(sum0, carry_vec);

        let next_v = _mm256_and_si256(eq_or_vert, _mm256_xor_si256(subtracted, eq_or_vert));
        let mut out = [0u64; 4];
        _mm256_storeu_si256(out.as_mut_ptr().cast::<__m256i>(), next_v);
        out
    }
}

#[inline(always)]
fn bit_at_256(mask: &[u64; 4], bit_idx: usize) -> usize {
    ((mask[bit_idx >> 6] >> (bit_idx & 63)) & 1) as usize
}

#[inline(always)]
fn lcs_score_wide(column_mask: &[u64; 4], row_index: usize) -> usize {
    if row_index == 0 {
        return 0;
    }
    if row_index >= BIT_PARALLEL_WIDE_MAX_LINES {
        return column_mask.iter().map(|w| w.count_ones()).sum::<u32>() as usize;
    }
    let (full_words, rem_bits) = (row_index >> 6, row_index & 63);
    let mut total: u32 = column_mask[..full_words]
        .iter()
        .map(|w| w.count_ones())
        .sum();
    if rem_bits > 0 {
        total += (column_mask[full_words] & ((1u64 << rem_bits) - 1)).count_ones();
    }
    total as usize
}

fn backtrack_wide(old_h: &[u32], new_h: &[u32], state: &mut BitParallelWideState) {
    let cols = &state.column_bitmasks;
    let (mut io, mut jn) = (old_h.len(), new_h.len());
    if io == 0 || jn == 0 {
        state.old_changed[..io].fill(true);
        state.new_changed[..jn].fill(true);
        return;
    }

    let mut curr = lcs_score_wide(&cols[jn - 1], io);
    while io > 0 && jn > 0 {
        let mut cached_left: Option<usize> = None;
        if old_h[io - 1] == new_h[jn - 1] {
            let prev = if io > 1 && jn > 1 {
                let left = lcs_score_wide(&cols[jn - 2], io);
                cached_left = Some(left);
                left - bit_at_256(&cols[jn - 2], io - 1)
            } else {
                0
            };
            if curr == prev + 1 {
                io -= 1;
                jn -= 1;
                curr = prev;
                continue;
            }
        }
        let up = curr - bit_at_256(&cols[jn - 1], io - 1);
        let left = match cached_left {
            Some(val) => val,
            None if jn > 1 => lcs_score_wide(&cols[jn - 2], io),
            None => 0,
        };
        if up >= left {
            state.old_changed[io - 1] = true;
            io -= 1;
            curr = up;
        } else {
            state.new_changed[jn - 1] = true;
            jn -= 1;
            curr = left;
        }
    }
    state.old_changed[..io].fill(true);
    state.new_changed[..jn].fill(true);
}

#[cfg(test)]
#[path = "bit_parallel_wide_avx2_tests.rs"]
mod tests;
