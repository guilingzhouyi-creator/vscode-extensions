//! Module: fg-algorithms::diff::moved_blocks_expand — Bidirectional Seed Expansion & Gap Bridging
//! File Path: crates/fg-algorithms/src/diff/moved_blocks_expand.rs
//! Architecture Role: Expands shingle seed matches bidirectionally across edited, inserted, or
//!   deleted interior gaps up to `GAP_LIMIT` lines while computing matched-line similarity.

use crate::diff::offset_edit::{AdvancedDiffOptions, LineRange};

const MIN_MATCHED_BYTES: usize = 40;
const GAP_LIMIT: usize = 4;

/// Per-side indexed line ranges, normalized line hashes, and non-whitespace byte weights.
pub(super) type Pool = (Vec<(LineRange, usize)>, Vec<u64>, Vec<u32>);

/// Ranked candidate move block produced by seed expansion.
pub(super) struct MoveCandidate {
    pub(super) matched_lines: usize,
    pub(super) similarity_bps: u16,
    pub(super) old_lines: LineRange,
    pub(super) new_lines: LineRange,
}

/// Seed match position within one side's indexed hunk pool.
pub(super) struct SeedAnchor<'a> {
    pub(super) pool: &'a Pool,
    pub(super) offset: usize,
    pub(super) range: LineRange,
    pub(super) loc: usize,
}

struct ExpandSlices<'a> {
    old_hashes: &'a [u64],
    new_hashes: &'a [u64],
    old_weights: &'a [u32],
}

/// Expands one matched shingle seed bidirectionally and scores the resulting block.
pub(super) fn eval_match(
    old_seed: SeedAnchor<'_>,
    new_seed: SeedAnchor<'_>,
    cfg: (usize, &AdvancedDiffOptions),
) -> (Option<MoveCandidate>, usize) {
    let (slen, opts) = cfg;
    let old_len = (old_seed.range.end - old_seed.range.start) as usize;
    let new_len = (new_seed.range.end - new_seed.range.start) as usize;
    let old_hashes = &old_seed.pool.1[old_seed.offset..old_seed.offset + old_len];
    let old_weights = &old_seed.pool.2[old_seed.offset..old_seed.offset + old_len];
    let new_hashes = &new_seed.pool.1[new_seed.offset..new_seed.offset + new_len];
    let new_weights = &new_seed.pool.2[new_seed.offset..new_seed.offset + new_len];
    let slices = ExpandSlices {
        old_hashes,
        new_hashes,
        old_weights,
    };

    let (olo, nlo, ops_back, lines_back, bytes_back) =
        expand_dir(&slices, (old_seed.loc, new_seed.loc), false);
    let (ohi, nhi, ops_fwd, lines_fwd, bytes_fwd) =
        expand_dir(&slices, (old_seed.loc + slen, new_seed.loc + slen), true);

    let mut matched_lines = lines_back + lines_fwd;
    let mut matched_bytes = bytes_back + bytes_fwd;
    for &weight in &old_weights[old_seed.loc..old_seed.loc + slen] {
        if weight > 0 {
            matched_lines += 1;
            matched_bytes += weight as usize;
        }
    }
    let total_ops = ops_back + ops_fwd;
    if (ohi - olo) < opts.min_move_lines || (nhi - nlo) < opts.min_move_lines {
        return (None, total_ops);
    }

    let old_non_blank = old_weights[olo..ohi].iter().filter(|&&w| w > 0).count();
    let new_non_blank = new_weights[nlo..nhi].iter().filter(|&&w| w > 0).count();
    let denom = old_non_blank.max(new_non_blank).max(1);
    let similarity_bps = ((matched_lines * 10_000) / denom).min(10_000) as u16;
    if matched_bytes >= MIN_MATCHED_BYTES && similarity_bps >= opts.min_move_similarity_bps {
        (
            Some(MoveCandidate {
                matched_lines,
                similarity_bps,
                old_lines: LineRange {
                    start: old_seed.range.start + olo as u32,
                    end: old_seed.range.start + ohi as u32,
                },
                new_lines: LineRange {
                    start: new_seed.range.start + nlo as u32,
                    end: new_seed.range.start + nhi as u32,
                },
            }),
            total_ops,
        )
    } else {
        (None, total_ops)
    }
}

fn expand_dir(
    slices: &ExpandSlices<'_>,
    start: (usize, usize),
    forward: bool,
) -> (usize, usize, usize, usize, usize) {
    let (oh, nh, ow) = (slices.old_hashes, slices.new_hashes, slices.old_weights);
    let (mut o, mut n, mut ops, mut lines, mut bytes) = (start.0, start.1, 0usize, 0usize, 0usize);
    while (forward && o < oh.len() && n < nh.len()) || (!forward && o > 0 && n > 0) {
        ops += 1;
        let (co, cn) = if forward { (o, n) } else { (o - 1, n - 1) };
        if oh[co] == nh[cn] {
            if ow[co] > 0 {
                lines += 1;
                bytes += ow[co] as usize;
            }
            (o, n) = if forward {
                (o + 1, n + 1)
            } else {
                (o - 1, n - 1)
            };
        } else if let Some((do_, dn)) = bridge_gap((oh, nh), (o, n), forward) {
            let anchor_start = if forward { o + do_ - 2 } else { o - do_ };
            for &weight in &ow[anchor_start..anchor_start + 2] {
                if weight > 0 {
                    lines += 1;
                    bytes += weight as usize;
                }
            }
            (o, n) = if forward {
                (o + do_, n + dn)
            } else {
                (o - do_, n - dn)
            };
        } else {
            break;
        }
    }
    (o, n, ops, lines, bytes)
}

fn bridge_gap(
    hashes: (&[u64], &[u64]),
    pos: (usize, usize),
    forward: bool,
) -> Option<(usize, usize)> {
    let (oh, nh) = hashes;
    for total_gap in 1..=(GAP_LIMIT * 2) {
        let d1_min = total_gap.saturating_sub(GAP_LIMIT);
        let d1_max = total_gap.min(GAP_LIMIT);
        for d1 in d1_min..=d1_max {
            let d2 = total_gap - d1;
            let (oi, ni) = if forward {
                (pos.0 + d1, pos.1 + d2)
            } else if pos.0 >= d1 + 2 && pos.1 >= d2 + 2 {
                (pos.0 - d1 - 2, pos.1 - d2 - 2)
            } else {
                continue;
            };
            if oi + 1 < oh.len() && ni + 1 < nh.len() && oh[oi..oi + 2] == nh[ni..ni + 2] {
                return Some((d1 + 2, d2 + 2));
            }
        }
    }
    None
}
