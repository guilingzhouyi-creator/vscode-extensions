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
    for (col_idx, &new_hash) in new_hashes.iter().enumerate() {
        vertical = advance_column_256(vertical, state.peq.get(new_hash));
        state.column_bitmasks[col_idx] = vertical;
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
    while io > 0 && jn > 0 {
        if old_h[io - 1] == new_h[jn - 1] {
            let curr = lcs_score_wide(&cols[jn - 1], io);
            let prev = if io > 1 && jn > 1 {
                lcs_score_wide(&cols[jn - 2], io - 1)
            } else {
                0
            };
            if curr == prev + 1 {
                io -= 1;
                jn -= 1;
                continue;
            }
        }
        let up = lcs_score_wide(&cols[jn - 1], io - 1);
        let left = if jn > 1 {
            lcs_score_wide(&cols[jn - 2], io)
        } else {
            0
        };
        if up >= left {
            state.old_changed[io - 1] = true;
            io -= 1;
        } else {
            state.new_changed[jn - 1] = true;
            jn -= 1;
        }
    }
    state.old_changed[..io].fill(true);
    state.new_changed[..jn].fill(true);
}
