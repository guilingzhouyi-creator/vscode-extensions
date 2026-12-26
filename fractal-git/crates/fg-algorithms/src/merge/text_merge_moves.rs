//! Module: fg-algorithms::merge::text_merge_moves — Move-Aware Conflict Grafting
//! File Path: crates/fg-algorithms/src/merge/text_merge_moves.rs
//! Architecture Role: Resolves delete-vs-modify conflicts cleanly when one side unambiguously moved
//!   a `>= 5`-line block (`>= 90%` similarity) to a destination with zero overlapping edits.

use crate::diff::advanced::AdvancedDiffEngine;
use crate::diff::offset_edit::{AdvancedDiffOptions, AdvancedDiffResult, MovedBlock};

use super::{write_line, ClusterRange, EditSide, LineEdit, TaggedEdit, TextThreeWayMerge};

const MIN_LINES: usize = 5;
const MIN_SIM_BPS: u16 = 9_000;

/// Bundled cluster topology and conflict labels passed to [`plan_move_grafts`].
pub(super) struct MergeGraftPlanInput<'a> {
    pub(super) all_edits: &'a [TaggedEdit<'a>],
    pub(super) cluster_ranges: &'a [ClusterRange],
    pub(super) labels: (&'a str, &'a str),
}

struct GraftCtx<'a> {
    inp: MergeGraftPlanInput<'a>,
    lines: (&'a [&'a str], &'a [&'a str], &'a [&'a str]),
    bufs: (Vec<&'a str>, Vec<&'a str>, String, String, String),
    claimed: Vec<bool>,
}

/// Plans clean source/destination cluster overrides for unambiguous move-vs-edit conflicts.
pub(super) fn plan_move_grafts(
    texts: (&str, &str, &str),
    lines: (&[&str], &[&str], &[&str]),
    inp: MergeGraftPlanInput<'_>,
) -> Option<Vec<Option<Vec<u8>>>> {
    let mut ctx = GraftCtx {
        claimed: vec![false; inp.cluster_ranges.len()],
        inp,
        lines,
        bufs: Default::default(),
    };
    let (mut cands, mut need_o, mut need_t) = (Vec::with_capacity(4), false, false);
    for (idx, r) in ctx.inp.cluster_ranges.iter().enumerate() {
        if let Some(side) = deleted_mover(&mut ctx, r) {
            need_o |= side == EditSide::Ours;
            need_t |= side == EditSide::Theirs;
            cands.push((idx, side));
        }
    }
    if cands.is_empty() {
        return None;
    }
    let opts = AdvancedDiffOptions {
        compute_inline_edits: false,
        min_move_lines: MIN_LINES,
        min_move_similarity_bps: MIN_SIM_BPS,
        ..Default::default()
    };
    let o_adv = need_o.then(|| AdvancedDiffEngine::diff(texts.0, texts.1, &opts));
    let t_adv = need_t.then(|| AdvancedDiffEngine::diff(texts.0, texts.2, &opts));
    let mut plan = vec![None; ctx.inp.cluster_ranges.len()];
    let (mut empty_buf, mut any_grafted) = (Vec::new(), false);
    for (src_idx, mover) in cands {
        let adv = if mover == EditSide::Ours {
            o_adv.as_ref()
        } else {
            t_adv.as_ref()
        };
        let Some((dest_idx, grafted)) = try_graft(&mut ctx, (src_idx, mover), adv) else {
            continue;
        };
        ctx.claimed[dest_idx] = true;
        plan[src_idx] = Some(std::mem::take(&mut empty_buf));
        plan[dest_idx] = Some(grafted);
        any_grafted = true;
    }
    any_grafted.then_some(plan)
}

fn try_graft(
    ctx: &mut GraftCtx<'_>,
    meta: (usize, EditSide),
    adv_opt: Option<&AdvancedDiffResult>,
) -> Option<(usize, Vec<u8>)> {
    let ((src_idx, mover), adv) = (meta, adv_opt.filter(|a| !a.hit_budget_limit)?);
    let r = ctx.inp.cluster_ranges[src_idx];
    let ce = &ctx.inp.all_edits[r.start_idx..r.end_idx];
    let is_ours = mover == EditSide::Ours;
    let editor = [EditSide::Ours, EditSide::Theirs][usize::from(is_ours)];
    let blk = unique_block(&adv.moved_blocks, &r, (ce, editor))?;
    let (dest_idx, dest_ed) = find_dest(ctx, (mover, src_idx, blk))?;
    let (os, oe) = (blk.old_lines.start as usize, blk.old_lines.end as usize);
    let (ns, ne) = (blk.new_lines.start as usize, blk.new_lines.end as usize);
    let mover_l = [ctx.lines.2, ctx.lines.1][usize::from(is_ours)];
    ctx.bufs.0.clear();
    TextThreeWayMerge::reconstruct_cluster_slice(ctx.lines.0, os, oe, ce, editor, &mut ctx.bufs.0);
    join_into(&ctx.lines.0[os..oe], &mut ctx.bufs.2);
    join_into(&mover_l[ns..ne], &mut ctx.bufs.3);
    join_into(&ctx.bufs.0, &mut ctx.bufs.4);
    let (b, m, e) = (
        ctx.bufs.2.as_str(),
        ctx.bufs.3.as_str(),
        ctx.bufs.4.as_str(),
    );
    let texts = [(b, e, m), (b, m, e)][usize::from(is_ours)];
    let merged = TextThreeWayMerge::merge_utf8_inner(texts, ctx.inp.labels, false);
    if !merged.is_clean {
        return None;
    }
    let (pref, suff) = (ns - dest_ed.target_start, ne - dest_ed.target_start);
    let mut out = Vec::with_capacity(merged.content.len() + 64);
    dest_ed.new_lines[..pref]
        .iter()
        .for_each(|l| write_line(&mut out, l));
    out.extend_from_slice(&merged.content);
    if !merged.content.is_empty() && !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    dest_ed.new_lines[suff..]
        .iter()
        .for_each(|l| write_line(&mut out, l));
    Some((dest_idx, out))
}

