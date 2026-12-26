//! Module: fg-algorithms — Semantic Block & Import Set Union Three-Way Merge
//! File Path: crates/fg-algorithms/src/merge/block_merge.rs
//! Architecture Role: AST-adjacent semantic block-level three-way merge operator, reconciling
//!   independent, non-overlapping code block modifications and automatically deduplicating
//!   concurrent header import/use statements across parallel SubAgent branches.
//! Dependencies & Triggers: Dispatched by Taxis merge, rebase, and cherry-pick when line-level
//!   text merge encounters false or adjacent conflicts on the same file.
//! Responsibilities: Detect and unite header import declarations, isolate top-level declaration
//!   blocks (functions, structs, traits), reconcile disjoint block mutations, and localize conflict
//!   markers strictly to truly conflicting blocks.
//! Exit Semantics & Design Rationale:
//!   - Returns `BlockMergeResult` containing `is_clean: bool`, conflict counts, and merged bytes.
//!   - Concurrent independent additions to the import block merge via set-union deduplication.
//!   - Non-overlapping edits to distinct top-level functions or types merge with 100% commutativity.
//!   - When blocks conflict internally, conflict delimiters are localized to that single block
//!     instead of failing the entire file.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-ALG-001`: Algorithmic three-way tree and block equivalence guard
//! - `FGT-PRF-001`: Pure algorithmic computation with minimal allocation

use std::collections::{BTreeMap, BTreeSet};

use super::text_merge::{TextMergeResult, TextThreeWayMerge};

/// Result of a semantic block-level 3-way merge operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockMergeResult {
    /// True if all differences were resolved cleanly without conflicts.
    pub is_clean: bool,
    /// Number of conflict chunks encountered.
    pub conflict_count: usize,
    /// Number of distinct semantic blocks reconciled.
    pub resolved_blocks_count: usize,
    /// Number of concurrent import statements deduplicated.
    pub deduplicated_imports_count: usize,
    /// Merged payload bytes.
    pub content: Vec<u8>,
}

/// Semantic block-level three-way merge operator.
pub struct BlockThreeWayMerge;

impl BlockThreeWayMerge {
    /// Performs three-way merge with semantic import set-union and top-level block decomposition.
    pub fn merge(
        base: &[u8],
        ours: &[u8],
        theirs: &[u8],
        ours_label: &str,
        theirs_label: &str,
    ) -> BlockMergeResult {
        // Fast paths: identical buffers
        if ours == theirs {
            return BlockMergeResult {
                is_clean: true,
                conflict_count: 0,
                resolved_blocks_count: 0,
                deduplicated_imports_count: 0,
                content: ours.to_vec(),
            };
        }
        if ours == base {
            return BlockMergeResult {
                is_clean: true,
                conflict_count: 0,
                resolved_blocks_count: 0,
                deduplicated_imports_count: 0,
                content: theirs.to_vec(),
            };
        }
        if theirs == base {
            return BlockMergeResult {
                is_clean: true,
                conflict_count: 0,
                resolved_blocks_count: 0,
                deduplicated_imports_count: 0,
                content: ours.to_vec(),
            };
        }

        // Try standard line-level merge first
        let line_merge = TextThreeWayMerge::merge(base, ours, theirs, ours_label, theirs_label);
        if line_merge.is_clean {
            return BlockMergeResult {
                is_clean: true,
                conflict_count: 0,
                resolved_blocks_count: 0,
                deduplicated_imports_count: 0,
                content: line_merge.content,
            };
        }

        // Check UTF-8 validity before semantic decomposition
        let (base_str, ours_str, theirs_str) = match (
            std::str::from_utf8(base),
            std::str::from_utf8(ours),
            std::str::from_utf8(theirs),
        ) {
            (Ok(b), Ok(o), Ok(t)) => (b, o, t),
            _ => {
                return BlockMergeResult {
                    is_clean: false,
                    conflict_count: line_merge.conflict_count,
                    resolved_blocks_count: 0,
                    deduplicated_imports_count: 0,
                    content: line_merge.content,
                };
            }
        };

        Self::merge_utf8(
            base_str,
            ours_str,
            theirs_str,
            ours_label,
            theirs_label,
            line_merge,
        )
    }

