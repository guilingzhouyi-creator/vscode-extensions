//! Module: fg-algorithms::diff::engine — Multi-Modal Adaptive Diff Engine
//! File Path: crates/fg-algorithms/src/diff/engine.rs
//! Architecture Role: Coordinates tiered diff algorithms (64-bit Bit-Parallel, Imara Histogram,
//!   and Git xdiff Myers) based on input size, language characteristics, and explicit user flags.
//! Dependencies & Triggers: Consumed by PatchGenerator, TextThreeWayMerge, BlameEngine, taxis diff,
//!   and CLI porcelain.
//! Responsibilities: Selects optimal diff algorithm, executes alignment + compaction without redundant
//!   `split_lines` passes, and returns uniform `(old_changed, new_changed)` vectors or `UnifiedPatchRef`.
//! Exit Semantics & Design Rationale:
//!   - Adaptive routing: `<= 64` lines defaults to register-level bit-parallel Myers.
//!   - General files default to Imara Histogram diff, avoiding pathological `O(ND)` Myers behavior.
//!   - `compute_xdiff_change_flags` centralizes the `prepare -> mark_changed -> Compaction` pipeline
//!     previously duplicated across `engine`, `text_merge`, and `blame`.
//!
//! Domain Governance Rules: FGT-ALG-001 (diff engine), FGT-COR-001, FGT-PRF-001.

use fg_core::simd::scan_text_stats_simd;
use imara_diff::{Algorithm, Diff, InternedInput};

use crate::diff::bit_parallel::{bit_parallel_diff, BIT_PARALLEL_MAX_LINES};
use crate::diff::bit_parallel_wide::{bit_parallel_wide_diff, BIT_PARALLEL_WIDE_MAX_LINES};
use crate::diff::compact::{Compaction, Side};
use crate::diff::line_table::common_line_edges;
use crate::diff::patch::{split_lines, trim_common_tail, PatchGenerator, UnifiedPatchRef};
use crate::diff::xdiff::mark_changed;
use crate::diff::xdiff_prepare::{prepare_lines, PreparedSide};

/// Strategy to select the diff algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffAlgorithm {
    /// Adaptive routing (`<= 64` 64-bit Bit-Parallel, `65..=256` 256-bit Bit-Parallel, Histogram otherwise).
    #[default]
    Auto,
    /// Fast 64-bit register-level bit-parallel Myers (requires `<= 64` lines).
    BitParallel,
    /// Imara Histogram diff (patience-style, semantic block alignment).
    Histogram,
    /// Traditional Myers `O(ND)` algorithm matching Git's xdiff.
    Myers,
}

/// Runs record classification, line alignment, and Git indent-heuristic compaction over pre-split lines.
fn run_compacted_alignment<F>(
    old_side: (&[&str], bool),
    new_side: (&[&str], bool),
    align_fn: F,
) -> (Vec<bool>, Vec<bool>)
where
    F: FnOnce(&PreparedSide, &PreparedSide) -> (Vec<bool>, Vec<bool>),
{
    let (old_lines, _) = old_side;
    let (new_lines, _) = new_side;
    let (prepared_old, prepared_new) = prepare_lines(old_side, new_side);
    let (mut old_changed, mut new_changed) = align_fn(&prepared_old, &prepared_new);
    Compaction::new(
        Side {
            hashes: &prepared_old.classes,
            texts: old_lines,
        },
        Side {
            hashes: &prepared_new.classes,
            texts: new_lines,
        },
    )
    .run(&mut old_changed, &mut new_changed);
    (old_changed, new_changed)
}

/// Computes Git `xdiff` Myers change flags + indent compaction over pre-split lines.
pub fn compute_xdiff_change_flags(
    old_text: &str,
    new_text: &str,
    old_lines: &[&str],
    new_lines: &[&str],
) -> (Vec<bool>, Vec<bool>) {
    if old_text == new_text {
        return (vec![false; old_lines.len()], vec![false; new_lines.len()]);
    }
    run_compacted_alignment(
        (old_lines, old_text.ends_with('\n')),
        (new_lines, new_text.ends_with('\n')),
        mark_changed,
    )
}

