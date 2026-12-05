//! Module: fg-core::simd::bit_parallel — 256-Bit Multi-Word Bit-Parallel Myers/LCS Step
//! File Path: crates/fg-core/src/simd/bit_parallel.rs
//! Architecture Role: Encapsulates the AVX2 256-bit vertical column advancement kernel and scalar
//!   fallback inside `fg-core::simd` so `fg-algorithms` remains 100% `#![forbid(unsafe_code)]`.
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

/// Advances a 256-bit Myers/Crochemore LCS vertical bitmask column using scalar arithmetic.
#[inline(always)]
#[must_use]
pub fn advance_column_256_scalar(vertical: [u64; 4], peq_mask: [u64; 4]) -> [u64; 4] {
    let mut eq_or_vert = [0u64; 4];
    let mut neg_shifted = [0u64; 4];
    let mut prev_hi = 1u64;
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
    let mut out = [0u64; 4];
    let mut carry = carry_in;
    for idx in 0..4 {
        let (sum1, carry1) = lhs[idx].overflowing_add(rhs[idx]);
        let (sum2, carry2) = sum1.overflowing_add(u64::from(carry));
        out[idx] = sum2;
        carry = carry1 | carry2;
    }
    out
}

/// Advances a single 256-bit Myers/LCS vertical column using runtime-dispatched AVX2 when available.
#[inline]
#[must_use]
pub fn advance_column_256_simd(vertical: [u64; 4], peq_mask: [u64; 4]) -> [u64; 4] {
    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Preconditions: `cpu_caps().avx2` verified at runtime and operands are aligned `[u64; 4]`;
            // Invariants: 256-bit loads/stores remain within 32-byte stack arrays;
            // Postconditions: Returns bit-exact 256-bit vertical mask matching `advance_column_256_scalar`.
            return unsafe { advance_column_256_avx2(vertical, peq_mask) };
        }
    }
    let _ = cpu_caps();
    advance_column_256_scalar(vertical, peq_mask)
}

/// Advances an entire slice of 256-bit `peq_masks` into `out_columns`, dispatching SIMD once outside the loop.
pub fn advance_columns_256_into(peq_masks: &[[u64; 4]], out_columns: &mut [[u64; 4]]) {
    let count = peq_masks.len().min(out_columns.len());
    let mut vertical = [0u64; 4];

    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            for idx in 0..count {
                // SAFETY: Preconditions: `cpu_caps().avx2` checked once before the loop;
                // Invariants: `vertical` and `peq_masks[idx]` are valid 32-byte `[u64; 4]` values;
                // Postconditions: Writes exact 256-bit vertical mask into `out_columns[idx]`.
                vertical = unsafe { advance_column_256_avx2(vertical, peq_masks[idx]) };
                out_columns[idx] = vertical;
            }
            return;
        }
    }

    let _ = cpu_caps();
    for idx in 0..count {
        vertical = advance_column_256_scalar(vertical, peq_masks[idx]);
        out_columns[idx] = vertical;
    }
}

