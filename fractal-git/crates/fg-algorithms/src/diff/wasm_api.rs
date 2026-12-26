//! Module: fg-algorithms::diff::wasm_api — Zero-Dependency WASM Export Facade
//! File Path: crates/fg-algorithms/src/diff/wasm_api.rs
//! Architecture Role: Exposes linear-memory packed `[old_start, old_end, new_start, new_end]`
//!   byte-offset streams and compact JSON output for WASM targets without extra crate deps.

use core::fmt::Write;

use crate::diff::advanced::AdvancedDiffEngine;
use crate::diff::offset_edit::{
    flatten_line_edits_to_offsets, AdvancedDiffOptions, AdvancedDiffResult,
};

/// Computes flattened byte-offset edits and packs each `[old_start, old_end, new_start, new_end]`
/// quadruple sequentially into a flat `Vec<u32>` for zero-overhead WASM linear-memory transfer.
pub fn diff_packed_offsets(old_text: &str, new_text: &str) -> Vec<u32> {
    let result = AdvancedDiffEngine::diff(old_text, new_text, &AdvancedDiffOptions::default());
    let flat = flatten_line_edits_to_offsets(&result.line_edits);
    let mut packed = Vec::with_capacity(flat.len() * 4);
    for edit in flat {
        packed.push(edit.old_start);
        packed.push(edit.old_end);
        packed.push(edit.new_start);
        packed.push(edit.new_end);
    }
    packed
}

/// Computes `AdvancedDiffEngine::diff` and serializes the result to JSON without `serde_json`.
pub fn diff_to_json(old_text: &str, new_text: &str) -> String {
    let result = AdvancedDiffEngine::diff(old_text, new_text, &AdvancedDiffOptions::default());
    serialize_result_json(&result)
}

fn serialize_result_json(result: &AdvancedDiffResult) -> String {
    let capacity = 64 + result.line_edits.len() * 96 + result.moved_blocks.len() * 96;
    let mut out = String::with_capacity(capacity);
    out.push_str("{\"line_edits\":[");

    for (idx, edit) in result.line_edits.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"old_lines\":[{},{}],\"new_lines\":[{},{}],\"old_bytes\":[{},{},{},{}],\"inline_edits\":[",
            edit.old_lines.start,
            edit.old_lines.end,
            edit.new_lines.start,
            edit.new_lines.end,
            edit.old_bytes.old_start,
            edit.old_bytes.old_end,
            edit.old_bytes.new_start,
            edit.old_bytes.new_end,
        );
        for (sub_idx, sub) in edit.inline_edits.iter().enumerate() {
            if sub_idx > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "[{},{},{},{}]",
                sub.old_start, sub.old_end, sub.new_start, sub.new_end
            );
        }
        out.push_str("]}");
    }

    out.push_str("],\"moved_blocks\":[");
    for (idx, block) in result.moved_blocks.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"old_lines\":[{},{}],\"new_lines\":[{},{}],\"similarity_bps\":{},\"inner_edits\":[",
            block.old_lines.start,
            block.old_lines.end,
            block.new_lines.start,
            block.new_lines.end,
            block.similarity_bps,
        );
        for (sub_idx, sub) in block.inner_edits.iter().enumerate() {
            if sub_idx > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "[{},{},{},{}]",
                sub.old_start, sub.old_end, sub.new_start, sub.new_end
            );
        }
        out.push_str("]}");
    }

    let _ = write!(out, "],\"hit_budget_limit\":{}}}", result.hit_budget_limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_api_packs_offsets_and_emits_valid_json() {
        let old = "fn test() {\n    let x = 1;\n}\n";
        let new = "fn test() {\n    let x = 2;\n}\n";
        let packed = diff_packed_offsets(old, new);
        assert_eq!(packed.len(), 4);
        let json = diff_to_json(old, new);
        assert!(json.starts_with("{\"line_edits\":["));
        assert!(json.contains("\"hit_budget_limit\":false"));
    }
}