/// Counts `split_inclusive('\n')` records in `text` using SIMD line-feed scanning.
#[inline]
fn count_lines_simd(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let bytes = text.as_bytes();
    scan_text_stats_simd(bytes, false).lf as usize + usize::from(bytes[bytes.len() - 1] != b'\n')
}

/// Expands trimmed core change flags back into full-file vectors padded with `false` edges.
fn expand_core_flags(
    edges: (usize, usize),
    core_flags: (Vec<bool>, Vec<bool>),
) -> (Vec<bool>, Vec<bool>) {
    let (prefix_lines, suffix_lines) = edges;
    let (old_core_flags, new_core_flags) = core_flags;
    if prefix_lines == 0 && suffix_lines == 0 {
        return (old_core_flags, new_core_flags);
    }
    let mut old_full = Vec::with_capacity(prefix_lines + old_core_flags.len() + suffix_lines);
    old_full.resize(prefix_lines, false);
    old_full.extend_from_slice(&old_core_flags);
    old_full.resize(old_full.len() + suffix_lines, false);

    let mut new_full = Vec::with_capacity(prefix_lines + new_core_flags.len() + suffix_lines);
    new_full.resize(prefix_lines, false);
    new_full.extend_from_slice(&new_core_flags);
    new_full.resize(new_full.len() + suffix_lines, false);
    (old_full, new_full)
}

/// Diff engine facade providing unified text comparison.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiffEngine {
    algorithm: DiffAlgorithm,
}

impl DiffEngine {
    /// Creates a new diff engine with the default adaptive algorithm.
    pub fn new() -> Self {
        Self {
            algorithm: DiffAlgorithm::Auto,
        }
    }

    /// Creates a diff engine configured with a specific algorithm.
    pub fn with_algorithm(algorithm: DiffAlgorithm) -> Self {
        Self { algorithm }
    }

    /// Computes the change masks `(old_changed, new_changed)` for two texts.
    pub fn compute_change_flags(&self, old_text: &str, new_text: &str) -> (Vec<bool>, Vec<bool>) {
        if old_text == new_text {
            let line_count = count_lines_simd(old_text);
            return (vec![false; line_count], vec![false; line_count]);
        }

        let (prefix_bytes, suffix_bytes) =
            common_line_edges(old_text.as_bytes(), new_text.as_bytes());
        let old_core_end = old_text.len() - suffix_bytes;
        let new_core_end = new_text.len() - suffix_bytes;
        let old_core = old_text.get(prefix_bytes..old_core_end).unwrap_or(old_text);
        let new_core = new_text.get(prefix_bytes..new_core_end).unwrap_or(new_text);

        let prefix_lines = if prefix_bytes == 0 {
            0
        } else {
            scan_text_stats_simd(&old_text.as_bytes()[..prefix_bytes], false).lf as usize
        };
        let suffix_lines = if suffix_bytes == 0 {
            0
        } else {
            count_lines_simd(&old_text[old_core_end..])
        };

        let core_flags = if old_core.is_empty() || new_core.is_empty() {
            (
                vec![true; count_lines_simd(old_core)],
                vec![true; count_lines_simd(new_core)],
            )
        } else {
            let use_histogram = matches!(self.algorithm, DiffAlgorithm::Histogram)
                || (matches!(self.algorithm, DiffAlgorithm::Auto)
                    && (count_lines_simd(old_core) > BIT_PARALLEL_WIDE_MAX_LINES
                        || count_lines_simd(new_core) > BIT_PARALLEL_WIDE_MAX_LINES));
            if use_histogram {
                self.compute_imara_flags(old_core, new_core, Algorithm::Histogram)
            } else {
                let old_lines = split_lines(old_core);
                let new_lines = split_lines(new_core);
                self.compute_core_flags_with_lines((old_core, &old_lines), (new_core, &new_lines))
            }
        };
        expand_core_flags((prefix_lines, suffix_lines), core_flags)
    }

