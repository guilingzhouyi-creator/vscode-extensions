//! Module: fg-algorithms::diff::eloc_5d_moves — Move-Conservation Discount for 5D ELOC
//! File Path: crates/fg-algorithms/src/diff/eloc_5d_moves.rs
//! Architecture Role: Applies a `0.15x` conservation weight to pure moved lines detected by
//!   `AdvancedDiffEngine` while preserving full `1.0x` charge on lines touched by `inner_edits`.

use super::{DiffDeltaCounters, FloatPrecisionExt, LineSemanticKind};
use crate::diff::advanced::AdvancedDiffEngine;
use crate::diff::line_table::LineTable;
use crate::diff::offset_edit::{AdvancedDiffOptions, OffsetEdit};

/// ELOC conservation weight charged for pure moved substantive lines (`15%`).
pub const MOVE_CONSERVATION_WEIGHT: f64 = 0.15;

/// Minimum added and deleted lines required before running moved-block conservation.
pub const MOVE_GATE_MIN_LINES: usize = 5;

/// Minimum similarity in basis points (`90.00%`) required to qualify as a conserved move.
pub const MOVE_GATE_MIN_SIMILARITY_BPS: u16 = 9_000;

/// Semantic line classification and change flags for one side of a diff.
pub(super) type SideFlags<'a> = (&'a [LineSemanticKind], &'a [bool]);

/// Discounts `counters.effective_lines_added` and `counters.effective_lines_deleted` for
/// unchanged substantive lines inside high-similarity moved blocks.
pub(super) fn apply_move_conservation(
    texts: (&str, &str),
    sides: (SideFlags<'_>, SideFlags<'_>),
    counters: &mut DiffDeltaCounters,
) {
    if counters.physical_lines_added < MOVE_GATE_MIN_LINES
        || counters.physical_lines_deleted < MOVE_GATE_MIN_LINES
    {
        return;
    }

    let (old_text, new_text) = texts;
    let ((old_kinds, old_changed), (new_kinds, new_changed)) = sides;
    let opts = AdvancedDiffOptions {
        compute_inline_edits: true,
        detect_moves: true,
        min_move_lines: MOVE_GATE_MIN_LINES,
        min_move_similarity_bps: MOVE_GATE_MIN_SIMILARITY_BPS,
        ..AdvancedDiffOptions::default()
    };
    let adv = AdvancedDiffEngine::diff(old_text, new_text, &opts);
    if adv.moved_blocks.is_empty() {
        return;
    }

    let old_table = LineTable::from_slice_spans_only(old_text.as_bytes(), 0);
    let new_table = LineTable::from_slice_spans_only(new_text.as_bytes(), 0);
    let byte_sides = (old_text.as_bytes(), new_text.as_bytes());
    let mut pure_moved_del_eloc = 0usize;
    let mut pure_moved_add_eloc = 0usize;

    for block in &adv.moved_blocks {
        let mut block_del = 0usize;
        let old_limit = old_table.len().min(old_kinds.len()).min(old_changed.len());
        let old_start = (block.old_lines.start as usize).min(old_limit);
        let old_end = (block.old_lines.end as usize).min(old_limit);
        for line_idx in old_start..old_end {
            if old_changed[line_idx]
                && old_kinds[line_idx] == LineSemanticKind::Substantive
                && !is_old_line_touched(
                    (old_table.starts[line_idx], old_table.ends[line_idx]),
                    byte_sides,
                    &block.inner_edits,
                )
            {
                block_del += 1;
            }
        }

        let mut block_add = 0usize;
        let new_limit = new_table.len().min(new_kinds.len()).min(new_changed.len());
        let new_start = (block.new_lines.start as usize).min(new_limit);
        let new_end = (block.new_lines.end as usize).min(new_limit);
        for line_idx in new_start..new_end {
            if new_changed[line_idx]
                && new_kinds[line_idx] == LineSemanticKind::Substantive
                && !is_new_line_touched(
                    (new_table.starts[line_idx], new_table.ends[line_idx]),
                    byte_sides,
                    &block.inner_edits,
                )
            {
                block_add += 1;
            }
        }

        let conserved = block_del.min(block_add);
        pure_moved_del_eloc += conserved;
        pure_moved_add_eloc += conserved;
    }

    let discount_factor = 1.0 - MOVE_CONSERVATION_WEIGHT;
    let add_discount =
        (pure_moved_add_eloc as f64 * discount_factor).min(counters.effective_lines_added);
    let del_discount =
        (pure_moved_del_eloc as f64 * discount_factor).min(counters.effective_lines_deleted);
    counters.effective_lines_added = (counters.effective_lines_added - add_discount)
        .max(0.0)
        .round_to_precision(4);
    counters.effective_lines_deleted = (counters.effective_lines_deleted - del_discount)
        .max(0.0)
        .round_to_precision(4);
}

