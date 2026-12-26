//! Module: fg-algorithms::diff::advanced — Multi-Stage Adaptive Diff Engine
//! File Path: crates/fg-algorithms/src/diff/advanced.rs
//! Architecture Role: Orchestrates prefix/suffix line trimming, 64-bit/256-bit bit-parallel
//!   Myers + Histogram routing, Git indent compaction, intra-line token sub-diff, and
//!   intra-file moved block detection into a unified byte-offset result.

use imara_diff::{Algorithm, Diff, InternedInput};

use crate::diff::bit_parallel::{bit_parallel_diff, BIT_PARALLEL_MAX_LINES};
use crate::diff::bit_parallel_wide::{bit_parallel_wide_diff, BIT_PARALLEL_WIDE_MAX_LINES};
use crate::diff::compact::{Compaction, Side};
use crate::diff::inline_diff::compute_inline_edits;
use crate::diff::line_table::{common_line_edges, LineTable};
use crate::diff::moved_blocks::detect_moved_blocks;
use crate::diff::offset_edit::{
    AdvancedDiffOptions, AdvancedDiffResult, LineEdit, LineRange, MovedBlock, OffsetEdit,
};

/// Multi-stage adaptive diff engine producing line edits, intra-line offsets, and moved blocks.
#[derive(Debug, Clone, Copy, Default)]
pub struct AdvancedDiffEngine;

impl AdvancedDiffEngine {
    /// Computes line edits, optional intra-line byte edits, and optional moved blocks between
    /// `old_text` and `new_text`.
    pub fn diff(old_text: &str, new_text: &str, opts: &AdvancedDiffOptions) -> AdvancedDiffResult {
        if old_text.len() > u32::MAX as usize || new_text.len() > u32::MAX as usize {
            return AdvancedDiffResult {
                line_edits: Vec::new(),
                moved_blocks: Vec::new(),
                hit_budget_limit: true,
            };
        }
        if old_text == new_text {
            return AdvancedDiffResult {
                line_edits: Vec::new(),
                moved_blocks: Vec::new(),
                hit_budget_limit: false,
            };
        }
        let (pref, suff) = common_line_edges(old_text.as_bytes(), new_text.as_bytes());
        let (old_end, new_end) = (old_text.len() - suff, new_text.len() - suff);
        let old_core = old_text.get(pref..old_end).unwrap_or(old_text);
        let new_core = new_text.get(pref..new_end).unwrap_or(new_text);
        let pref_lines =
            fg_core::simd::scan_text_stats_simd(&old_text.as_bytes()[..pref], false).lf as u32;

        let old_t = LineTable::from_slice_spans_only(old_core.as_bytes(), pref as u32);
        let new_t = LineTable::from_slice_spans_only(new_core.as_bytes(), pref as u32);
        let (old_chg, new_chg) =
            align_core((old_text, new_text), (old_core, &old_t), (new_core, &new_t));

        let (mut line_edits, budget_rem, mut hit_budget) = build_line_edits(
            (old_text, new_text),
            (
                (&old_t, &old_chg, old_end as u32),
                (&new_t, &new_chg, new_end as u32),
            ),
            opts,
        );

        let mut moved_blocks = if opts.detect_moves && !hit_budget {
            let move_opts = AdvancedDiffOptions {
                max_budget_ops: budget_rem,
                ..*opts
            };
            let (blocks, m_hit) =
                detect_moved_blocks(old_text, new_text, &old_t, &new_t, &line_edits, &move_opts);
            hit_budget |= m_hit;
            blocks
        } else {
            Vec::new()
        };

        if pref_lines > 0 {
            shift_lines(&mut line_edits, &mut moved_blocks, pref_lines);
        }
        AdvancedDiffResult {
            line_edits,
            moved_blocks,
            hit_budget_limit: hit_budget,
        }
    }
}

