//! Module: fg-algorithms — Tree & Text Difference Facade
//! File Path: crates/fg-algorithms/src/diff/mod.rs
//! Architecture Role: Re-exports the three stages of a text comparison and the whole-tree diff, so a
//!   caller renders a patch without knowing the pipeline's shape.
//! Dependencies & Triggers: Used by every caller that renders or counts a text patch.
//! Responsibilities: Keep the public surface of `patch`, `compact`, `xdiff`, `xdiff_prepare`,
//!   `rename`, and `tree_diff` in one place.
//! Exit Semantics & Design Rationale: The stages are exported individually as well as through
//!   `PatchGenerator`, because a caller comparing against `git diff` sometimes needs the changed flags
//!   before they become hunks — a stat summary, for instance, counts them without rendering.

pub mod advanced;
#[cfg(test)]
mod advanced_tests;
pub mod bit_parallel;
pub mod bit_parallel_wide;
#[cfg(test)]
mod bit_parallel_wide_tests;
pub mod compact;
pub mod eloc_5d;
mod eloc_5d_lang;
pub mod engine;
pub mod inline_diff;
pub mod line_table;
pub mod moved_blocks;
#[cfg(test)]
mod moved_blocks_tests;
pub mod offset_edit;
pub mod patch;
pub mod rename;
pub mod stat_layout;
pub mod tree_diff;
#[cfg(feature = "wasm")]
pub mod wasm_api;
pub mod xdiff;
pub mod xdiff_prepare;

pub use advanced::AdvancedDiffEngine;
pub use bit_parallel::{
    bit_parallel_diff, bit_parallel_diff_with_state, BitParallelDiffState, BIT_PARALLEL_MAX_LINES,
};
pub use bit_parallel_wide::{
    bit_parallel_wide_diff, bit_parallel_wide_diff_with_state, BitParallelWideState,
    BIT_PARALLEL_WIDE_MAX_LINES,
};
pub use compact::{Compaction, Side};
pub use eloc_5d::{
    classify_line, evaluate_diff_5d_eloc, evaluate_file_5d_eloc, Diff5dElocDelta,
    File5dElocMetrics, FloatPrecisionExt, LineSemanticKind,
};
pub use engine::{compute_xdiff_change_flags, DiffAlgorithm, DiffEngine};
pub use inline_diff::{compute_inline_edits, tokenize_utf8_spans};
pub use line_table::{common_line_edges, fx_hash_bytes, LineTable};
pub use moved_blocks::detect_moved_blocks;
pub use offset_edit::{
    apply_offset_edits, flatten_line_edits_to_offsets, verify_offset_edits, AdvancedDiffOptions,
    AdvancedDiffResult, LineEdit, LineRange, MovedBlock, OffsetEdit,
};
pub use patch::{
    split_lines, text_ends_with_newline, PatchGenerator, PatchHunk, PatchHunkRef, PatchLine,
    PatchLineRef, UnifiedPatch, UnifiedPatchRef, DEFAULT_HUNK_CONTEXT,
};
pub use rename::{
    detect_renames, BlobRef, RenameHit, DEFAULT_RENAME_SCORE, MAX_SCORE as MAX_RENAME_SCORE,
};
pub use stat_layout::{
    decimal_width, pprint_rename, scale_linear, shared_suffix_len, stat_graph, truncate_stat_name,
    StatLayout,
};
pub use tree_diff::{ChangeKind, DiffEntry, TreeDiff, TreeDiffState};
