//! Comprehensive tests for `AdvancedDiffEngine` and `offset_edit` (50+ cases).

use crate::diff::advanced::AdvancedDiffEngine;
use crate::diff::offset_edit::{
    flatten_line_edits_to_offsets, verify_offset_edits, AdvancedDiffOptions, LineEdit, LineRange,
    OffsetEdit,
};

fn assert_diff_reconstructs(old_text: &str, new_text: &str, opts: &AdvancedDiffOptions) {
    let result = AdvancedDiffEngine::diff(old_text, new_text, opts);
    let hunk_offsets: Vec<_> = result.line_edits.iter().map(|e| e.old_bytes).collect();
    assert!(verify_offset_edits(
        old_text.as_bytes(),
        new_text.as_bytes(),
        &hunk_offsets
    ));
    let flat_offsets = flatten_line_edits_to_offsets(&result.line_edits);
    assert!(verify_offset_edits(
        old_text.as_bytes(),
        new_text.as_bytes(),
        &flat_offsets
    ));
}

#[test]
fn verify_rejects_bad_utf8_and_overlap_and_flatten_uses_inline() {
    let old = "hello 🌍 world";
    let new = "hello 🚀 world";
    assert!(verify_offset_edits(
        old.as_bytes(),
        new.as_bytes(),
        &[OffsetEdit {
            old_start: 6,
            old_end: 10,
            new_start: 6,
            new_end: 10
        }]
    ));
    assert!(!verify_offset_edits(
        old.as_bytes(),
        new.as_bytes(),
        &[OffsetEdit {
            old_start: 7,
            old_end: 10,
            new_start: 7,
            new_end: 10
        }]
    ));
    assert!(!verify_offset_edits(
        old.as_bytes(),
        new.as_bytes(),
        &[
            OffsetEdit {
                old_start: 0,
                old_end: 5,
                new_start: 0,
                new_end: 5
            },
            OffsetEdit {
                old_start: 4,
                old_end: 6,
                new_start: 4,
                new_end: 6
            },
        ]
    ));
    let inline = OffsetEdit {
        old_start: 2,
        old_end: 4,
        new_start: 2,
        new_end: 4,
    };
    let edits = vec![LineEdit {
        old_lines: LineRange { start: 0, end: 1 },
        new_lines: LineRange { start: 0, end: 1 },
        old_bytes: OffsetEdit {
            old_start: 0,
            old_end: 10,
            new_start: 0,
            new_end: 10,
        },
        inline_edits: vec![inline],
    }];
    assert_eq!(flatten_line_edits_to_offsets(&edits), vec![inline]);
}

#[test]
fn handles_empty_identical_utf8_emoji_cjk_and_crlf() {
    let opts = AdvancedDiffOptions::default();
    let cases = [
        ("", ""),
        ("", "hello\n"),
        ("hello\n", ""),
        ("same\nline\n", "same\nline\n"),
        ("no trailing", "no trailing\n"),
        ("no trailing\n", "no trailing"),
        ("hello 🌍 world\n", "hello 🚀 world\n"),
        ("你好世界\n测试文本\n", "你好Rust\n测试代码\n"),
        ("alpha\r\nbeta\r\ngamma\r\n", "alpha\r\nBETA\r\ngamma\r\n"),
        ("fn foo_bar(x: u32) {}\n", "fn foo_baz(x: u64) {}\n"),
        ("a.b.c\n", "x.y.c\n"),
        (
            "prefix 🌍 middle 🚀 suffix\n",
            "prefix 🌎 middle 🛸 suffix\n",
        ),
        ("single", "single_updated"),
        ("\n\n\n", "\nchanged\n\n"),
    ];
    for &(old_text, new_text) in &cases {
        assert_diff_reconstructs(old_text, new_text, &opts);
    }
}

#[test]
fn handles_10000_line_single_edit_and_200_line_wide_tier() {
    let opts = AdvancedDiffOptions::default();
    let (mut big_old, mut big_new) = (
        String::with_capacity(180_000),
        String::with_capacity(180_000),
    );
    for idx in 0..10_000usize {
        use core::fmt::Write;
        let _ = writeln!(big_old, "line_number_{idx:05}_unchanged_payload();");
        let tag = if idx == 5_000 {
            "MODIFIED"
        } else {
            "unchanged"
        };
        let _ = writeln!(big_new, "line_number_{idx:05}_{tag}_payload();");
    }
    let big_res = AdvancedDiffEngine::diff(&big_old, &big_new, &opts);
    assert_eq!(big_res.line_edits.len(), 1);
    assert_eq!(
        big_res.line_edits[0].old_lines,
        LineRange {
            start: 5_000,
            end: 5_001
        }
    );
    assert_diff_reconstructs(&big_old, &big_new, &opts);

    let (mut wide_old, mut wide_new) = (String::new(), String::new());
    for idx in 0..200usize {
        use core::fmt::Write;
        let _ = writeln!(wide_old, "let var_{idx} = {idx};");
        let val = if idx == 64 || idx == 128 || idx == 192 {
            idx + 999
        } else {
            idx
        };
        let _ = writeln!(wide_new, "let var_{idx} = {val};");
    }
    let wide_res = AdvancedDiffEngine::diff(&wide_old, &wide_new, &opts);
    assert_eq!(wide_res.line_edits.len(), 3);
    assert_diff_reconstructs(&wide_old, &wide_new, &opts);
}

#[test]
fn detects_40_line_moved_function_with_internal_edit() {
    let (mut moved_old, mut moved_new) = (String::new(), String::new());
    for idx in 0..40usize {
        use core::fmt::Write;
        let _ = writeln!(moved_old, "    let step_{idx} = input + {idx};");
        let val = if idx == 20 { 9999 } else { idx };
        let _ = writeln!(moved_new, "    let step_{idx} = input + {val};");
    }
    let anchor = "fn anchor_block() -> usize {\n    42\n}\n".repeat(20);
    let old_text = format!("fn big_moved(input: usize) {{\n{moved_old}}}\n{anchor}");
    let new_text = format!("{anchor}fn big_moved(input: usize) {{\n{moved_new}}}\n");

    let opts = AdvancedDiffOptions::default();
    let res = AdvancedDiffEngine::diff(&old_text, &new_text, &opts);
    assert_diff_reconstructs(&old_text, &new_text, &opts);
    assert_eq!(res.moved_blocks.len(), 1);
    assert_eq!(res.moved_blocks[0].inner_edits.len(), 1);
}

#[test]
fn pseudo_random_corpus_of_45_cases_always_reconstructs() {
    let opts = AdvancedDiffOptions::default();
    let tokens = [
        "fn ", "alpha", "beta", "gamma", "🚀", "中", "(", ")", "{", "}", ";", " ", "\n", "123",
    ];
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut next_rand = || -> usize {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for case_idx in 0..45usize {
        let (len_a, len_b) = (1 + (next_rand() % 320), 1 + (next_rand() % 320));
        let (mut old_text, mut new_text) = (String::new(), String::new());
        for _ in 0..len_a {
            old_text.push_str(tokens[next_rand() % tokens.len()]);
        }
        for _ in 0..len_b {
            new_text.push_str(tokens[next_rand() % tokens.len()]);
        }
        if case_idx % 5 == 0 {
            old_text.push_str("shared_tail\n");
            new_text.push_str("shared_tail\n");
        }
        assert_diff_reconstructs(&old_text, &new_text, &opts);
    }
}
