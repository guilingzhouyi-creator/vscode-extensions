//! Module: taxis_cmd::diff_advanced_render — Word Diff, Move Detection & Agent-Compact Rendering
//! File Path: src/bin/taxis_cmd/diff_advanced_render.rs
//! Architecture Role: Integrates `fg_algorithms::diff::AdvancedDiffEngine` into `taxis diff` for
//!   `--detect-moves`, `--word-diff`, and `--format agent-compact`.

use std::io::Write;

use fg_algorithms::diff::{
    AdvancedDiffEngine, AdvancedDiffOptions, AdvancedDiffResult, LineEdit, LineTable, MovedBlock,
};
use fg_algorithms::PatchGenerator;

use super::super::diff::{DiffRenderMode, DiffRequest, FileComparison};

type Ctx<'a> = (&'a str, &'a str, LineTable, LineTable, AdvancedDiffResult);

/// Renders one text `FileComparison` using `AdvancedDiffEngine`.
pub(crate) fn render_advanced_comparison(
    sink: &mut impl Write,
    flags: (&DiffRequest, DiffRenderMode),
    target: (&FileComparison, usize),
) {
    let ((request, mode), (comparison, width)) = (flags, target);
    let (old_text, new_text) = (comparison.side_text(true), comparison.side_text(false));
    let adv_opts = AdvancedDiffOptions {
        compute_inline_edits: true,
        detect_moves: mode.detect_moves || mode.agent_compact,
        ..Default::default()
    };
    let diff = AdvancedDiffEngine::diff(&old_text, &new_text, &adv_opts);
    if diff.line_edits.is_empty() {
        if mode.agent_compact && old_text == new_text && comparison.score.is_some() {
            let _ = writeln!(
                sink,
                "=== {} -> {} (renamed 100%) ===",
                comparison.old_path, comparison.new_path
            );
            return;
        }
        let missing = comparison.old_text.is_none() || comparison.new_text.is_none();
        if !mode.agent_compact && (missing || comparison.score.is_some()) {
            super::write_file_header(sink, comparison, width, false);
        }
        return;
    }
    let ot = LineTable::from_slice(old_text.as_bytes(), 0);
    let nt = LineTable::from_slice(new_text.as_bytes(), 0);
    let ctx: Ctx<'_> = (&old_text, &new_text, ot, nt, diff);
    if mode.agent_compact {
        render_agent_compact(sink, comparison.path(), &ctx);
        return;
    }
    super::write_file_header(sink, comparison, width, false);
    super::write_path_lines(sink, comparison, request.no_prefix);
    if mode.detect_moves {
        write_moved_blocks(sink, &ctx);
    }
    if mode.word_diff {
        render_word_hunks(sink, mode.detect_moves, &ctx);
    } else {
        let patch = PatchGenerator::generate_patch_ref_with_context(
            comparison.path(),
            &old_text,
            &new_text,
            request.context,
        );
        super::render_patch(sink, &patch, &old_text, &new_text, false);
    }
}

fn render_agent_compact(sink: &mut impl Write, path: &str, ctx: &Ctx<'_>) {
    let (old_text, new_text, _, _, diff) = ctx;
    let (mut added, mut removed) = (0u32, 0u32);
    for e in &diff.line_edits {
        added += e.new_lines.end - e.new_lines.start;
        removed += e.old_lines.end - e.old_lines.start;
    }
    let moves = &diff.moved_blocks;
    let _ = writeln!(
        sink,
        "=== {path} (+{added}/-{removed}, moves={}) ===",
        moves.len()
    );
    write_moved_blocks(sink, ctx);
    for e in &diff.line_edits {
        if is_fully_moved(e, moves) {
            continue;
        }
        let overlap = overlaps_moved(e, moves);
        if !overlap && has_inline_pair(e) {
            if e.new_lines.end - e.new_lines.start == 1 {
                let _ = write!(sink, "  @L{}: ", e.new_lines.start + 1);
            } else {
                write_hunk_header(sink, e);
            }
            write_inline_span(sink, (old_text, new_text), e);
        } else {
            write_side(sink, (e, true, true), ("-", "", ctx));
            write_side(sink, (e, false, true), ("+", "", ctx));
        }
    }
}

fn render_word_hunks(sink: &mut impl Write, skip_moved: bool, ctx: &Ctx<'_>) {
    let (old_text, new_text, _, _, diff) = ctx;
    let moves = &diff.moved_blocks;
    for e in &diff.line_edits {
        if skip_moved && is_fully_moved(e, moves) {
            continue;
        }
        write_hunk_header(sink, e);
        let overlap = skip_moved && overlaps_moved(e, moves);
        if !overlap && has_inline_pair(e) {
            write_inline_span(sink, (old_text, new_text), e);
        } else {
            write_side(sink, (e, true, skip_moved), ("[-", "-]", ctx));
            write_side(sink, (e, false, skip_moved), ("{+", "+}", ctx));
        }
    }
}