    /// Reconciles UTF-8 source files using import set union and top-level block decomposition.
    fn merge_utf8(
        base: &str,
        ours: &str,
        theirs: &str,
        ours_label: &str,
        theirs_label: &str,
        fallback: TextMergeResult,
    ) -> BlockMergeResult {
        let (base_header, base_imports, base_body) = Self::split_imports_and_body(base);
        let (ours_header, ours_imports, ours_body) = Self::split_imports_and_body(ours);
        let (theirs_header, theirs_imports, theirs_body) = Self::split_imports_and_body(theirs);

        // If neither branch touched imports, fallback to body block merge directly
        if ours_imports.is_empty() && theirs_imports.is_empty() && base_imports.is_empty() {
            return Self::merge_body_blocks_or_fallback(
                base,
                ours,
                theirs,
                ours_label,
                theirs_label,
                &fallback,
            )
            .unwrap_or_else(|| Self::from_text_fallback(fallback));
        }

        // 0. Reconcile module header via 3-way fast-path / text merge; fallback cleanly on conflict
        let Some(merged_header) = Self::reconcile_header(
            (&base_header, &ours_header, &theirs_header),
            (ours_label, theirs_label),
        ) else {
            return Self::from_text_fallback(fallback);
        };

        // 1. Reconcile header imports via 3-way Set Union
        let (merged_imports, dedupe_count) =
            Self::reconcile_imports(&base_imports, &ours_imports, &theirs_imports);

        // 2. Reconcile remaining body without cloning `fallback.content`
        let Some(body_merge) = Self::merge_body_blocks_or_fallback(
            &base_body,
            &ours_body,
            &theirs_body,
            ours_label,
            theirs_label,
            &fallback,
        ) else {
            return Self::from_text_fallback(fallback);
        };

        // If body merge still has conflicts and didn't improve, fallback
        if !body_merge.is_clean && body_merge.conflict_count >= fallback.conflict_count {
            return Self::from_text_fallback(fallback);
        }

        // 3. Assemble unified document
        let mut result_buf = Vec::new();
        if !merged_header.is_empty() {
            result_buf.extend_from_slice(&merged_header);
            if !merged_header.ends_with(b"\n") {
                result_buf.push(b'\n');
            }
        }

        for import_line in &merged_imports {
            result_buf.extend_from_slice(import_line.as_bytes());
            result_buf.push(b'\n');
        }

        if !merged_imports.is_empty() && !body_merge.content.is_empty() {
            result_buf.push(b'\n');
        }

        result_buf.extend_from_slice(&body_merge.content);

        BlockMergeResult {
            is_clean: body_merge.is_clean,
            conflict_count: body_merge.conflict_count,
            resolved_blocks_count: body_merge.resolved_blocks_count + 1,
            deduplicated_imports_count: dedupe_count,
            content: result_buf,
        }
    }

    fn reconcile_header(headers: (&str, &str, &str), labels: (&str, &str)) -> Option<Vec<u8>> {
        let (base_header, ours_header, theirs_header) = headers;
        if ours_header == theirs_header {
            return Some(ours_header.as_bytes().to_vec());
        }
        if ours_header == base_header {
            return Some(theirs_header.as_bytes().to_vec());
        }
        if theirs_header == base_header {
            return Some(ours_header.as_bytes().to_vec());
        }
        let (ours_label, theirs_label) = labels;
        let header_merge = TextThreeWayMerge::merge(
            base_header.as_bytes(),
            ours_header.as_bytes(),
            theirs_header.as_bytes(),
            ours_label,
            theirs_label,
        );
        if header_merge.is_clean {
            Some(header_merge.content)
        } else {
            None
        }
    }

    fn from_text_fallback(fallback: TextMergeResult) -> BlockMergeResult {
        BlockMergeResult {
            is_clean: fallback.is_clean,
            conflict_count: fallback.conflict_count,
            resolved_blocks_count: 0,
            deduplicated_imports_count: 0,
            content: fallback.content,
        }
    }