    /// Computes change masks reusing caller-provided `old_lines` and `new_lines` slices (`FGT-PRF-001`).
    pub fn compute_change_flags_with_lines(
        &self,
        old_text: &str,
        new_text: &str,
        old_lines: &[&str],
        new_lines: &[&str],
    ) -> (Vec<bool>, Vec<bool>) {
        if old_text == new_text {
            return (vec![false; old_lines.len()], vec![false; new_lines.len()]);
        }

        let (prefix_bytes, suffix_bytes) =
            common_line_edges(old_text.as_bytes(), new_text.as_bytes());
        let old_core_end = old_text.len() - suffix_bytes;
        let new_core_end = new_text.len() - suffix_bytes;
        let prefix_lines = if prefix_bytes == 0 {
            0
        } else {
            scan_text_stats_simd(&old_text.as_bytes()[..prefix_bytes], false).lf as usize
        };
        let suffix_lines = if suffix_bytes == 0 {
            0
        } else {
            count_lines_simd(&old_text[old_core_end..])
        };

        if prefix_lines + suffix_lines <= old_lines.len().min(new_lines.len())
            && (prefix_bytes > 0 || suffix_bytes > 0)
        {
            let old_core = old_text.get(prefix_bytes..old_core_end).unwrap_or(old_text);
            let new_core = new_text.get(prefix_bytes..new_core_end).unwrap_or(new_text);
            let old_core_lines = &old_lines[prefix_lines..old_lines.len() - suffix_lines];
            let new_core_lines = &new_lines[prefix_lines..new_lines.len() - suffix_lines];
            let core_flags = if old_core_lines.is_empty() || new_core_lines.is_empty() {
                (
                    vec![true; old_core_lines.len()],
                    vec![true; new_core_lines.len()],
                )
            } else {
                self.compute_core_flags_with_lines(
                    (old_core, old_core_lines),
                    (new_core, new_core_lines),
                )
            };
            return expand_core_flags((prefix_lines, suffix_lines), core_flags);
        }

        self.compute_core_flags_with_lines((old_text, old_lines), (new_text, new_lines))
    }

    fn compute_core_flags_with_lines(
        &self,
        old_side: (&str, &[&str]),
        new_side: (&str, &[&str]),
    ) -> (Vec<bool>, Vec<bool>) {
        let (old_text, old_lines) = old_side;
        let (new_text, new_lines) = new_side;
        let fits_bit_parallel =
            old_lines.len() <= BIT_PARALLEL_MAX_LINES && new_lines.len() <= BIT_PARALLEL_MAX_LINES;
        let fits_bit_parallel_wide = old_lines.len() <= BIT_PARALLEL_WIDE_MAX_LINES
            && new_lines.len() <= BIT_PARALLEL_WIDE_MAX_LINES;
        let old_ends_nl = old_text.ends_with('\n');
        let new_ends_nl = new_text.ends_with('\n');

        match self.algorithm {
            DiffAlgorithm::Auto if fits_bit_parallel => run_compacted_alignment(
                (old_lines, old_ends_nl),
                (new_lines, new_ends_nl),
                |old_p, new_p| bit_parallel_diff(&old_p.classes, &new_p.classes),
            ),
            DiffAlgorithm::Auto if fits_bit_parallel_wide => run_compacted_alignment(
                (old_lines, old_ends_nl),
                (new_lines, new_ends_nl),
                |old_p, new_p| bit_parallel_wide_diff(&old_p.classes, &new_p.classes),
            ),
            DiffAlgorithm::BitParallel if fits_bit_parallel => run_compacted_alignment(
                (old_lines, old_ends_nl),
                (new_lines, new_ends_nl),
                |old_p, new_p| bit_parallel_diff(&old_p.classes, &new_p.classes),
            ),
            DiffAlgorithm::BitParallel | DiffAlgorithm::Histogram | DiffAlgorithm::Auto => {
                self.compute_imara_flags(old_text, new_text, Algorithm::Histogram)
            }
            DiffAlgorithm::Myers => {
                compute_xdiff_change_flags(old_text, new_text, old_lines, new_lines)
            }
        }
    }