fn write_moved_blocks(sink: &mut impl Write, ctx: &Ctx<'_>) {
    let (old_text, new_text, _, new_table, diff) = ctx;
    for b in &diff.moved_blocks {
        let (os, oe, ns, ne) = (
            b.old_lines.start + 1,
            b.old_lines.end,
            b.new_lines.start + 1,
            b.new_lines.end,
        );
        let _ = writeln!(
            sink,
            "~ MOVE L{os}-L{oe} -> L{ns}-L{ne} (sim={}%, {} inline edits)",
            b.similarity_bps / 100,
            b.inner_edits.len()
        );
        for inner in &b.inner_edits {
            let ln = new_table
                .starts
                .partition_point(|&s| s <= inner.new_start)
                .max(1);
            let old_f = slice_trimmed(old_text, inner.old_start, inner.old_end);
            let new_f = slice_trimmed(new_text, inner.new_start, inner.new_end);
            let _ = writeln!(sink, "  @L{ln}: [-{old_f}-]{{+{new_f}+}}");
        }
    }
}

fn write_inline_span(sink: &mut impl Write, texts: (&str, &str), edit: &LineEdit) {
    let ((old_text, new_text), span_end) = (texts, edit.old_bytes.new_end as usize);
    let mut cursor = edit.old_bytes.new_start as usize;
    for inline in &edit.inline_edits {
        let (ns, ne) = (
            (inline.new_start as usize).min(span_end),
            (inline.new_end as usize).min(span_end),
        );
        if cursor < ns {
            let _ = sink.write_all(new_text.get(cursor..ns).unwrap_or("").as_bytes());
        }
        let old_f = slice_trimmed(old_text, inline.old_start, inline.old_end);
        let new_f = slice_trimmed(new_text, inline.new_start, inline.new_end);
        let _ = write!(sink, "[-{old_f}-]{{+{new_f}+}}");
        cursor = ne.max(cursor);
    }
    if cursor < span_end {
        let _ = sink.write_all(new_text.get(cursor..span_end).unwrap_or("").as_bytes());
    }
    if !new_text.get(..span_end).is_some_and(|s| s.ends_with('\n')) {
        let _ = writeln!(sink);
    }
}

fn write_side(sink: &mut impl Write, sel: (&LineEdit, bool, bool), fmt: (&str, &str, &Ctx<'_>)) {
    let ((edit, old_side, skip_moved), (pre, suf, (ot, nt, o_tbl, n_tbl, diff))) = (sel, fmt);
    let (r, txt, tbl) = if old_side {
        (edit.old_lines, *ot, o_tbl)
    } else {
        (edit.new_lines, *nt, n_tbl)
    };
    for idx in r.start..r.end {
        if !skip_moved || !in_moved(idx, &diff.moved_blocks, old_side) {
            let line = tbl
                .line_str(txt, idx as usize)
                .trim_end_matches(['\r', '\n']);
            let _ = writeln!(sink, "{pre}{line}{suf}");
        }
    }
}

fn write_hunk_header(sink: &mut impl Write, edit: &LineEdit) {
    let (oc, nc) = (
        edit.old_lines.end - edit.old_lines.start,
        edit.new_lines.end - edit.new_lines.start,
    );
    let (os, ns) = (
        edit.old_lines.start + u32::from(oc > 0),
        edit.new_lines.start + u32::from(nc > 0),
    );
    let _ = writeln!(sink, "@@ -{os},{oc} +{ns},{nc} @@");
}

fn has_inline_pair(edit: &LineEdit) -> bool {
    !edit.inline_edits.is_empty()
        && edit.old_lines.start < edit.old_lines.end
        && edit.new_lines.start < edit.new_lines.end
}

fn in_moved(line: u32, moves: &[MovedBlock], old_side: bool) -> bool {
    moves.iter().any(|b| {
        let r = if old_side { b.old_lines } else { b.new_lines };
        line >= r.start && line < r.end
    })
}

fn overlaps_moved(edit: &LineEdit, moves: &[MovedBlock]) -> bool {
    (edit.old_lines.start..edit.old_lines.end).any(|i| in_moved(i, moves, true))
        || (edit.new_lines.start..edit.new_lines.end).any(|i| in_moved(i, moves, false))
}

fn is_fully_moved(edit: &LineEdit, moves: &[MovedBlock]) -> bool {
    (edit.old_lines.start..edit.old_lines.end).all(|i| in_moved(i, moves, true))
        && (edit.new_lines.start..edit.new_lines.end).all(|i| in_moved(i, moves, false))
}

fn slice_trimmed(text: &str, start: u32, end: u32) -> &str {
    text.get(start as usize..end as usize)
        .unwrap_or("")
        .trim_end_matches(['\r', '\n'])
}
