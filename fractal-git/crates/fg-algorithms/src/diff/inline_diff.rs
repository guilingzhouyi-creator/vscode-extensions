//! Module: fg-algorithms::diff::inline_diff — Intra-Line UTF-8 Token Sub-Diff
//! File Path: crates/fg-algorithms/src/diff/inline_diff.rs
//! Architecture Role: Refines line-level modified hunks into word/punctuation/char byte edits
//!   while guaranteeing UTF-8 char boundaries and exact byte reconstruction.

use imara_diff::{Algorithm, Diff, InternedInput};

use crate::diff::bit_parallel::{
    bit_parallel_diff_with_state, BitParallelDiffState, BIT_PARALLEL_MAX_LINES,
};
use crate::diff::bit_parallel_wide::{
    bit_parallel_wide_diff_with_state, BitParallelWideState, BIT_PARALLEL_WIDE_MAX_LINES,
};
use crate::diff::offset_edit::OffsetEdit;

const MAX_MICRO_GAP_BYTES: usize = 2;

/// Tokenizes `slice` into UTF-8 safe `(start, end)` byte spans grouping ASCII identifiers,
/// horizontal whitespace runs, and individual punctuation/UTF-8 characters.
pub fn tokenize_utf8_spans(slice: &str, out: &mut Vec<(u32, u32)>) {
    out.clear();
    let bytes = slice.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let b = bytes[pos];
        let mut end = pos + 1;
        if b.is_ascii_alphanumeric() || b == b'_' {
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
        } else if b == b' ' || b == b'\t' {
            while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
                end += 1;
            }
        } else {
            let clen = slice[pos..].chars().next().map_or(1, char::len_utf8);
            end = (pos + clen).min(bytes.len());
        }
        out.push((pos as u32, end as u32));
        pos = end;
    }
}

/// Computes intra-hunk word/char `OffsetEdit`s within `hunk`, returning `(edits, hit_budget)`.
/// Falls back cleanly to a single whole-hunk `OffsetEdit` if `max_budget_ops` is exceeded.
pub fn compute_inline_edits(
    old_full: &str,
    new_full: &str,
    hunk: OffsetEdit,
    max_budget_ops: usize,
) -> (Vec<OffsetEdit>, bool) {
    let Some(old_s) = old_full.get(hunk.old_start as usize..hunk.old_end as usize) else {
        return (vec![hunk], false);
    };
    let Some(new_s) = new_full.get(hunk.new_start as usize..hunk.new_end as usize) else {
        return (vec![hunk], false);
    };
    if old_s == new_s {
        return (Vec::new(), false);
    }
    if old_s.is_empty() || new_s.is_empty() {
        return (vec![hunk], false);
    }
    if old_s.len().saturating_add(new_s.len()) > max_budget_ops.saturating_mul(8) {
        return (vec![hunk], true);
    }
    let (mut ot, mut nt) = (Vec::with_capacity(16), Vec::with_capacity(16));
    tokenize_utf8_spans(old_s, &mut ot);
    tokenize_utf8_spans(new_s, &mut nt);
    let (pref, suff) = common_edges(
        TokenSide {
            text: old_s,
            spans: &ot,
        },
        TokenSide {
            text: new_s,
            spans: &nt,
        },
    );
    let (co, cn) = (&ot[pref..ot.len() - suff], &nt[pref..nt.len() - suff]);
    if co.is_empty() && cn.is_empty() {
        return (Vec::new(), false);
    }
    if co.len().saturating_add(cn.len()) > max_budget_ops {
        return (vec![hunk], true);
    }
    let (old_chg, new_chg) = align_tokens(
        TokenSide {
            text: old_s,
            spans: co,
        },
        TokenSide {
            text: new_s,
            spans: cn,
        },
    );
    let o_tail = if suff > 0 {
        ot[ot.len() - suff].0
    } else {
        old_s.len() as u32
    };
    let n_tail = if suff > 0 {
        nt[nt.len() - suff].0
    } else {
        new_s.len() as u32
    };
    let raw = build_edits(hunk, (co, &old_chg, o_tail), (cn, &new_chg, n_tail));
    (merge_micro_edits(old_full, new_full, &raw), false)
}

struct TokenSide<'a> {
    text: &'a str,
    spans: &'a [(u32, u32)],
}

fn common_edges(old_side: TokenSide<'_>, new_side: TokenSide<'_>) -> (usize, usize) {
    let (old_s, ot) = (old_side.text, old_side.spans);
    let (new_s, nt) = (new_side.text, new_side.spans);
    let eq = |oi: usize, ni: usize| -> bool {
        let ((os, oe), (ns, ne)) = (ot[oi], nt[ni]);
        old_s.get(os as usize..oe as usize) == new_s.get(ns as usize..ne as usize)
    };
    let min_len = ot.len().min(nt.len());
    let mut pref = 0usize;
    while pref < min_len && eq(pref, pref) {
        pref += 1;
    }
    let mut suff = 0usize;
    while suff < min_len - pref && eq(ot.len() - 1 - suff, nt.len() - 1 - suff) {
        suff += 1;
    }
    (pref, suff)
}

