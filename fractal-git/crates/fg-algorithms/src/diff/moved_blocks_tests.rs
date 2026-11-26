//! Unit tests for `moved_blocks` verifying exact, edited, indented, trivial, and budgeted moves.

use crate::diff::line_table::LineTable;
use crate::diff::moved_blocks::detect_moved_blocks;
use crate::diff::offset_edit::{
    verify_offset_edits, AdvancedDiffOptions, LineEdit, LineRange, MovedBlock, OffsetEdit,
};

fn hunk_edit(
    old_t: &LineTable,
    new_t: &LineTable,
    old_r: (u32, u32),
    new_r: (u32, u32),
    fallback: (u32, u32),
) -> LineEdit {
    let old_s = if old_r.0 < old_r.1 {
        old_t.starts[old_r.0 as usize]
    } else {
        fallback.0
    };
    let old_e = if old_r.0 < old_r.1 {
        old_t.ends[old_r.1 as usize - 1]
    } else {
        old_s
    };
    let new_s = if new_r.0 < new_r.1 {
        new_t.starts[new_r.0 as usize]
    } else {
        fallback.1
    };
    let new_e = if new_r.0 < new_r.1 {
        new_t.ends[new_r.1 as usize - 1]
    } else {
        new_s
    };
    LineEdit {
        old_lines: LineRange {
            start: old_r.0,
            end: old_r.1,
        },
        new_lines: LineRange {
            start: new_r.0,
            end: new_r.1,
        },
        old_bytes: OffsetEdit {
            old_start: old_s,
            old_end: old_e,
            new_start: new_s,
            new_end: new_e,
        },
        inline_edits: Vec::new(),
    }
}

fn run_pair(
    old_text: &str,
    new_text: &str,
    old_del: (u32, u32),
    new_add: (u32, u32),
    opts: AdvancedDiffOptions,
) -> (Vec<MovedBlock>, bool, LineTable, LineTable) {
    let ot = LineTable::from_slice(old_text.as_bytes(), 0);
    let nt = LineTable::from_slice(new_text.as_bytes(), 0);
    let fb = (old_text.len() as u32, new_text.len() as u32);
    let edits = vec![
        hunk_edit(&ot, &nt, old_del, (0, 0), fb),
        hunk_edit(&ot, &nt, (ot.len() as u32, ot.len() as u32), new_add, fb),
    ];
    let (moves, hit) = detect_moved_blocks(old_text, new_text, &ot, &nt, &edits, &opts);
    (moves, hit, ot, nt)
}

#[test]
fn detects_exact_function_move_with_zero_inner_edits() {
    let old_text = "fn helper_calc(val: i32) -> i32 {\n    let doubled = val * 2;\n    let offset = doubled + 10;\n    offset * 3\n}\nfn anchor_keep() -> i32 { 1 }\n";
    let new_text = "fn anchor_keep() -> i32 { 1 }\nfn helper_calc(val: i32) -> i32 {\n    let doubled = val * 2;\n    let offset = doubled + 10;\n    offset * 3\n}\n";
    let (moves, hit, _, _) = run_pair(
        old_text,
        new_text,
        (0, 5),
        (1, 6),
        AdvancedDiffOptions::default(),
    );
    assert!(!hit);
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].old_lines, LineRange { start: 0, end: 5 });
    assert_eq!(moves[0].new_lines, LineRange { start: 1, end: 6 });
    assert_eq!(moves[0].similarity_bps, 10_000);
    assert!(moves[0].inner_edits.is_empty());
}

#[test]
fn detects_moved_function_with_two_line_internal_edit() {
    let old_text = concat!(
        "fn process_records(items: &[i32]) -> i32 {\n    let mut total = 0;\n    for value in items {\n",
        "        let step = value + 1;\n        let scaled = step * 2;\n        total += scaled;\n    }\n",
        "    let bonus = 5;\n    let adjusted = total + bonus;\n    let clamped = adjusted.min(1000);\n    clamped\n}\nfn stable_middle() {}\n",
    );
    let new_text = concat!(
        "fn stable_middle() {}\nfn process_records(items: &[i32]) -> i32 {\n    let mut total = 0;\n    for value in items {\n",
        "        let step = value + 99;\n        let scaled = step * 4;\n        total += scaled;\n    }\n",
        "    let bonus = 5;\n    let adjusted = total + bonus;\n    let clamped = adjusted.min(1000);\n    clamped\n}\n",
    );
    let (moves, hit, ot, nt) = run_pair(
        old_text,
        new_text,
        (0, 12),
        (1, 13),
        AdvancedDiffOptions::default(),
    );
    assert!(!hit);
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].inner_edits.len(), 2);
    let moved_old = &old_text.as_bytes()[ot.starts[0] as usize..ot.ends[11] as usize];
    let moved_new = &new_text.as_bytes()[nt.starts[1] as usize..nt.ends[12] as usize];
    let mut shifted = moves[0].inner_edits.clone();
    for edit in &mut shifted {
        edit.old_start -= ot.starts[0];
        edit.old_end -= ot.starts[0];
        edit.new_start -= nt.starts[1];
        edit.new_end -= nt.starts[1];
    }
    assert!(verify_offset_edits(moved_old, moved_new, &shifted));
}

