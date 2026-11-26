//! Module: fg-algorithms::diff::offset_edit — Byte-Offset Edit Contract & Verification
//! File Path: crates/fg-algorithms/src/diff/offset_edit.rs
//! Architecture Role: Defines the zero-ambiguity byte-offset edit schema and exact
//!   reconstruction verifier `verify_offset_edits`.

use serde::{Deserialize, Serialize};

/// Byte-range replacement mapping `[old_start..old_end)` in `old` to `[new_start..new_end)` in `new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffsetEdit {
    /// Inclusive start byte offset in the old buffer.
    pub old_start: u32,
    /// Exclusive end byte offset in the old buffer.
    pub old_end: u32,
    /// Inclusive start byte offset in the new buffer.
    pub new_start: u32,
    /// Exclusive end byte offset in the new buffer.
    pub new_end: u32,
}

/// 0-based half-open line range `[start..end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    /// Inclusive start line index.
    pub start: u32,
    /// Exclusive end line index.
    pub end: u32,
}

/// Line-level diff hunk paired with its full byte span and optional intra-line sub-edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineEdit {
    /// Affected line range in the old buffer.
    pub old_lines: LineRange,
    /// Affected line range in the new buffer.
    pub new_lines: LineRange,
    /// Full hunk byte span mapping old bytes to new bytes.
    pub old_bytes: OffsetEdit,
    /// Fine-grained token/char sub-edits inside `old_bytes`, if computed.
    pub inline_edits: Vec<OffsetEdit>,
}

/// Detected intra-file moved code block with similarity score and internal edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedBlock {
    /// Source line range in the old buffer.
    pub old_lines: LineRange,
    /// Destination line range in the new buffer.
    pub new_lines: LineRange,
    /// Similarity in basis points (`0..=10_000`).
    pub similarity_bps: u16,
    /// Byte edits transforming the moved old block into the destination new block.
    pub inner_edits: Vec<OffsetEdit>,
}

/// Configuration for `AdvancedDiffEngine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancedDiffOptions {
    /// Whether to compute intra-line token/word sub-edits for modified hunks.
    pub compute_inline_edits: bool,
    /// Whether to detect intra-file moved blocks across deleted/added hunks.
    pub detect_moves: bool,
    /// Minimum number of lines required to qualify as a moved block.
    pub min_move_lines: usize,
    /// Minimum similarity threshold in basis points (`0..=10_000`) for moved blocks.
    pub min_move_similarity_bps: u16,
    /// Maximum operation budget for inline sub-diff and move detection before graceful fallback.
    pub max_budget_ops: usize,
}

impl Default for AdvancedDiffOptions {
    fn default() -> Self {
        Self {
            compute_inline_edits: true,
            detect_moves: true,
            min_move_lines: 3,
            min_move_similarity_bps: 8000,
            max_budget_ops: 50_000,
        }
    }
}

/// Output of `AdvancedDiffEngine::diff`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancedDiffResult {
    /// Ordered line-level hunks with byte spans and optional inline edits.
    pub line_edits: Vec<LineEdit>,
    /// Detected moved code blocks across old and new buffers.
    pub moved_blocks: Vec<MovedBlock>,
    /// `true` if any stage hit `max_budget_ops` and fell back cleanly.
    pub hit_budget_limit: bool,
}

/// Applies `edits` to `old` using replacement slices from `new`, returning `None` if any range
/// is out of bounds, inverted, or non-monotonic.
pub fn apply_offset_edits(old: &[u8], new: &[u8], edits: &[OffsetEdit]) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(new.len());
    let mut old_cursor = 0usize;
    let mut new_cursor = 0usize;

    for edit in edits {
        let old_start = edit.old_start as usize;
        let old_end = edit.old_end as usize;
        let new_start = edit.new_start as usize;
        let new_end = edit.new_end as usize;
        if old_start < old_cursor
            || old_start > old_end
            || old_end > old.len()
            || new_start < new_cursor
            || new_start > new_end
            || new_end > new.len()
            || new_start - new_cursor != old_start - old_cursor
        {
            return None;
        }
        output.extend_from_slice(&old[old_cursor..old_start]);
        output.extend_from_slice(&new[new_start..new_end]);
        old_cursor = old_end;
        new_cursor = new_end;
    }

    output.extend_from_slice(&old[old_cursor..]);
    Some(output)
}

/// Verifies that `edits` are monotonic, non-overlapping, lie on UTF-8 char boundaries when inputs
/// are valid UTF-8, and reconstruct `new` from `old` byte-for-byte.
pub fn verify_offset_edits(old: &[u8], new: &[u8], edits: &[OffsetEdit]) -> bool {
    if let (Ok(old_str), Ok(new_str)) = (core::str::from_utf8(old), core::str::from_utf8(new)) {
        for edit in edits {
            let valid = old_str.is_char_boundary(edit.old_start as usize)
                && old_str.is_char_boundary(edit.old_end as usize)
                && new_str.is_char_boundary(edit.new_start as usize)
                && new_str.is_char_boundary(edit.new_end as usize);
            if !valid {
                return false;
            }
        }
    }
    apply_offset_edits(old, new, edits).is_some_and(|rebuilt| rebuilt.as_slice() == new)
}

/// Flattens `LineEdit`s into contiguous `OffsetEdit`s, preferring `inline_edits` when present.
pub fn flatten_line_edits_to_offsets(edits: &[LineEdit]) -> Vec<OffsetEdit> {
    let cap: usize = edits.iter().map(|e| e.inline_edits.len().max(1)).sum();
    let mut flattened = Vec::with_capacity(cap);
    for edit in edits {
        if edit.inline_edits.is_empty() {
            flattened.push(edit.old_bytes);
        } else {
            flattened.extend_from_slice(&edit.inline_edits);
        }
    }
    flattened
}