    fn compute_imara_flags(
        &self,
        old_text: &str,
        new_text: &str,
        algorithm: Algorithm,
    ) -> (Vec<bool>, Vec<bool>) {
        let input = InternedInput::new(old_text, new_text);
        let mut diff_result = Diff::compute(algorithm, &input);
        diff_result.postprocess_lines(&input);

        let old_changed: Vec<bool> = (0..input.before.len())
            .map(|line_idx_before| diff_result.is_removed(line_idx_before as u32))
            .collect();
        let new_changed: Vec<bool> = (0..input.after.len())
            .map(|line_idx_after| diff_result.is_added(line_idx_after as u32))
            .collect();

        (old_changed, new_changed)
    }

    /// Generates a `UnifiedPatchRef` using a single `split_lines` pass per side.
    pub fn generate_patch<'a>(
        &self,
        file_path: &'a str,
        old_text: &'a str,
        new_text: &'a str,
        hunk_context: usize,
    ) -> UnifiedPatchRef<'a> {
        if old_text == new_text {
            return UnifiedPatchRef {
                file_path,
                hunks: Vec::new(),
            };
        }

        let (effective_old, effective_new) = if hunk_context == 0 {
            trim_common_tail(old_text, new_text)
        } else {
            (old_text, new_text)
        };

        let old_lines = split_lines(effective_old);
        let new_lines = split_lines(effective_new);
        let (old_changed, new_changed) = self.compute_change_flags_with_lines(
            effective_old,
            effective_new,
            &old_lines,
            &new_lines,
        );

        PatchGenerator::build_unified_patch_from_flags(
            file_path,
            &old_lines,
            &new_lines,
            &old_changed,
            &new_changed,
            hunk_context,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diff_engine_auto_routing() {
        let engine = DiffEngine::new();
        let old = "fn main() {\n    println!(\"hello\");\n}\n";
        let new = "fn main() {\n    println!(\"world\");\n}\n";
        let patch = engine.generate_patch("main.rs", old, new, 3);
        assert_eq!(patch.hunks.len(), 1);
        assert_eq!(patch.file_path, "main.rs");
    }

    #[test]
    fn test_diff_engine_histogram_vs_myers() {
        let old = r#"
fn calculate() -> i32 {
    let mut sum = 0;
    for i in 0..10 {
        sum += i;
    }
    sum
}

fn display() {
    println!("ready");
}
"#;
        let new = r#"
fn calculate() -> i32 {
    let mut sum = 0;
    for i in 0..10 {
        sum += i * 2;
    }
    sum
}

fn helper() {
    println!("helper");
}

fn display() {
    println!("ready");
}
"#;

        let histo_engine = DiffEngine::with_algorithm(DiffAlgorithm::Histogram);
        let myers_engine = DiffEngine::with_algorithm(DiffAlgorithm::Myers);

        let histo_patch = histo_engine.generate_patch("test.rs", old, new, 3);
        let myers_patch = myers_engine.generate_patch("test.rs", old, new, 3);

        assert!(!histo_patch.hunks.is_empty());
        assert!(!myers_patch.hunks.is_empty());
    }

    #[test]
    fn test_diff_engine_identical_and_empty() {
        let engine = DiffEngine::new();
        let patch = engine.generate_patch("empty.txt", "", "", 3);
        assert!(patch.hunks.is_empty());

        let same = "line1\nline2\n";
        let patch_same = engine.generate_patch("same.txt", same, same, 3);
        assert!(patch_same.hunks.is_empty());
    }

    #[test]
    fn test_diff_engine_auto_routes_wide_bit_parallel_65_to_256_lines() {
        let old_vec: Vec<String> = (0..180)
            .map(|idx| format!("let v_{idx} = {idx};"))
            .collect();
        let mut new_vec = old_vec.clone();
        new_vec[12] = "let v_12 = 9999;".to_string();
        new_vec.insert(120, "let inserted_mid = 777;".to_string());
        let old_text = format!("{}\n", old_vec.join("\n"));
        let new_text = format!("{}\n", new_vec.join("\n"));

        let auto_flags = DiffEngine::new().compute_change_flags(&old_text, &new_text);
        let myers_flags = DiffEngine::with_algorithm(DiffAlgorithm::Myers)
            .compute_change_flags(&old_text, &new_text);
        assert_eq!(auto_flags, myers_flags);
        assert!(auto_flags.0[12]);
        assert!(auto_flags.1[12]);
        assert!(auto_flags.1[120]);
    }
}