fn align_tokens(old_side: TokenSide<'_>, new_side: TokenSide<'_>) -> (Vec<bool>, Vec<bool>) {
    let (old_s, co) = (old_side.text, old_side.spans);
    let (new_s, cn) = (new_side.text, new_side.spans);
    if co.is_empty() || cn.is_empty() {
        return (vec![true; co.len()], vec![true; cn.len()]);
    }
    let mut input = InternedInput::<&str>::default();
    input.update_before(
        co.iter()
            .filter_map(|&(s, e)| old_s.get(s as usize..e as usize)),
    );
    input.update_after(
        cn.iter()
            .filter_map(|&(s, e)| new_s.get(s as usize..e as usize)),
    );
    let max_len = co.len().max(cn.len());
    if max_len <= BIT_PARALLEL_WIDE_MAX_LINES {
        let o_ids: Vec<u32> = input.before.iter().map(|t| t.0).collect();
        let n_ids: Vec<u32> = input.after.iter().map(|t| t.0).collect();
        if max_len <= BIT_PARALLEL_MAX_LINES {
            let mut st = BitParallelDiffState::new();
            bit_parallel_diff_with_state(&o_ids, &n_ids, &mut st);
            return (st.old_changed, st.new_changed);
        }
        let mut st = BitParallelWideState::new();
        bit_parallel_wide_diff_with_state(&o_ids, &n_ids, &mut st);
        return (st.old_changed, st.new_changed);
    }
    let mut diff_res = Diff::compute(Algorithm::Histogram, &input);
    diff_res.postprocess_no_heuristic(&input);
    let old_chg = (0..co.len())
        .map(|i| diff_res.is_removed(i as u32))
        .collect();
    let new_chg = (0..cn.len()).map(|i| diff_res.is_added(i as u32)).collect();
    (old_chg, new_chg)
}

fn build_edits(
    hunk: OffsetEdit,
    old_side: (&[(u32, u32)], &[bool], u32),
    new_side: (&[(u32, u32)], &[bool], u32),
) -> Vec<OffsetEdit> {
    let ((o_sp, o_ch, o_tail), (n_sp, n_ch, n_tail)) = (old_side, new_side);
    let (mut raw, mut oi, mut ni) = (Vec::with_capacity(8), 0usize, 0usize);
    while oi < o_sp.len() || ni < n_sp.len() {
        while oi < o_sp.len() && ni < n_sp.len() && !o_ch[oi] && !n_ch[ni] {
            (oi, ni) = (oi + 1, ni + 1);
        }
        if oi == o_sp.len() && ni == n_sp.len() {
            break;
        }
        let os = o_sp.get(oi).map_or(o_tail, |s| s.0);
        let ns = n_sp.get(ni).map_or(n_tail, |s| s.0);
        let (mut oe, mut ne) = (os, ns);
        while oi < o_sp.len() && o_ch[oi] {
            oe = o_sp[oi].1;
            oi += 1;
        }
        while ni < n_sp.len() && n_ch[ni] {
            ne = n_sp[ni].1;
            ni += 1;
        }
        raw.push(OffsetEdit {
            old_start: hunk.old_start + os,
            old_end: hunk.old_start + oe,
            new_start: hunk.new_start + ns,
            new_end: hunk.new_start + ne,
        });
    }
    raw
}

fn merge_micro_edits(old_full: &str, new_full: &str, raw: &[OffsetEdit]) -> Vec<OffsetEdit> {
    let mut merged: Vec<OffsetEdit> = Vec::with_capacity(raw.len());
    let (ob, nb) = (old_full.as_bytes(), new_full.as_bytes());
    let is_punct = |b: &u8| *b == b' ' || *b == b'\t' || b.is_ascii_punctuation();
    for &next in raw {
        let merge = merged.last().is_some_and(|p| {
            let go = ob
                .get(p.old_end as usize..next.old_start as usize)
                .unwrap_or(&[]);
            let gn = nb
                .get(p.new_end as usize..next.new_start as usize)
                .unwrap_or(&[]);
            (go.is_empty() && gn.is_empty())
                || (go.len() <= MAX_MICRO_GAP_BYTES && go == gn && go.iter().all(is_punct))
        });
        if merge {
            if let Some(prev) = merged.last_mut() {
                (prev.old_end, prev.new_end) = (next.old_end, next.new_end);
            }
        } else {
            merged.push(next);
        }
    }
    merged
}
