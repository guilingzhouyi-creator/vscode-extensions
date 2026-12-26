//! Module: fg-algorithms::diff::moved_blocks — Intra-File Moved Code Block Detector
//! File Path: crates/fg-algorithms/src/diff/moved_blocks.rs
//! Architecture Role: Discovers moved/edited/re-indented code blocks across deleted and added
//!   hunks via a 3-line shingle inverted index, bidirectional expansion, and `inline_diff`.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;

#[path = "moved_blocks_expand.rs"]
mod expand;

use self::expand::{eval_match, MoveCandidate, Pool, SeedAnchor};
use crate::diff::inline_diff::compute_inline_edits;
use crate::diff::line_table::{fx_hash_bytes, LineTable};
use crate::diff::offset_edit::{AdvancedDiffOptions, LineEdit, MovedBlock, OffsetEdit};
use crate::diff::xdiff_prepare::FastByteHasher;

const MAX_POSTINGS: usize = 16;

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastByteHasher>>;
type Postings = ([u64; MAX_POSTINGS], usize);

/// Detects moved code blocks between deleted/replaced old hunks and added/replaced new hunks.
pub fn detect_moved_blocks(
    old_text: &str,
    new_text: &str,
    old_table: &LineTable,
    new_table: &LineTable,
    line_edits: &[LineEdit],
    opts: &AdvancedDiffOptions,
) -> (Vec<MovedBlock>, bool) {
    if !opts.detect_moves || line_edits.is_empty() || opts.min_move_lines == 0 {
        return (Vec::new(), false);
    }
    let old_pool = collect_side((old_text, old_table, true), line_edits, opts.min_move_lines);
    let new_pool = collect_side(
        (new_text, new_table, false),
        line_edits,
        opts.min_move_lines,
    );
    if old_pool.0.is_empty() || new_pool.0.is_empty() {
        return (Vec::new(), false);
    }
    let slen = opts.min_move_lines.clamp(1, 3);
    let mut index: FastMap<u64, Postings> =
        HashMap::with_capacity_and_hasher(old_pool.1.len(), Default::default());
    for (block_idx, &(range, pool_off)) in old_pool.0.iter().enumerate() {
        for loc in 0..=((range.end - range.start) as usize).saturating_sub(slen) {
            let pos = pool_off + loc;
            if old_pool.2[pos..pos + slen].iter().any(|&w| w > 0) {
                let entry = index
                    .entry(shingle(&old_pool.1[pos..pos + slen]))
                    .or_insert(([0; MAX_POSTINGS], 0));
                if entry.1 < MAX_POSTINGS {
                    entry.0[entry.1] = ((block_idx as u64) << 32) | (loc as u64);
                    entry.1 += 1;
                }
            }
        }
    }
    let (mut cands, used, mut hit) = find_candidates((&old_pool, &new_pool), &index, (slen, opts));
    cands.sort_by_key(|cand| core::cmp::Reverse((cand.matched_lines, cand.similarity_bps)));

    let mut out: Vec<MovedBlock> = Vec::with_capacity(cands.len().min(16));
    let mut rem = opts.max_budget_ops.saturating_sub(used);
    for cand in cands {
        let (ol, nl) = (cand.old_lines, cand.new_lines);
        let clash = out.iter().any(|m| {
            (m.old_lines.start < ol.end && ol.start < m.old_lines.end)
                || (m.new_lines.start < nl.end && nl.start < m.new_lines.end)
        });
        if clash {
            continue;
        }
        let span = OffsetEdit {
            old_start: old_table.starts[ol.start as usize],
            old_end: old_table.ends[ol.end as usize - 1],
            new_start: new_table.starts[nl.start as usize],
            new_end: new_table.ends[nl.end as usize - 1],
        };
        let (inner_edits, inner_hit) = compute_inline_edits(old_text, new_text, span, rem);
        hit |= inner_hit;
        rem = rem.saturating_sub(((span.old_end - span.old_start) as usize).min(rem));
        out.push(MovedBlock {
            old_lines: ol,
            new_lines: nl,
            similarity_bps: cand.similarity_bps,
            inner_edits,
        });
    }
    (out, hit)
}

fn collect_side(side: (&str, &LineTable, bool), edits: &[LineEdit], min_lines: usize) -> Pool {
    let (text, tbl, is_old) = side;
    let (mut blocks, mut hashes, mut non_ws) = (Vec::new(), Vec::new(), Vec::new());
    for edit in edits {
        let range = if is_old {
            edit.old_lines
        } else {
            edit.new_lines
        };
        if (range.end.saturating_sub(range.start) as usize) < min_lines
            || range.end as usize > tbl.len()
        {
            continue;
        }
        let start = hashes.len();
        for idx in range.start as usize..range.end as usize {
            let raw = tbl.line_bytes(text.as_bytes(), idx);
            let trimmed = raw.trim_ascii();
            hashes.push(fx_hash_bytes(trimmed));
            non_ws.push(trimmed.len() as u32);
        }
        blocks.push((range, start));
    }
    (blocks, hashes, non_ws)
}

fn find_candidates(
    pools: (&Pool, &Pool),
    idx: &FastMap<u64, Postings>,
    cfg: (usize, &AdvancedDiffOptions),
) -> (Vec<MoveCandidate>, usize, bool) {
    let ((old_pool, new_pool), (slen, opts)) = (pools, cfg);
    let (mut cands, mut ops, mut hit) = (Vec::new(), 0usize, false);
    let mut seen: HashSet<(usize, i32), BuildHasherDefault<FastByteHasher>> = Default::default();
    'outer: for &(new_range, new_off) in &new_pool.0 {
        seen.clear();
        for new_loc in 0..=((new_range.end - new_range.start) as usize).saturating_sub(slen) {
            ops += 1;
            if ops > opts.max_budget_ops {
                hit = true;
                break 'outer;
            }
            let pos = new_off + new_loc;
            let has_ws = new_pool.2[pos..pos + slen].iter().any(|&w| w > 0);
            let Some(post) = has_ws
                .then(|| idx.get(&shingle(&new_pool.1[pos..pos + slen])))
                .flatten()
            else {
                continue;
            };
            for &packed in &post.0[..post.1] {
                let (old_bi, old_loc) = ((packed >> 32) as usize, (packed & 0xFFFF_FFFF) as usize);
                let (old_range, old_off) = old_pool.0[old_bi];
                let diag = (old_range.start as i32 + old_loc as i32)
                    - (new_range.start as i32 + new_loc as i32);
                if !seen.insert((old_bi, diag)) {
                    continue;
                }
                let old_seed = SeedAnchor {
                    pool: old_pool,
                    offset: old_off,
                    range: old_range,
                    loc: old_loc,
                };
                let new_seed = SeedAnchor {
                    pool: new_pool,
                    offset: new_off,
                    range: new_range,
                    loc: new_loc,
                };
                let (cand, exp_ops) = eval_match(old_seed, new_seed, cfg);
                ops += exp_ops;
                if ops > opts.max_budget_ops {
                    hit = true;
                    break 'outer;
                }
                cands.extend(cand);
            }
        }
    }
    (cands, ops, hit)
}

#[inline]
fn shingle(hashes: &[u64]) -> u64 {
    hashes.iter().fold(0x9e3779b97f4a7c15u64, |acc, &val| {
        acc.rotate_left(7) ^ val.wrapping_mul(0x517cc1b727220a95)
    })
}