fn deleted_mover(ctx: &mut GraftCtx<'_>, r: &ClusterRange) -> Option<EditSide> {
    let ce = &ctx.inp.all_edits[r.start_idx..r.end_idx];
    if r.base_end.saturating_sub(r.base_start) < MIN_LINES
        || !ce.iter().any(|e| e.side == EditSide::Ours)
        || !ce.iter().any(|e| e.side == EditSide::Theirs)
    {
        return None;
    }
    let (ob, tb) = (&mut ctx.bufs.0, &mut ctx.bufs.1);
    ob.clear();
    tb.clear();
    for (side, buf) in [(EditSide::Ours, ob), (EditSide::Theirs, tb)] {
        let base = ctx.lines.0;
        TextThreeWayMerge::reconstruct_cluster_slice(base, r.base_start, r.base_end, ce, side, buf);
    }
    match (ctx.bufs.0.is_empty(), ctx.bufs.1.is_empty()) {
        (true, false) => Some(EditSide::Ours),
        (false, true) => Some(EditSide::Theirs),
        _ => None,
    }
}

fn unique_block<'a>(
    blocks: &'a [MovedBlock],
    r: &ClusterRange,
    edits_and_side: (&[TaggedEdit<'_>], EditSide),
) -> Option<&'a MovedBlock> {
    let ((ce, editor), mut hit) = (edits_and_side, None);
    for b in blocks {
        let (os, oe) = (b.old_lines.start as usize, b.old_lines.end as usize);
        let in_blk = ce.iter().filter(|e| e.side == editor).all(|e| {
            let (bs, be) = (e.edit.base_start, e.edit.base_end);
            (bs == be && bs > os && be < oe) || (bs != be && bs >= os && be <= oe)
        });
        if b.similarity_bps >= MIN_SIM_BPS
            && oe.saturating_sub(os) >= MIN_LINES
            && os >= r.base_start
            && oe <= r.base_end
            && in_blk
        {
            if hit.is_some() {
                return None;
            }
            hit = Some(b);
        }
    }
    hit
}

fn find_dest<'a>(
    ctx: &GraftCtx<'a>,
    target: (EditSide, usize, &MovedBlock),
) -> Option<(usize, LineEdit<'a>)> {
    let (mover, src_idx, blk) = target;
    let (ns, ne) = (blk.new_lines.start as usize, blk.new_lines.end as usize);
    let (os, oe) = (blk.old_lines.start as usize, blk.old_lines.end as usize);
    let editor = [EditSide::Ours, EditSide::Theirs][usize::from(mover == EditSide::Ours)];
    let base_block = &ctx.lines.0[os..oe];
    let mut chosen: Option<(usize, LineEdit<'a>)> = None;
    for (idx, r) in ctx.inp.cluster_ranges.iter().enumerate() {
        let ce = &ctx.inp.all_edits[r.start_idx..r.end_idx];
        for ed in ce.iter().filter(|e| e.side == mover).map(|t| t.edit) {
            if ed.target_start <= ns && ed.target_start + ed.new_lines.len() >= ne {
                let (pref, suff) = (ns - ed.target_start, ne - ed.target_start);
                if ce.len() != 1
                    || ce.iter().any(|e| e.side == editor)
                    || idx == src_idx
                    || ctx.claimed[idx]
                    || chosen.is_some()
                    || has_dup(base_block, &ed.new_lines[..pref])
                    || has_dup(base_block, &ed.new_lines[suff..])
                {
                    return None;
                }
                chosen = Some((idx, ed));
            } else if has_dup(base_block, ed.new_lines) {
                return None;
            }
        }
    }
    chosen
}

fn has_dup(base_block: &[&str], cand: &[&str]) -> bool {
    cand.len() >= MIN_LINES
        && base_block.iter().filter(|l| cand.contains(l)).count() * 10_000
            >= base_block.len() * MIN_SIM_BPS as usize
}

fn join_into(lines: &[&str], out: &mut String) {
    out.clear();
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
}