#[test]
fn detects_reindented_move_into_impl_block() {
    let old_text = "fn compute_score(alpha: u32, beta: u32) -> u32 {\n    let combined = alpha.saturating_add(beta);\n    combined.saturating_mul(10)\n}\nstruct Scorer;\n";
    let new_text = "struct Scorer;\nimpl Scorer {\n    fn compute_score(alpha: u32, beta: u32) -> u32 {\n        let combined = alpha.saturating_add(beta);\n        combined.saturating_mul(10)\n    }\n}\n";
    let (moves, _, _, _) = run_pair(
        old_text,
        new_text,
        (0, 4),
        (2, 6),
        AdvancedDiffOptions::default(),
    );
    assert_eq!(moves.len(), 1);
    assert_eq!(moves[0].similarity_bps, 10_000);
}

#[test]
fn ignores_trivial_two_line_block_and_respects_budget_limit() {
    let (trivial_moves, _, _, _) = run_pair(
        "let a = 1;\nlet b = 2;\nkeep();\n",
        "keep();\nlet a = 1;\nlet b = 2;\n",
        (0, 2),
        (1, 3),
        AdvancedDiffOptions::default(),
    );
    assert!(trivial_moves.is_empty());

    let budget_opts = AdvancedDiffOptions {
        max_budget_ops: 1,
        ..AdvancedDiffOptions::default()
    };
    let (budget_moves, hit_budget, _, _) = run_pair(
        "fn alpha_one() {\n    let value_x = 12345;\n    let value_y = 67890;\n}\nkeep();\n",
        "keep();\nfn alpha_one() {\n    let value_x = 12345;\n    let value_y = 67890;\n}\n",
        (0, 4),
        (1, 5),
        budget_opts,
    );
    assert!(hit_budget);
    assert!(budget_moves.is_empty());
}

#[test]
fn large_edited_moved_function_beats_exact_three_line_boilerplate() {
    let mut old_lines: Vec<String> = (1..96)
        .map(|i| format!("    let stage_{i:02} = seed_val.wrapping_add({i}_u64 * 17);"))
        .collect();
    old_lines.insert(
        0,
        "fn large_pipeline(seed_val: u64) -> Result<u64, &'static str> {".into(),
    );
    let guard = [
        "    let validation_guard = check_invariants(stage_01);",
        "    if validation_guard.is_err() {",
        "        return validation_guard;",
    ];
    old_lines.extend(guard.iter().map(|s| (*s).to_string()));
    old_lines.push("    }".into());
    old_lines.push("fn stable_anchor_barrier() -> u64 { 42 }".into());

    let mut moved_fn = old_lines[..100].to_vec();
    moved_fn[50] = "    let stage_50 = seed_val.wrapping_mul(999_u64);".into();
    let mut new_lines = vec!["fn stable_anchor_barrier() -> u64 { 42 }".to_string()];
    new_lines.extend(moved_fn);
    new_lines.push("fn extra_separator() -> u64 { 7 }".into());
    new_lines.extend(guard.iter().map(|s| (*s).to_string()));

    let (old_text, new_text) = (
        format!("{}\n", old_lines.join("\n")),
        format!("{}\n", new_lines.join("\n")),
    );
    let ot = LineTable::from_slice(old_text.as_bytes(), 0);
    let nt = LineTable::from_slice(new_text.as_bytes(), 0);
    let fb = (old_text.len() as u32, new_text.len() as u32);
    let edits = vec![
        hunk_edit(&ot, &nt, (0, 100), (0, 0), fb),
        hunk_edit(&ot, &nt, (101, 101), (1, 101), fb),
        hunk_edit(&ot, &nt, (101, 101), (102, 105), fb),
    ];
    let (moves, hit) =
        detect_moved_blocks(&old_text, &new_text, &ot, &nt, &edits, &Default::default());
    assert!(!hit && moves.len() == 1);
    assert_eq!(moves[0].old_lines, LineRange { start: 0, end: 100 });
    assert_eq!(moves[0].new_lines, LineRange { start: 1, end: 101 });
    assert_eq!(moves[0].inner_edits.len(), 1);
}

#[test]
fn moved_block_with_two_line_pure_insertion_stays_single_block() {
    let mut body: Vec<String> = (1..=10)
        .map(|i| format!("    let step_{i:02} = base.wrapping_add({i} * 3);"))
        .collect();
    body.insert(0, "fn compute_window(base: i32) -> i32 {".into());
    body.push("}".into());
    let mut inserted = body.clone();
    inserted.insert(6, "    let inserted_x = step_05.saturating_add(11);".into());
    inserted.insert(
        7,
        "    let inserted_y = inserted_x.saturating_mul(13);".into(),
    );
    let old_text = format!("{}\nfn stable_keep() {{}}\n", body.join("\n"));
    let new_text = format!("fn stable_keep() {{}}\n{}\n", inserted.join("\n"));
    let (moves, hit, ot, nt) = run_pair(&old_text, &new_text, (0, 12), (1, 15), Default::default());
    assert!(!hit && moves.len() == 1);
    assert_eq!(moves[0].old_lines, LineRange { start: 0, end: 12 });
    assert_eq!(moves[0].new_lines, LineRange { start: 1, end: 15 });
    assert!(!moves[0].inner_edits.is_empty());
    let moved_old = &old_text.as_bytes()[ot.starts[0] as usize..ot.ends[11] as usize];
    let moved_new = &new_text.as_bytes()[nt.starts[1] as usize..nt.ends[14] as usize];
    let mut shifted = moves[0].inner_edits.clone();
    for edit in &mut shifted {
        (edit.old_start, edit.old_end) =
            (edit.old_start - ot.starts[0], edit.old_end - ot.starts[0]);
        (edit.new_start, edit.new_end) =
            (edit.new_start - nt.starts[1], edit.new_end - nt.starts[1]);
    }
    assert!(verify_offset_edits(moved_old, moved_new, &shifted));
}