    /// Splits a source file into (module_doc/header, import_lines, remaining_body).
    fn split_imports_and_body(text: &str) -> (String, Vec<String>, String) {
        let mut header_lines = Vec::new();
        let mut import_lines: Vec<&str> = Vec::new();
        let mut body_lines = Vec::new();
        let mut in_imports = false;
        let mut imports_finished = false;

        for line in text.lines() {
            let trimmed = line.trim();

            if !imports_finished && Self::is_import_line(trimmed) {
                in_imports = true;
                import_lines.push(line);
                continue;
            }

            if in_imports {
                if trimmed.is_empty() {
                    // Blank lines within import section allowed
                    continue;
                }
                // First non-import, non-blank line marks the start of the body
                imports_finished = true;
                body_lines.push(line);
            } else if !imports_finished
                && (trimmed.starts_with("//!") || trimmed.starts_with("/*") || trimmed.is_empty())
            {
                header_lines.push(line);
            } else {
                imports_finished = true;
                body_lines.push(line);
            }
        }

        let header = header_lines.join("\n");
        let body = body_lines.join("\n");
        let imports = import_lines.into_iter().map(str::to_owned).collect();
        (header, imports, body)
    }

    /// Detects whether a line represents an import/use statement in Rust, TS, Python, Go.
    fn is_import_line(line: &str) -> bool {
        line.starts_with("use ")
            || line.starts_with("pub use ")
            || line.starts_with("import ")
            || line.starts_with("export * from ")
            || (line.starts_with("from ") && line.contains(" import "))
            || line.starts_with("extern crate ")
    }

    /// Reconciles three sets of import declarations:
    /// Merged = Base ∩ (Ours ∪ Theirs) ∪ (Ours \ Base) ∪ (Theirs \ Base)
    fn reconcile_imports(
        base: &[String],
        ours: &[String],
        theirs: &[String],
    ) -> (Vec<String>, usize) {
        let base_set: BTreeSet<String> = base.iter().cloned().collect();
        let ours_set: BTreeSet<String> = ours.iter().cloned().collect();
        let theirs_set: BTreeSet<String> = theirs.iter().cloned().collect();

        let mut merged = BTreeSet::new();

        // 1. Keep base imports that were NOT removed by either branch
        for imp in &base_set {
            if ours_set.contains(imp) && theirs_set.contains(imp) {
                merged.insert(imp.clone());
            }
        }

        // 2. Add imports newly introduced by ours
        for imp in &ours_set {
            if !base_set.contains(imp) {
                merged.insert(imp.clone());
            }
        }

        // 3. Add imports newly introduced by theirs
        for imp in &theirs_set {
            if !base_set.contains(imp) {
                merged.insert(imp.clone());
            }
        }

        let original_total = ours.len() + theirs.len();
        let dedupe_count = original_total.saturating_sub(merged.len());
        (merged.into_iter().collect(), dedupe_count)
    }