fn align_core(
    texts: (&str, &str),
    old_s: (&str, &LineTable),
    new_s: (&str, &LineTable),
) -> (Vec<bool>, Vec<bool>) {
    let ((old_text, new_text), (old_core, old_t), (new_core, new_t)) = (texts, old_s, new_s);
    let (oc, nc) = (old_t.len(), new_t.len());
    if oc == 0 || nc == 0 {
        return (vec![true; oc], vec![true; nc]);
    }
    let input = InternedInput::new(old_core, new_core);
    if oc <= BIT_PARALLEL_WIDE_MAX_LINES && nc <= BIT_PARALLEL_WIDE_MAX_LINES {
        let o_ids: Vec<u32> = input.before.iter().map(|t| t.0).collect();
        let n_ids: Vec<u32> = input.after.iter().map(|t| t.0).collect();
        let (mut o_chg, mut n_chg) = if oc <= BIT_PARALLEL_MAX_LINES && nc <= BIT_PARALLEL_MAX_LINES
        {
            bit_parallel_diff(&o_ids, &n_ids)
        } else {
            bit_parallel_wide_diff(&o_ids, &n_ids)
        };
        let o_str: Vec<&str> = (0..oc).map(|i| old_t.line_str(old_text, i)).collect();
        let n_str: Vec<&str> = (0..nc).map(|i| new_t.line_str(new_text, i)).collect();
        Compaction::new(
            Side {
                hashes: &o_ids,
                texts: &o_str,
            },
            Side {
                hashes: &n_ids,
                texts: &n_str,
            },
        )
        .run(&mut o_chg, &mut n_chg);
        return (o_chg, n_chg);
    }
    let mut diff_res = Diff::compute(Algorithm::Histogram, &input);
    diff_res.postprocess_lines(&input);
    let o_chg = (0..oc).map(|i| diff_res.is_removed(i as u32)).collect();
    let n_chg = (0..nc).map(|i| diff_res.is_added(i as u32)).collect();
    (o_chg, n_chg)
}

type SideLayout<'a> = (&'a LineTable, &'a [bool], u32);

fn build_line_edits(
    texts: (&str, &str),
    sides: (SideLayout<'_>, SideLayout<'_>),
    opts: &AdvancedDiffOptions,
) -> (Vec<LineEdit>, usize, bool) {
    let ((ot, oc, o_end), (nt, nc, n_end)) = sides;
    let (mut edits, mut rem, mut hit) = (Vec::with_capacity(16), opts.max_budget_ops, false);
    let (mut oi, mut ni) = (0usize, 0usize);
    while oi < ot.len() || ni < nt.len() {
        while oi < ot.len() && ni < nt.len() && !oc[oi] && !nc[ni] {
            (oi, ni) = (oi + 1, ni + 1);
        }
        if oi == ot.len() && ni == nt.len() {
            break;
        }
        let (os, ns) = (oi, ni);
        while oi < ot.len() && oc[oi] {
            oi += 1;
        }
        while ni < nt.len() && nc[ni] {
            ni += 1;
        }
        let (old_s, old_e) = span_bytes(ot, (os, oi), o_end);
        let (new_s, new_e) = span_bytes(nt, (ns, ni), n_end);
        let old_bytes = OffsetEdit {
            old_start: old_s,
            old_end: old_e,
            new_start: new_s,
            new_end: new_e,
        };
        let inline_edits = resolve_inline_edits(texts, old_bytes, (opts, &mut rem, &mut hit));
        edits.push(LineEdit {
            old_lines: LineRange {
                start: os as u32,
                end: oi as u32,
            },
            new_lines: LineRange {
                start: ns as u32,
                end: ni as u32,
            },
            old_bytes,
            inline_edits,
        });
    }
    (edits, rem, hit)
}

fn resolve_inline_edits(
    texts: (&str, &str),
    old_bytes: OffsetEdit,
    state: (&AdvancedDiffOptions, &mut usize, &mut bool),
) -> Vec<OffsetEdit> {
    let ((old_text, new_text), (opts, rem, hit)) = (texts, state);
    let has_both =
        old_bytes.old_start < old_bytes.old_end && old_bytes.new_start < old_bytes.new_end;
    if opts.compute_inline_edits && !*hit && has_both {
        let (computed, i_hit) = compute_inline_edits(old_text, new_text, old_bytes, *rem);
        let span_cost = ((old_bytes.old_end - old_bytes.old_start)
            + (old_bytes.new_end - old_bytes.new_start)) as usize
            / 4;
        *rem = rem.saturating_sub(span_cost.min(*rem));
        *hit |= i_hit;
        computed
    } else {
        Vec::new()
    }
}

#[inline]
fn span_bytes(table: &LineTable, bounds: (usize, usize), fallback: u32) -> (u32, u32) {
    let (start_idx, end_idx) = bounds;
    let start = if start_idx < table.len() {
        table.starts[start_idx]
    } else {
        fallback
    };
    let end = if start_idx < end_idx {
        table.ends[end_idx - 1]
    } else {
        start
    };
    (start, end)
}

fn shift_lines(edits: &mut [LineEdit], moves: &mut [MovedBlock], prefix: u32) {
    for edit in edits {
        edit.old_lines.start += prefix;
        edit.old_lines.end += prefix;
        edit.new_lines.start += prefix;
        edit.new_lines.end += prefix;
    }
    for block in moves {
        block.old_lines.start += prefix;
        block.old_lines.end += prefix;
        block.new_lines.start += prefix;
        block.new_lines.end += prefix;
    }
}
