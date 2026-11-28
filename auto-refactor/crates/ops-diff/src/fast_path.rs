//! Module: Native Acceleration Kernel — Byte-Level Affix Stripping & Bit-Parallel 64-Line LCS
//! Crate: ops-diff
//! Architecture Role: Prior-stripping (`strip_common_line_affixes`) and stack-only 64-bit
//!   bit-parallel LCS (`compute_bit_parallel_lcs_diff`) with canonical Delete-before-Insert order.

use super::{DiffOp, FxHasher64};

#[inline]
fn common_byte_prefix(a: &[u8], b: &[u8]) -> usize {
    let limit = a.len().min(b.len());
    let mut i = 0usize;
    while i + 8 <= limit && a[i..i + 8] == b[i..i + 8] {
        i += 8;
    }
    while i < limit && a[i] == b[i] {
        i += 1;
    }
    i
}

#[inline]
fn common_byte_suffix(a: &[u8], b: &[u8]) -> usize {
    let limit = a.len().min(b.len());
    let mut i = 0usize;
    while i + 8 <= limit && a[a.len() - i - 8..a.len() - i] == b[b.len() - i - 8..b.len() - i] {
        i += 8;
    }
    while i < limit && a[a.len() - 1 - i] == b[b.len() - 1 - i] {
        i += 1;
    }
    i
}

pub(crate) fn strip_common_line_affixes<'a>(
    old_content: &'a str,
    new_content: &'a str,
    context: usize,
) -> (&'a str, &'a str, usize) {
    let old_b = old_content.as_bytes();
    let new_b = new_content.as_bytes();

    let lcp = common_byte_prefix(old_b, new_b);
    let prefix_end = if lcp == 0 || old_b[lcp - 1] == b'\n' {
        lcp
    } else {
        old_b[..lcp - 1]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |p| p + 1)
    };
    let mut ctx_start = 0usize;
    if prefix_end > 0 && context > 0 {
        let mut seen = 0usize;
        for (idx, &b) in old_b[..prefix_end - 1].iter().enumerate().rev() {
            if b == b'\n' {
                seen += 1;
                if seen == context {
                    ctx_start = idx + 1;
                    break;
                }
            }
        }
    }
    let skipped_prefix_lines = old_b[..ctx_start].iter().filter(|&&b| b == b'\n').count();

    let max_lcs = (old_b.len() - prefix_end).min(new_b.len() - prefix_end);
    let lcs = common_byte_suffix(
        &old_b[old_b.len() - max_lcs..],
        &new_b[new_b.len() - max_lcs..],
    );
    let (mut old_suf, mut new_suf) = (old_b.len() - lcs, new_b.len() - lcs);
    if (old_suf > prefix_end && old_b[old_suf - 1] != b'\n')
        || (new_suf > prefix_end && new_b[new_suf - 1] != b'\n')
    {
        let adv = old_b[old_suf..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(old_b.len() - old_suf, |p| p + 1);
        old_suf += adv;
        new_suf += adv;
    }

    let suf = &old_b[old_suf..];
    let mut kept = 0usize;
    let tail_off = suf
        .iter()
        .position(|&b| {
            if b == b'\n' {
                kept += 1;
                kept == context
            } else {
                false
            }
        })
        .map_or(suf.len(), |p| p + 1);

    (
        &old_content[ctx_start..old_suf + tail_off],
        &new_content[ctx_start..new_suf + tail_off],
        skipped_prefix_lines,
    )
}

pub(crate) fn compute_bit_parallel_lcs_diff(
    old: &[&str],
    new: &[&str],
    old_hashes: &[u64],
    new_hashes: &[u64],
    offsets: (usize, usize),
) -> Vec<DiffOp> {
    let (offset_a, offset_b) = offsets;
    let n = old.len();
    let m = new.len();

    let mut peq_slots = [(0u64, 0u64); 128];
    for (i, &hash) in old_hashes.iter().enumerate() {
        let mut slot = ((hash.wrapping_mul(FxHasher64::SEED)) >> 57) as usize;
        while peq_slots[slot].1 != 0 && peq_slots[slot].0 != hash {
            slot = (slot + 1) & 127;
        }
        peq_slots[slot].0 = hash;
        peq_slots[slot].1 |= 1u64 << i;
    }

    let mut l_hist = [0u64; 65];
    let mut l = 0u64;
    for (j, &new_hash) in new_hashes.iter().enumerate() {
        let mut slot = ((new_hash.wrapping_mul(FxHasher64::SEED)) >> 57) as usize;
        while peq_slots[slot].1 != 0 && peq_slots[slot].0 != new_hash {
            slot = (slot + 1) & 127;
        }
        let mut cand = peq_slots[slot].1;
        let mut pm = 0u64;
        while cand != 0 {
            let i = cand.trailing_zeros() as usize;
            cand &= cand - 1;
            if old[i] == new[j] {
                pm |= 1u64 << i;
            }
        }
        let x = l | pm;
        let t = (l << 1) | 1;
        l = x & (x.wrapping_sub(t) ^ x);
        l_hist[j + 1] = l;
    }

    let mask_rows = |rows: usize| -> u64 {
        if rows >= 64 {
            u64::MAX
        } else {
            (1u64 << rows) - 1
        }
    };
    let mut ops = Vec::with_capacity(n + m);
    let mut i = n;
    let mut j = m;
    let mut curr = (l_hist[j] & mask_rows(i)).count_ones();
    while i > 0 && j > 0 {
        let bit_i = ((l_hist[j] >> (i - 1)) & 1) as u32;
        if bit_i == 1 && old_hashes[i - 1] == new_hashes[j - 1] && old[i - 1] == new[j - 1] {
            i -= 1;
            j -= 1;
            curr -= 1;
            ops.push(DiffOp::Equal(offset_a + i, offset_b + j));
            continue;
        }
        let left = (l_hist[j - 1] & mask_rows(i)).count_ones();
        if left == curr {
            j -= 1;
            ops.push(DiffOp::Insert(offset_b + j));
        } else {
            i -= 1;
            curr -= bit_i;
            ops.push(DiffOp::Delete(offset_a + i));
        }
    }
    while j > 0 {
        j -= 1;
        ops.push(DiffOp::Insert(offset_b + j));
    }
    while i > 0 {
        i -= 1;
        ops.push(DiffOp::Delete(offset_a + i));
    }
    ops.reverse();
    ops
}