    /// Decomposes the body into top-level semantic declaration blocks and merges disjoint blocks.
    /// Returns `None` when block-level decomposition does not improve over `fallback`.
    fn merge_body_blocks_or_fallback(
        base: &str,
        ours: &str,
        theirs: &str,
        ours_label: &str,
        theirs_label: &str,
        fallback: &TextMergeResult,
    ) -> Option<BlockMergeResult> {
        let base_blocks = Self::extract_top_level_blocks(base);
        let ours_blocks = Self::extract_top_level_blocks(ours);
        let theirs_blocks = Self::extract_top_level_blocks(theirs);

        if base_blocks.len() <= 1 && ours_blocks.len() <= 1 && theirs_blocks.len() <= 1 {
            let text_merge_result = TextThreeWayMerge::merge(
                base.as_bytes(),
                ours.as_bytes(),
                theirs.as_bytes(),
                ours_label,
                theirs_label,
            );
            return Some(BlockMergeResult {
                is_clean: text_merge_result.is_clean,
                conflict_count: text_merge_result.conflict_count,
                resolved_blocks_count: 0,
                deduplicated_imports_count: 0,
                content: text_merge_result.content,
            });
        }

        let all_block_keys: BTreeSet<&str> = base_blocks
            .keys()
            .chain(ours_blocks.keys())
            .chain(theirs_blocks.keys())
            .map(String::as_str)
            .collect();

        let mut merged_blocks = Vec::with_capacity(all_block_keys.len());
        let mut conflict_count = 0usize;
        let mut resolved_count = 0usize;

        for key in all_block_keys {
            let b_val = base_blocks.get(key).map(String::as_str);
            let o_val = ours_blocks.get(key).map(String::as_str);
            let t_val = theirs_blocks.get(key).map(String::as_str);

            let (block_opt, block_conflicts, block_resolved) =
                Self::reconcile_single_block(b_val, o_val, t_val, ours_label, theirs_label);
            conflict_count += block_conflicts;
            resolved_count += block_resolved;
            if let Some(rendered) = block_opt {
                merged_blocks.push(rendered);
            }
        }

        if conflict_count >= fallback.conflict_count && !fallback.is_clean {
            return None;
        }

        Some(BlockMergeResult {
            is_clean: conflict_count == 0,
            conflict_count,
            resolved_blocks_count: resolved_count,
            deduplicated_imports_count: 0,
            content: merged_blocks.join("\n\n").into_bytes(),
        })
    }

    /// Reconciles one declaration block across `(base, ours, theirs)`, returning `(rendered_block, conflicts, resolved)`.
    fn reconcile_single_block(
        b_val: Option<&str>,
        o_val: Option<&str>,
        t_val: Option<&str>,
        ours_label: &str,
        theirs_label: &str,
    ) -> (Option<String>, usize, usize) {
        match (b_val, o_val, t_val) {
            (_, Some(o), Some(t)) if o == t => (Some(o.to_string()), 0, 1),
            (Some(b), Some(o), Some(t)) if o == b => (Some(t.to_string()), 0, 1),
            (Some(b), Some(o), Some(t)) if t == b => (Some(o.to_string()), 0, 1),
            (None, Some(o), None) => (Some(o.to_string()), 0, 1),
            (None, None, Some(t)) => (Some(t.to_string()), 0, 1),
            (Some(b), None, Some(t)) if t == b => (None, 0, 1),
            (Some(b), Some(o), None) if o == b => (None, 0, 1),
            (b_opt, Some(o), Some(t)) => {
                let block_res = TextThreeWayMerge::merge(
                    b_opt.unwrap_or("").as_bytes(),
                    o.as_bytes(),
                    t.as_bytes(),
                    ours_label,
                    theirs_label,
                );
                let (conflicts, resolved) = if block_res.is_clean {
                    (0, 1)
                } else {
                    (block_res.conflict_count, 0)
                };
                (
                    Some(String::from_utf8_lossy(&block_res.content).into_owned()),
                    conflicts,
                    resolved,
                )
            }
            (Some(b), o_opt, t_opt) => {
                let block_res = TextThreeWayMerge::merge(
                    b.as_bytes(),
                    o_opt.unwrap_or("").as_bytes(),
                    t_opt.unwrap_or("").as_bytes(),
                    ours_label,
                    theirs_label,
                );
                let conflicts = if block_res.is_clean {
                    0
                } else {
                    block_res.conflict_count
                };
                (
                    Some(String::from_utf8_lossy(&block_res.content).into_owned()),
                    conflicts,
                    0,
                )
            }
            (None, None, None) => (None, 0, 0),
        }
    }

    /// Extracts top-level declaration blocks keyed by their canonical signature line.
    fn extract_top_level_blocks(text: &str) -> BTreeMap<String, String> {
        let mut blocks = BTreeMap::new();
        let mut current_key = String::new();
        let mut current_lines = Vec::new();

        for line in text.lines() {
            if Self::is_top_level_block_start(line) {
                if !current_key.is_empty() {
                    blocks.insert(current_key.clone(), current_lines.join("\n"));
                    current_lines.clear();
                }
                current_key = Self::canonical_block_key(line);
            }

            if current_key.is_empty() {
                // Preamble before any top-level block
                current_key.push_str("__preamble__");
            }
            current_lines.push(line);
        }

        if !current_key.is_empty() && !current_lines.is_empty() {
            blocks.insert(current_key, current_lines.join("\n"));
        }

        blocks
    }