fn is_old_line_touched(span: (u32, u32), bytes: (&[u8], &[u8]), edits: &[OffsetEdit]) -> bool {
    let ((l_start, l_end), (old_bytes, new_bytes)) = (span, bytes);
    edits.iter().any(|edit| {
        if edit.old_start < edit.old_end {
            edit.old_start < l_end && edit.old_end > l_start
        } else {
            (edit.old_start > l_start && edit.old_start < l_end)
                || (edit.old_start == l_start
                    && edit.new_end > edit.new_start
                    && new_bytes.get(edit.new_end as usize - 1) != Some(&b'\n'))
                || (edit.old_start == l_end
                    && l_end > l_start
                    && old_bytes.get(l_end as usize - 1) != Some(&b'\n'))
        }
    })
}

fn is_new_line_touched(span: (u32, u32), bytes: (&[u8], &[u8]), edits: &[OffsetEdit]) -> bool {
    let ((l_start, l_end), (old_bytes, new_bytes)) = (span, bytes);
    edits.iter().any(|edit| {
        if edit.new_start < edit.new_end {
            edit.new_start < l_end && edit.new_end > l_start
        } else {
            (edit.new_start > l_start && edit.new_start < l_end)
                || (edit.new_start == l_start
                    && edit.old_end > edit.old_start
                    && old_bytes.get(edit.old_end as usize - 1) != Some(&b'\n'))
                || (edit.new_start == l_end
                    && l_end > l_start
                    && new_bytes.get(l_end as usize - 1) != Some(&b'\n'))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::evaluate_file_diff_5d_eloc_for_path;
    use super::*;

    fn build_function_lines(count: usize, tag: &str) -> Vec<String> {
        let mut lines = Vec::with_capacity(count);
        lines.push(format!("fn moved_{tag}(input: i32) -> i32 {{"));
        for idx in 1..count - 1 {
            lines.push(format!("    let step_{idx} = input.wrapping_add({idx});"));
        }
        lines.push("    step_1".to_string());
        lines
    }

    fn build_anchor_lines(count: usize) -> Vec<String> {
        (0..count)
            .map(|idx| format!("fn stable_anchor_{idx}(arg: i32) -> i32 {{ arg + {idx} }}"))
            .collect()
    }

    #[test]
    fn intact_30_line_move_discounts_eloc_to_15_percent() {
        let func = build_function_lines(30, "intact");
        let anchors = build_anchor_lines(40);
        let old_text = format!("{}\n{}\n", func.join("\n"), anchors.join("\n"));
        let new_text = format!("{}\n{}\n", anchors.join("\n"), func.join("\n"));

        let delta = evaluate_file_diff_5d_eloc_for_path("src/sample.rs", &old_text, &new_text);
        assert_eq!(delta.physical_lines_added, 30);
        assert_eq!(delta.physical_lines_deleted, 30);
        assert!((delta.effective_lines_added - 4.5).abs() < 1e-6);
        assert!((delta.effective_lines_deleted - 4.5).abs() < 1e-6);
        assert!(delta.preservation_ratio_added >= 0.99);
    }

    #[test]
    fn uncommenting_20_lines_from_block_comment_gets_zero_move_discount() {
        let body = build_function_lines(20, "uncommented");
        let anchors = build_anchor_lines(30);
        let old_text = format!("/*\n{}\n*/\n{}\n", body.join("\n"), anchors.join("\n"));
        let new_text = format!("{}\n{}\n", anchors.join("\n"), body.join("\n"));

        let delta = evaluate_file_diff_5d_eloc_for_path("src/sample.rs", &old_text, &new_text);
        assert!(
            delta.effective_lines_added >= 20.0,
            "uncommenting must get zero move discount, got {}",
            delta.effective_lines_added
        );
    }

    #[test]
    fn moved_block_with_10_rewritten_inner_lines_charges_full_weight_on_rewrites() {
        let old_func = build_function_lines(100, "edited");
        let mut new_func = old_func.clone();
        for offset in 0..10 {
            let idx = 5 + offset * 9;
            new_func[idx] = format!(
                "    let rewritten_{idx} = input.saturating_mul({});",
                idx + 77
            );
        }
        let anchors = build_anchor_lines(120);
        let old_text = format!("{}\n{}\n", old_func.join("\n"), anchors.join("\n"));
        let new_text = format!("{}\n{}\n", anchors.join("\n"), new_func.join("\n"));

        let delta = evaluate_file_diff_5d_eloc_for_path("src/sample.rs", &old_text, &new_text);
        let expected = 10.0 + 90.0 * MOVE_CONSERVATION_WEIGHT;
        assert!((delta.effective_lines_added - expected).abs() < 1e-6);
        assert!((delta.effective_lines_deleted - expected).abs() < 1e-6);
    }
}