/// Advances `count` 256-bit Myers/LCS vertical columns produced by `get_peq(col_idx)` into
/// `out_columns[..count]`, keeping the entire AVX2 loop inside one `#[target_feature]` boundary
/// so LLVM emits zero per-column dispatch or `vzeroupper` transitions.
pub fn run_columns_256_simd<F>(count: usize, mut get_peq: F, out_columns: &mut [[u64; 4]])
where
    F: FnMut(usize) -> [u64; 4],
{
    let limit = count.min(out_columns.len());
    if limit == 0 {
        return;
    }

    #[cfg(target_arch = "x86_64")]
    {
        if cpu_caps().avx2 {
            // SAFETY: Preconditions: `cpu_caps().avx2` verified once before the loop and
            // `limit <= out_columns.len()`; Invariants: stack `[u64; 4]` operands stay valid;
            // Postconditions: fills `out_columns[..limit]` bit-identically to scalar loop.
            unsafe { run_columns_256_avx2(limit, get_peq, out_columns) };
            return;
        }
    }

    let _ = cpu_caps();
    let mut vertical = [0u64; 4];
    for (col_idx, slot) in out_columns[..limit].iter_mut().enumerate() {
        vertical = advance_column_256_scalar(vertical, get_peq(col_idx));
        *slot = vertical;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
// SAFETY: Preconditions: caller verified `cpu_caps().avx2` and `limit <= out_columns.len()`;
// Invariants: `advance_column_256_avx2` inlines cleanly without per-column `vzeroupper`;
// Postconditions: writes exact 256-bit vertical columns into `out_columns[..limit]`.
unsafe fn run_columns_256_avx2<F>(limit: usize, mut get_peq: F, out_columns: &mut [[u64; 4]])
where
    F: FnMut(usize) -> [u64; 4],
{
    let mut vertical = [0u64; 4];
    for (col_idx, slot) in out_columns[..limit].iter_mut().enumerate() {
        // SAFETY: Preconditions: AVX2 target feature active in enclosing function;
        // Invariants: `vertical` and `get_peq(col_idx)` are stack `[u64; 4]` values;
        // Postconditions: updates `vertical` with bit-exact Myers column delta.
        vertical = unsafe { advance_column_256_avx2(vertical, get_peq(col_idx)) };
        *slot = vertical;
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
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
        let v_reg = _mm256_loadu_si256(vertical.as_ptr().cast::<__m256i>());
        let p_reg = _mm256_loadu_si256(peq_mask.as_ptr().cast::<__m256i>());
        let eq_or_vert = _mm256_or_si256(p_reg, v_reg);

        let v_shl1 = _mm256_slli_epi64::<1>(v_reg);
        let v_hi = _mm256_srli_epi64::<63>(v_reg);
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

        let g_bits = _mm256_movemask_pd(_mm256_castsi256_pd(gen_mask)) as u32;
        let p_bits = _mm256_movemask_pd(_mm256_castsi256_pd(prop_mask)) as u32;
        let c1 = (g_bits & 1) | (p_bits & 1);
        let c2 = ((g_bits >> 1) & 1) | (((p_bits >> 1) & 1) & c1);
        let c3 = ((g_bits >> 2) & 1) | (((p_bits >> 2) & 1) & c2);
        let carry_vec = _mm256_set_epi64x(c3 as i64, c2 as i64, c1 as i64, 1);
        let subtracted = _mm256_add_epi64(sum0, carry_vec);

        let next_v = _mm256_and_si256(eq_or_vert, _mm256_xor_si256(subtracted, eq_or_vert));
        let mut out = [0u64; 4];
        _mm256_storeu_si256(out.as_mut_ptr().cast::<__m256i>(), next_v);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next_rng(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *state
    }

    #[test]
    fn avx2_advance_column_matches_scalar_bit_for_bit() {
        let edge_patterns: [[u64; 4]; 6] = [
            [0, 0, 0, 0],
            [u64::MAX, u64::MAX, u64::MAX, u64::MAX],
            [u64::MAX, 0, u64::MAX, 0],
            [1u64 << 63, 1u64 << 63, 1u64 << 63, 1u64 << 63],
            [u64::MAX - 1, u64::MAX, u64::MAX, 1],
            [0x8000_0000_0000_0001, 0, 0xFFFF_FFFF_FFFF_FFFF, 0x1234],
        ];
        for &v_in in &edge_patterns {
            for &p_in in &edge_patterns {
                let scalar = advance_column_256_scalar(v_in, p_in);
                let simd = advance_column_256_simd(v_in, p_in);
                assert_eq!(simd, scalar, "edge mismatch for v={v_in:?}, p={p_in:?}");
            }
        }

        let mut rng = 0x5EED_CAFE_1234_5678u64;
        let samples = if cfg!(miri) { 128 } else { 2000 };
        for _ in 0..samples {
            let v_in = [
                next_rng(&mut rng),
                next_rng(&mut rng),
                next_rng(&mut rng),
                next_rng(&mut rng),
            ];
            let p_in = [
                next_rng(&mut rng),
                next_rng(&mut rng),
                next_rng(&mut rng),
                next_rng(&mut rng),
            ];
            let scalar = advance_column_256_scalar(v_in, p_in);
            let simd = advance_column_256_simd(v_in, p_in);
            assert_eq!(simd, scalar, "random mismatch");
        }
    }
}