    /// Checks if a line starts a top-level code block at indentation 0.
    fn is_top_level_block_start(line: &str) -> bool {
        if line.starts_with(' ') || line.starts_with('\t') {
            return false;
        }
        let trimmed = line.trim_start();
        trimmed.starts_with("pub fn ")
            || trimmed.starts_with("fn ")
            || trimmed.starts_with("pub struct ")
            || trimmed.starts_with("struct ")
            || trimmed.starts_with("pub enum ")
            || trimmed.starts_with("enum ")
            || trimmed.starts_with("pub trait ")
            || trimmed.starts_with("trait ")
            || trimmed.starts_with("impl ")
            || trimmed.starts_with("pub type ")
            || trimmed.starts_with("type ")
            || trimmed.starts_with("export function ")
            || trimmed.starts_with("function ")
            || trimmed.starts_with("export class ")
            || trimmed.starts_with("class ")
            || trimmed.starts_with("export interface ")
            || trimmed.starts_with("interface ")
            || trimmed.starts_with("def ")
    }

    /// Normalizes a block signature into a stable dictionary key.
    fn canonical_block_key(line: &str) -> String {
        let clean = line.trim();
        // Truncate at opening brace or colon if present
        if let Some(pos) = clean.find('{') {
            clean[..pos].trim().to_string()
        } else if let Some(pos) = clean.find(':') {
            clean[..pos].trim().to_string()
        } else {
            clean.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_merge_preserves_ours_and_theirs_header_edits_with_concurrent_imports() {
        let base = "//! Module header v1\nuse std::io;\n\nfn main() {}\n";
        let ours = "//! Module header v2 (ours)\nuse std::io;\nuse std::fs;\n\nfn main() {}\n";
        let theirs = "//! Module header v1\nuse std::io;\nuse std::path::Path;\n\nfn main() {}\n";

        let merged_ours = BlockThreeWayMerge::merge(
            base.as_bytes(),
            ours.as_bytes(),
            theirs.as_bytes(),
            "O",
            "T",
        );
        assert!(merged_ours.is_clean, "ours header edit must merge cleanly");
        let text_ours = std::str::from_utf8(&merged_ours.content).expect("utf8");
        assert!(
            text_ours.contains("//! Module header v2 (ours)"),
            "{text_ours}"
        );
        assert!(text_ours.contains("use std::fs;"), "{text_ours}");
        assert!(text_ours.contains("use std::path::Path;"), "{text_ours}");

        // Symmetric: theirs edits the header while ours adds an import.
        let merged_theirs = BlockThreeWayMerge::merge(
            base.as_bytes(),
            theirs.as_bytes(),
            ours.as_bytes(),
            "O",
            "T",
        );
        assert!(
            merged_theirs.is_clean,
            "theirs header edit must merge cleanly"
        );
        let text_theirs = std::str::from_utf8(&merged_theirs.content).expect("utf8");
        assert!(
            text_theirs.contains("//! Module header v2 (ours)"),
            "{text_theirs}"
        );
        assert!(text_theirs.contains("use std::fs;"), "{text_theirs}");
        assert!(
            text_theirs.contains("use std::path::Path;"),
            "{text_theirs}"
        );

        // Conflicting header edits must fall back cleanly instead of silently dropping edits.
        let theirs_conflict =
            "//! Module header v3 (theirs)\nuse std::io;\nuse std::path::Path;\n\nfn main() {}\n";
        let merged_conflict = BlockThreeWayMerge::merge(
            base.as_bytes(),
            ours.as_bytes(),
            theirs_conflict.as_bytes(),
            "O",
            "T",
        );
        assert!(
            !merged_conflict.is_clean,
            "conflicting header edits must not merge cleanly"
        );
        assert!(merged_conflict.conflict_count >= 1);
    }
}
