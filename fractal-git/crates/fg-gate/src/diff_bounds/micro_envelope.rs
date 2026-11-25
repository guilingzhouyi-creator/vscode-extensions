//! Module: fg-gate::diff_bounds::micro_envelope — Single-File Micro Bounds
//! File Path: crates/fg-gate/src/diff_bounds/micro_envelope.rs
//! Architecture Role: Evaluates per-file weighted ELOC addition/deletion envelopes and substance density.
//! Domain Governance Rules: FGT-GAT-001, FGT-PRF-001.

/// Single-file addition target for brand new production files (weighted ELOC).
pub const TARGET_NEW_FILE_5D_ELOC: f64 = 160.0;
/// Single-file envelope ceiling for newly created production files.
pub const MAX_NEW_FILE_5D_ELOC: f64 = 240.0;
/// Single-file addition target for edits to existing production files (weighted ELOC).
pub const TARGET_EXISTING_FILE_ADD_5D_ELOC: f64 = 90.0;
/// Single-file envelope ceiling for additions to existing production files.
pub const MAX_EXISTING_FILE_ADD_5D_ELOC: f64 = 180.0;
/// Single-file addition target when a verified refactoring witness exists.
pub const TARGET_REFACTOR_FILE_ADD_5D_ELOC: f64 = 140.0;
/// Single-file envelope ceiling for additions on production files with refactor witness.
pub const MAX_REFACTOR_FILE_ADD_5D_ELOC: f64 = 260.0;
/// Single-file addition target for brand new test files (weighted ELOC).
pub const TARGET_TEST_NEW_FILE_5D_ELOC: f64 = 240.0;
/// Single-file envelope ceiling for newly created test files.
pub const MAX_TEST_NEW_FILE_5D_ELOC: f64 = 360.0;
/// Single-file addition target for edits to existing test files (weighted ELOC).
pub const TARGET_TEST_EXISTING_FILE_ADD_5D_ELOC: f64 = 150.0;
/// Single-file envelope ceiling for additions to existing test files.
pub const MAX_TEST_EXISTING_FILE_ADD_5D_ELOC: f64 = 260.0;
/// Single-file addition target for refactor-witnessed test files (weighted ELOC).
pub const TARGET_TEST_REFACTOR_FILE_ADD_5D_ELOC: f64 = 240.0;
/// Single-file envelope ceiling for refactor-witnessed test files.
pub const MAX_TEST_REFACTOR_FILE_ADD_5D_ELOC: f64 = 380.0;
/// Single-file deletion target without explicit refactor witness (weighted ELOC).
pub const TARGET_FILE_DEL_5D_ELOC: f64 = 60.0;
/// Single-file envelope ceiling for deletions without explicit refactor witness.
pub const MAX_FILE_DEL_5D_ELOC: f64 = 120.0;
/// Single-file deletion target covered by a verified refactor witness (weighted ELOC).
pub const TARGET_WITNESSED_FILE_DEL_5D_ELOC: f64 = 180.0;
/// Single-file envelope ceiling for deletions covered by a verified refactor witness.
pub const MAX_WITNESSED_FILE_DEL_5D_ELOC: f64 = 360.0;
/// Deleted weighted ELOC threshold above which existing file additions receive refactor headroom.
pub const REFACTOR_WITNESS_MIN_DEL_ELOC: f64 = 10.0;
/// Minimum batch deleted weighted ELOC required for cross-file refactor conservation witness.
pub const CROSS_FILE_REFACTOR_MIN_DEL_ELOC: f64 = 30.0;
/// Minimum deletion-to-addition ratio required for cross-file refactor conservation witness.
pub const CROSS_FILE_REFACTOR_DEL_RATIO: f64 = 0.6;
/// Minimum coverage fraction required from batch or HEAD additions to witness large deletions.
pub const WITNESS_COVERAGE_RATIO: f64 = 0.70;
/// Minimum added physical line sample width before density checks engage.
pub const MIN_PHYS_ADD_SAMPLE_WIDTH: usize = 10;
/// Default effective LOC budget per single source file (`expansionPolicy.defaultFileLocBudget`).
pub const DEFAULT_FILE_LOC_BUDGET: usize = 900;
/// Minimum LOC addition allowance for small existing modules (`expansionPolicy.minExpansionAllowanceLoc`).
pub const MIN_EXPANSION_ALLOWANCE_LOC: usize = 60;
/// Maximum expansion fraction of original LOC allowed without refactor witness (`expansionPolicy.maxExpansionLocRatio`).
pub const MAX_EXPANSION_LOC_RATIO: f64 = 0.35;
/// Minimum LOC deletion floor below which small deletions clear ratio erosion checks (`expansionPolicy.minDeletionAllowanceLoc`).
pub const MIN_DELETION_ALLOWANCE_LOC: usize = 10;
/// Maximum fraction of original LOC deletable without refactor witness (`expansionPolicy.maxDeletionFractionErosion`).
pub const MAX_DELETION_FRACTION_EROSION: f64 = 0.40;
/// Rigid floor on substantive line ratio (substantive / physical added).
pub const SUBSTANTIVE_RATIO_FLOOR: f64 = 0.45;
/// Minimum substantive line ratio target (substantive / (substantive + blank + comment)).
pub const MIN_SUBSTANTIVE_RATIO: f64 = 0.60;
/// Hard ceiling on required substantive ratio target (`densityBands.substantiveRatio.hardCeiling`).
pub const SUBSTANTIVE_RATIO_HARD_CEILING: f64 = 0.85;
/// Rigid floor on Technical Substance Preservation Ratio (TSPR).
pub const TSPR_FLOOR: f64 = 0.30;
/// Minimum Technical Substance Preservation Ratio (TSPR) target.
pub const MIN_TSPR: f64 = 0.40;
/// Hard ceiling on required TSPR target (`densityBands.tspr.hardCeiling`).
pub const TSPR_HARD_CEILING: f64 = 0.75;
/// TSPR threshold above which dense payload vouches for the substantive ratio down to floor.
pub const TSPR_VOUCH_FOR_DENSITY: f64 = 0.85;
/// Minimum added trampoline lines before `BLOCK_TRAMPOLINE_PADDING` engages on non-test files.
pub const MIN_TRAMPOLINE_PADDING_LINES: usize = 6;
/// Maximum allowed trampoline fraction among added non-comment lines on non-test files.
pub const MAX_ADDED_TRAMPOLINE_FRACTION: f64 = 0.35;

/// Additional per-file line counts used to recognize pure structured doc-comment backfills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DocBackfillMetrics {
    /// Number of structured doc-comment lines added (`///`, `//!`, `/**`, `##`, `"""`, `'''`).
    pub doc_comment_added: usize,
    /// Number of blank lines added.
    pub blank_added: usize,
    /// Number of non-comment, non-blank lines added (substantive + trampoline).
    pub non_comment_non_blank_added: usize,
    /// Number of executable or trampoline lines deleted.
    pub executable_deleted: usize,
}

/// Metric snapshot of a single candidate file in the staging zone.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SingleFile5dBounds {
    pub is_new_file: bool,
    pub physical_lines_added: usize,
    pub physical_lines_deleted: usize,
    pub effective_lines_added: f64,
    pub effective_lines_deleted: f64,
    pub substantive_ratio_added: f64,
    pub preservation_ratio_added: f64,
    /// Optional pre-change non-blank line count used to enforce `expansionPolicy` ratio and LOC budget.
    pub original_line_count: Option<usize>,
    /// Optional per-file LOC budget override (defaults to `DEFAULT_FILE_LOC_BUDGET`).
    pub file_loc_budget: Option<usize>,
    /// True when this file is a staged whole-file deletion with zero live references.
    pub is_verified_whole_file_retirement: bool,
    /// Structured doc-comment lines added.
    pub doc_comment_lines_added: usize,
    /// Blank lines added.
    pub blank_lines_added: usize,
    /// Non-comment, non-blank lines added.
    pub non_comment_non_blank_added: usize,
    /// Executable or trampoline lines deleted.
    pub executable_lines_deleted: usize,
    /// Trampoline pass-through lines added (zero 5D ELOC weight).
    pub trampoline_lines_added: usize,
    /// Backward-compatible aliases:
    pub phys_add: usize,
    pub phys_del: usize,
    pub eloc_5d_add: f64,
    pub eloc_5d_del: f64,
    pub substantive_ratio_add: f64,
    pub tspr_add: f64,
}

impl SingleFile5dBounds {
    /// Creates a new single-file differential envelope snapshot.
    pub fn new(
        is_new_file: bool,
        physical_lines_added: usize,
        physical_lines_deleted: usize,
        effective_lines_added: f64,
        effective_lines_deleted: f64,
        substantive_ratio_added: f64,
        preservation_ratio_added: f64,
    ) -> Self {
        Self {
            is_new_file,
            physical_lines_added,
            physical_lines_deleted,
            effective_lines_added,
            effective_lines_deleted,
            substantive_ratio_added,
            preservation_ratio_added,
            original_line_count: None,
            file_loc_budget: None,
            is_verified_whole_file_retirement: false,
            doc_comment_lines_added: 0,
            blank_lines_added: 0,
            non_comment_non_blank_added: 0,
            executable_lines_deleted: 0,
            trampoline_lines_added: 0,
            phys_add: physical_lines_added,
            phys_del: physical_lines_deleted,
            eloc_5d_add: effective_lines_added,
            eloc_5d_del: effective_lines_deleted,
            substantive_ratio_add: substantive_ratio_added,
            tspr_add: preservation_ratio_added,
        }
    }

    /// Marks whether this snapshot represents a verified zero-reference whole-file retirement.
    #[must_use]
    pub const fn with_verified_whole_file_retirement(mut self, verified: bool) -> Self {
        self.is_verified_whole_file_retirement = verified;
        self
    }

    /// Attaches structured doc-comment backfill counts to this single-file snapshot.
    #[must_use]
    pub const fn with_doc_backfill_metrics(mut self, metrics: DocBackfillMetrics) -> Self {
        self.doc_comment_lines_added = metrics.doc_comment_added;
        self.blank_lines_added = metrics.blank_added;
        self.non_comment_non_blank_added = metrics.non_comment_non_blank_added;
        self.executable_lines_deleted = metrics.executable_deleted;
        self
    }

    /// Attaches the count of added trampoline pass-through lines to this single-file snapshot.
    #[must_use]
    pub const fn with_trampoline_lines_added(mut self, trampoline_lines_added: usize) -> Self {
        self.trampoline_lines_added = trampoline_lines_added;
        self
    }

    /// Attaches the baseline pre-change line count for `expansionPolicy` ratio and budget checks.
    #[must_use]
    pub const fn with_original_line_count(mut self, original_line_count: usize) -> Self {
        self.original_line_count = Some(original_line_count);
        self
    }

    /// Attaches a custom per-file LOC budget overriding `DEFAULT_FILE_LOC_BUDGET`.
    #[must_use]
    pub const fn with_file_loc_budget(mut self, file_loc_budget: usize) -> Self {
        self.file_loc_budget = Some(file_loc_budget);
        self
    }

    /// Returns true when verified whole-file retirement exempts this deletion from erosion caps.
    #[must_use]
    pub fn is_exempt_whole_file_retirement(&self) -> bool {
        self.is_verified_whole_file_retirement
            && self.physical_lines_added == 0
            && self.effective_lines_added == 0.0
    }
}

/// Reports whether a staged source diff is exclusively structured doc-comment backfill.
pub fn is_doc_comment_backfill_file(file_envelope: &SingleFile5dBounds) -> bool {
    if file_envelope.physical_lines_added == 0 {
        return false;
    }
    if file_envelope.effective_lines_added != 0.0 || file_envelope.non_comment_non_blank_added != 0
    {
        return false;
    }
    if file_envelope.executable_lines_deleted != 0 {
        return false;
    }
    let max_blank = 1usize.max(file_envelope.physical_lines_added / 4);
    if file_envelope.blank_lines_added > max_blank {
        return false;
    }
    let min_doc = file_envelope.physical_lines_added.div_ceil(2);
    file_envelope.doc_comment_lines_added > 0 && file_envelope.doc_comment_lines_added >= min_doc
}

/// A structured violation of the single-file micro envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicroEnvelopeViolation {
    pub rule_id: &'static str,
    pub file_path: String,
    pub message: String,
}

/// Checks whether any directory segment equals `test`, `tests`, or `__tests__`.
fn has_test_dir_segment(path: &str) -> bool {
    let mut start = 0usize;
    for (idx, byte) in path.bytes().enumerate() {
        if byte == b'/' || byte == b'\\' {
            let segment = &path[start..idx];
            if matches!(segment, "test" | "tests" | "__tests__") {
                return true;
            }
            start = idx + 1;
        }
    }
    false
}

fn file_name_slice(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(idx) => &path[idx + 1..],
        None => path,
    }
}

fn strip_js_ts_extension(file_name: &str) -> Option<&str> {
    const EXTENSIONS: [&str; 12] = [
        ".mtsx", ".ctsx", ".mjsx", ".cjsx", ".tsx", ".jsx", ".mts", ".cts", ".mjs", ".cjs", ".ts",
        ".js",
    ];
    for ext in EXTENSIONS {
        if let Some(stem) = file_name.strip_suffix(ext) {
            return Some(stem);
        }
    }
    None
}

fn is_prefixed_test_script_or_module(path: &str) -> bool {
    let name = file_name_slice(path);
    let is_rust_test = (name.starts_with("test_") && name.len() > 8)
        || name == "tests.rs"
        || name == "test.rs"
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs");
    if is_rust_test && name.ends_with(".rs") {
        return true;
    }
    if name.starts_with("test_")
        && (name.ends_with(".gd") || name.ends_with(".py"))
        && name.len() > 8
    {
        return true;
    }

    let mut parts = path.split(['/', '\\']);
    let (Some(first), Some(second), Some(third), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    (first == "scripts"
        && second == "common"
        && third.starts_with("test-")
        && third.ends_with(".js")
        && third.len() > 8)
        || (first == "auto-refactor"
            && second == "scripts"
            && third.starts_with("validate-")
            && (third.ends_with(".js") || third.ends_with(".ts"))
            && third.len() > 12)
}

/// Classifies whether a repository-relative path belongs to the dedicated test-file track.
pub fn is_test_file_path(file_path: &str) -> bool {
    let mut normalized = file_path.trim();
    while let Some(rest) = normalized
        .strip_prefix("./")
        .or_else(|| normalized.strip_prefix(".\\"))
    {
        normalized = rest;
    }
    if normalized.is_empty() {
        return false;
    }
    if has_test_dir_segment(normalized) {
        return true;
    }
    let name = file_name_slice(normalized);
    if let Some(stem) = strip_js_ts_extension(name) {
        if stem.ends_with(".test") || stem.ends_with(".spec") {
            return true;
        }
    }
    is_prefixed_test_script_or_module(normalized)
}

/// Resolves the single-file addition ceiling across production and test tracks.
pub fn resolve_file_add_ceiling(
    file_path: &str,
    is_new_file: bool,
    effective_lines_deleted: f64,
    _has_refactor_witness: bool,
    has_batch_refactor_witness: bool,
) -> f64 {
    let (new_ceiling, existing_ceiling, refactor_ceiling) = if is_test_file_path(file_path) {
        (
            MAX_TEST_NEW_FILE_5D_ELOC,
            MAX_TEST_EXISTING_FILE_ADD_5D_ELOC,
            MAX_TEST_REFACTOR_FILE_ADD_5D_ELOC,
        )
    } else {
        (
            MAX_NEW_FILE_5D_ELOC,
            MAX_EXISTING_FILE_ADD_5D_ELOC,
            MAX_REFACTOR_FILE_ADD_5D_ELOC,
        )
    };

    if has_batch_refactor_witness {
        return refactor_ceiling;
    }
    if is_new_file {
        return new_ceiling;
    }
    if effective_lines_deleted > REFACTOR_WITNESS_MIN_DEL_ELOC {
        return refactor_ceiling;
    }
    existing_ceiling
}

/// Clamps a substantive ratio target into `[SUBSTANTIVE_RATIO_FLOOR, SUBSTANTIVE_RATIO_HARD_CEILING]`.
#[must_use]
pub fn clamp_substantive_target(target: f64) -> f64 {
    if !target.is_finite() {
        return MIN_SUBSTANTIVE_RATIO;
    }
    target.clamp(SUBSTANTIVE_RATIO_FLOOR, SUBSTANTIVE_RATIO_HARD_CEILING)
}

/// Clamps a TSPR target into `[TSPR_FLOOR, TSPR_HARD_CEILING]`.
#[must_use]
pub fn clamp_tspr_target(target: f64) -> f64 {
    if !target.is_finite() {
        return MIN_TSPR;
    }
    target.clamp(TSPR_FLOOR, TSPR_HARD_CEILING)
}

/// Resolves the effective addition ceiling applying `expansionPolicy` budget and ratio limits when
/// `original_line_count` or `file_loc_budget` is provided.
#[must_use]
pub fn resolve_file_add_ceiling_with_budget(
    file_path: &str,
    file_envelope: &SingleFile5dBounds,
    has_refactor_witness: bool,
    has_batch_refactor_witness: bool,
) -> f64 {
    let base_ceiling = resolve_file_add_ceiling(
        file_path,
        file_envelope.is_new_file,
        file_envelope.effective_lines_deleted,
        has_refactor_witness,
        has_batch_refactor_witness,
    );
    let budget = file_envelope
        .file_loc_budget
        .unwrap_or(DEFAULT_FILE_LOC_BUDGET);
    if file_envelope.is_new_file {
        return base_ceiling.min(budget as f64);
    }
    let Some(orig_loc) = file_envelope.original_line_count else {
        return base_ceiling;
    };
    let remaining_budget = budget.saturating_sub(orig_loc) as f64;
    let has_refactor = has_refactor_witness
        || has_batch_refactor_witness
        || file_envelope.effective_lines_deleted > REFACTOR_WITNESS_MIN_DEL_ELOC;
    if has_refactor {
        return base_ceiling.min(remaining_budget);
    }
    let max_expansion_by_ratio = (MIN_EXPANSION_ALLOWANCE_LOC as f64)
        .max((orig_loc as f64 * MAX_EXPANSION_LOC_RATIO).floor());
    base_ceiling
        .min(remaining_budget)
        .min(max_expansion_by_ratio)
}

/// Resolves the effective deletion ceiling applying `expansionPolicy` erosion ratio limits when
/// `original_line_count` is provided without a refactor witness.
#[must_use]
pub fn resolve_file_del_ceiling_with_budget(
    file_envelope: &SingleFile5dBounds,
    has_refactor_witness: bool,
) -> f64 {
    if has_refactor_witness {
        return MAX_WITNESSED_FILE_DEL_5D_ELOC;
    }
    let Some(orig_loc) = file_envelope.original_line_count else {
        return MAX_FILE_DEL_5D_ELOC;
    };
    let max_del_by_ratio = (MIN_DELETION_ALLOWANCE_LOC as f64)
        .max((orig_loc as f64 * MAX_DELETION_FRACTION_EROSION).floor());
    MAX_FILE_DEL_5D_ELOC.min(max_del_by_ratio)
}

/// Audits a single file against the micro envelope constraints with optional batch refactor witness.
pub fn audit_single_file_envelope_with_batch(
    file_path: &str,
    file_envelope: &SingleFile5dBounds,
    has_refactor_witness: bool,
    has_batch_refactor_witness: bool,
) -> Result<(), MicroEnvelopeViolation> {
    let addition_ceiling = resolve_file_add_ceiling_with_budget(
        file_path,
        file_envelope,
        has_refactor_witness,
        has_batch_refactor_witness,
    );

    if file_envelope.effective_lines_added > addition_ceiling {
        return Err(MicroEnvelopeViolation {
            rule_id: "BLOCK_FILE_ADD_OVERFLOW",
            file_path: file_path.to_string(),
            message: format!(
                "File addition volume ({:.1} weighted ELOC) exceeds single-file envelope ({:.1} weighted ELOC)",
                file_envelope.effective_lines_added, addition_ceiling
            ),
        });
    }

    let deletion_ceiling =
        resolve_file_del_ceiling_with_budget(file_envelope, has_refactor_witness);
    if file_envelope.effective_lines_deleted > deletion_ceiling
        && !file_envelope.is_exempt_whole_file_retirement()
    {
        return Err(MicroEnvelopeViolation {
            rule_id: "BLOCK_CAPABILITY_EROSION",
            file_path: file_path.to_string(),
            message: format!(
                "File deletion volume ({:.1} weighted ELOC) exceeds envelope ({:.1} weighted ELOC){}",
                file_envelope.effective_lines_deleted,
                deletion_ceiling,
                if has_refactor_witness {
                    ""
                } else {
                    " without verified refactoring witness"
                }
            ),
        });
    }

    if !is_test_file_path(file_path)
        && file_envelope.trampoline_lines_added >= MIN_TRAMPOLINE_PADDING_LINES
    {
        let added_code_denom = if file_envelope.non_comment_non_blank_added > 0 {
            file_envelope.non_comment_non_blank_added as f64
        } else {
            (file_envelope.effective_lines_added.max(0.0)
                + file_envelope.trampoline_lines_added as f64)
                .max(1.0)
        };
        let trampoline_fraction = (file_envelope.trampoline_lines_added as f64) / added_code_denom;
        if trampoline_fraction > MAX_ADDED_TRAMPOLINE_FRACTION {
            return Err(MicroEnvelopeViolation {
                rule_id: "BLOCK_TRAMPOLINE_PADDING",
                file_path: file_path.to_string(),
                message: format!(
                    "Added {} trampoline line(s) ({:.1}% of added code > {:.1}% limit)",
                    file_envelope.trampoline_lines_added,
                    trampoline_fraction * 100.0,
                    MAX_ADDED_TRAMPOLINE_FRACTION * 100.0
                ),
            });
        }
    }

    if file_envelope.physical_lines_added >= MIN_PHYS_ADD_SAMPLE_WIDTH
        && !is_doc_comment_backfill_file(file_envelope)
    {
        let raw_substantive_target =
            if file_envelope.preservation_ratio_added >= TSPR_VOUCH_FOR_DENSITY {
                SUBSTANTIVE_RATIO_FLOOR
            } else {
                MIN_SUBSTANTIVE_RATIO
            };
        let substantive_target = clamp_substantive_target(raw_substantive_target);
        if file_envelope.substantive_ratio_added < substantive_target {
            return Err(MicroEnvelopeViolation {
                rule_id: "BLOCK_SUBSTANTIVE_DEFICIT",
                file_path: file_path.to_string(),
                message: format!(
                    "Substantive line ratio ({:.2}) is below required minimum ({:.2})",
                    file_envelope.substantive_ratio_added, substantive_target
                ),
            });
        }

        if file_envelope.preservation_ratio_added < TSPR_FLOOR {
            return Err(MicroEnvelopeViolation {
                rule_id: "BLOCK_TSPR_FLOOR_BREACH",
                file_path: file_path.to_string(),
                message: format!(
                    "Technical Substance Payload Ratio TSPR ({:.2}) is below rigid floor ({:.2})",
                    file_envelope.preservation_ratio_added, TSPR_FLOOR
                ),
            });
        }

        let tspr_target = clamp_tspr_target(MIN_TSPR);
        if file_envelope.preservation_ratio_added < tspr_target {
            return Err(MicroEnvelopeViolation {
                rule_id: "BLOCK_CODE_DILUTION",
                file_path: file_path.to_string(),
                message: format!(
                    "Technical Substance Payload Ratio TSPR ({:.2}) is below target ({:.2})",
                    file_envelope.preservation_ratio_added, tspr_target
                ),
            });
        }
    }

    Ok(())
}

/// Audits a single file against the micro envelope constraints.
pub fn audit_single_file_envelope(
    file_path: &str,
    file_envelope: &SingleFile5dBounds,
    has_refactor_witness: bool,
) -> Result<(), MicroEnvelopeViolation> {
    audit_single_file_envelope_with_batch(file_path, file_envelope, has_refactor_witness, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_file_within_envelope() {
        let bounds = SingleFile5dBounds::new(true, 220, 0, 200.0, 0.0, 0.85, 0.70);
        assert!(audit_single_file_envelope("src/foo.rs", &bounds, false).is_ok());
    }

    #[test]
    fn test_new_file_overflow_blocked() {
        let bounds = SingleFile5dBounds::new(true, 260, 0, 250.0, 0.0, 0.85, 0.70);
        let err = audit_single_file_envelope("src/foo.rs", &bounds, false).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_FILE_ADD_OVERFLOW");
    }

    #[test]
    fn test_existing_file_overflow_blocked() {
        let bounds = SingleFile5dBounds::new(false, 200, 0, 190.0, 0.0, 0.85, 0.70);
        let err = audit_single_file_envelope("src/existing.rs", &bounds, false).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_FILE_ADD_OVERFLOW");
    }

    #[test]
    fn test_existing_file_refactor_widens_add_ceiling_to_260() {
        let bounds = SingleFile5dBounds::new(false, 250, 25, 240.0, 20.0, 0.85, 0.75);
        assert!(audit_single_file_envelope("src/refactored.rs", &bounds, false).is_ok());
    }

    #[test]
    fn test_test_file_track_classification_and_ceilings() {
        assert!(is_test_file_path("auto-refactor/tests/unit/foo.test.ts"));
        assert!(is_test_file_path("src\\__tests__\\bar.spec.mts"));
        assert!(is_test_file_path("fractal-git/tests/rust/test_gate.rs"));
        assert!(is_test_file_path(
            "crates/fg-storage/src/backends/odb_router_tests.rs"
        ));
        assert!(is_test_file_path("crates/fg-core/src/sample_test.rs"));
        assert!(is_test_file_path("scripts/common/test-gate-guards.js"));
        assert!(is_test_file_path("auto-refactor/scripts/validate-diff.js"));
        assert!(is_test_file_path("auto-refactor/scripts/validate-diff.ts"));
        assert!(!is_test_file_path("src/core/scoring/governor.ts"));

        let new_test = SingleFile5dBounds::new(true, 360, 0, 340.0, 0.0, 0.85, 0.75);
        assert!(audit_single_file_envelope("tests/unit/new.test.ts", &new_test, false).is_ok());

        let junk_test = SingleFile5dBounds::new(true, 20, 0, 2.0, 0.0, 0.10, 0.20);
        let err =
            audit_single_file_envelope("tests/unit/junk.test.ts", &junk_test, false).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_SUBSTANTIVE_DEFICIT");
    }

    #[test]
    fn test_batch_refactor_witness_unlocks_split_new_file_ceiling() {
        let split_file = SingleFile5dBounds::new(true, 260, 0, 250.0, 0.0, 0.90, 0.85);
        assert!(audit_single_file_envelope_with_batch(
            "src/split_part.rs",
            &split_file,
            false,
            false
        )
        .is_err());
        assert!(audit_single_file_envelope_with_batch(
            "src/split_part.rs",
            &split_file,
            false,
            true
        )
        .is_ok());
    }

    #[test]
    fn test_deletion_erosion_blocked_without_witness_and_capped_with_witness() {
        let bounds = SingleFile5dBounds::new(false, 5, 140, 5.0, 130.0, 0.9, 0.8);
        let err = audit_single_file_envelope("src/core.rs", &bounds, false).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_CAPABILITY_EROSION");
        assert!(audit_single_file_envelope("src/core.rs", &bounds, true).is_ok());

        let extreme = SingleFile5dBounds::new(false, 10, 400, 10.0, 370.0, 0.9, 0.8);
        let extreme_err = audit_single_file_envelope("src/core.rs", &extreme, true).unwrap_err();
        assert_eq!(extreme_err.rule_id, "BLOCK_CAPABILITY_EROSION");
    }

    #[test]
    fn test_tspr_vouch_relaxes_substantive_target_to_floor() {
        let high_tspr = SingleFile5dBounds::new(false, 20, 0, 10.0, 0.0, 0.50, 0.90);
        assert!(audit_single_file_envelope("src/documented.rs", &high_tspr, false).is_ok());

        let floor_breach = SingleFile5dBounds::new(false, 20, 0, 8.0, 0.0, 0.40, 0.95);
        let err = audit_single_file_envelope("src/prose.rs", &floor_breach, false).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_SUBSTANTIVE_DEFICIT");
    }

    #[test]
    fn test_micro_envelope_matches_ssot_json_contract() {
        let raw = include_str!("../../../../../scripts/common/diff-bounds-contract.json");
        let parsed: serde_json::Value = serde_json::from_str(raw).expect("valid SSOT json");
        assert_eq!(
            parsed["fileAddBands"]["newFile"]["target"].as_f64(),
            Some(TARGET_NEW_FILE_5D_ELOC)
        );
        assert_eq!(
            parsed["fileAddBands"]["newFile"]["ceiling"].as_f64(),
            Some(MAX_NEW_FILE_5D_ELOC)
        );
        assert_eq!(
            parsed["fileAddBands"]["existingFile"]["target"].as_f64(),
            Some(TARGET_EXISTING_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["fileAddBands"]["existingFile"]["ceiling"].as_f64(),
            Some(MAX_EXISTING_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["fileAddBands"]["refactorWitness"]["target"].as_f64(),
            Some(TARGET_REFACTOR_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["fileAddBands"]["refactorWitness"]["ceiling"].as_f64(),
            Some(MAX_REFACTOR_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["testFileAddBands"]["newFile"]["target"].as_f64(),
            Some(TARGET_TEST_NEW_FILE_5D_ELOC)
        );
        assert_eq!(
            parsed["testFileAddBands"]["newFile"]["ceiling"].as_f64(),
            Some(MAX_TEST_NEW_FILE_5D_ELOC)
        );
        assert_eq!(
            parsed["testFileAddBands"]["existingFile"]["target"].as_f64(),
            Some(TARGET_TEST_EXISTING_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["testFileAddBands"]["existingFile"]["ceiling"].as_f64(),
            Some(MAX_TEST_EXISTING_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["testFileAddBands"]["refactorWitness"]["target"].as_f64(),
            Some(TARGET_TEST_REFACTOR_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["testFileAddBands"]["refactorWitness"]["ceiling"].as_f64(),
            Some(MAX_TEST_REFACTOR_FILE_ADD_5D_ELOC)
        );
        assert_eq!(
            parsed["fileDelBands"]["plain"]["target"].as_f64(),
            Some(TARGET_FILE_DEL_5D_ELOC)
        );
        assert_eq!(
            parsed["fileDelBands"]["plain"]["ceiling"].as_f64(),
            Some(MAX_FILE_DEL_5D_ELOC)
        );
        assert_eq!(
            parsed["fileDelBands"]["witnessed"]["target"].as_f64(),
            Some(TARGET_WITNESSED_FILE_DEL_5D_ELOC)
        );
        assert_eq!(
            parsed["fileDelBands"]["witnessed"]["ceiling"].as_f64(),
            Some(MAX_WITNESSED_FILE_DEL_5D_ELOC)
        );
        assert_eq!(
            parsed["expansionPolicy"]["defaultFileLocBudget"].as_u64(),
            Some(DEFAULT_FILE_LOC_BUDGET as u64)
        );
        assert_eq!(
            parsed["expansionPolicy"]["minExpansionAllowanceLoc"].as_u64(),
            Some(MIN_EXPANSION_ALLOWANCE_LOC as u64)
        );
        assert_eq!(
            parsed["expansionPolicy"]["maxExpansionLocRatio"].as_f64(),
            Some(MAX_EXPANSION_LOC_RATIO)
        );
        assert_eq!(
            parsed["expansionPolicy"]["minDeletionAllowanceLoc"].as_u64(),
            Some(MIN_DELETION_ALLOWANCE_LOC as u64)
        );
        assert_eq!(
            parsed["expansionPolicy"]["maxDeletionFractionErosion"].as_f64(),
            Some(MAX_DELETION_FRACTION_EROSION)
        );
        assert_eq!(
            parsed["expansionPolicy"]["refactorWitnessMinDelEloc"].as_f64(),
            Some(REFACTOR_WITNESS_MIN_DEL_ELOC)
        );
        assert_eq!(
            parsed["expansionPolicy"]["crossFileRefactorMinDelEloc"].as_f64(),
            Some(CROSS_FILE_REFACTOR_MIN_DEL_ELOC)
        );
        assert_eq!(
            parsed["expansionPolicy"]["crossFileRefactorDelRatio"].as_f64(),
            Some(CROSS_FILE_REFACTOR_DEL_RATIO)
        );
        assert_eq!(
            parsed["expansionPolicy"]["witnessCoverageRatio"].as_f64(),
            Some(WITNESS_COVERAGE_RATIO)
        );
        assert_eq!(
            parsed["densityBands"]["minPhysAddSampleWidth"].as_u64(),
            Some(MIN_PHYS_ADD_SAMPLE_WIDTH as u64)
        );
        assert_eq!(
            parsed["densityBands"]["substantiveRatio"]["floor"].as_f64(),
            Some(SUBSTANTIVE_RATIO_FLOOR)
        );
        assert_eq!(
            parsed["densityBands"]["substantiveRatio"]["target"].as_f64(),
            Some(MIN_SUBSTANTIVE_RATIO)
        );
        assert_eq!(
            parsed["densityBands"]["substantiveRatio"]["hardCeiling"].as_f64(),
            Some(SUBSTANTIVE_RATIO_HARD_CEILING)
        );
        assert_eq!(
            parsed["densityBands"]["tspr"]["floor"].as_f64(),
            Some(TSPR_FLOOR)
        );
        assert_eq!(
            parsed["densityBands"]["tspr"]["target"].as_f64(),
            Some(MIN_TSPR)
        );
        assert_eq!(
            parsed["densityBands"]["tspr"]["hardCeiling"].as_f64(),
            Some(TSPR_HARD_CEILING)
        );
        assert_eq!(
            parsed["densityBands"]["tsprVouchForDensity"].as_f64(),
            Some(TSPR_VOUCH_FOR_DENSITY)
        );
    }

    #[test]
    fn test_pure_addition_to_existing_file_stays_capped_at_180_even_with_del_witness_flag() {
        assert_eq!(
            resolve_file_add_ceiling("src/existing.rs", false, 0.0, true, false),
            MAX_EXISTING_FILE_ADD_5D_ELOC
        );
        assert_eq!(
            resolve_file_add_ceiling("tests/rust/test_x.rs", false, 0.0, true, false),
            MAX_TEST_EXISTING_FILE_ADD_5D_ELOC
        );
        let bounds = SingleFile5dBounds::new(false, 200, 0, 190.0, 0.0, 0.90, 0.90);
        let err = audit_single_file_envelope("src/existing.rs", &bounds, true).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_FILE_ADD_OVERFLOW");
    }

    #[test]
    fn test_tspr_floor_vs_min_tspr_separation() {
        let floor_breach = SingleFile5dBounds::new(false, 20, 0, 5.0, 0.0, 0.70, 0.25);
        let err_floor =
            audit_single_file_envelope("src/diluted.rs", &floor_breach, false).unwrap_err();
        assert_eq!(err_floor.rule_id, "BLOCK_TSPR_FLOOR_BREACH");

        let target_deficit = SingleFile5dBounds::new(false, 20, 0, 7.0, 0.0, 0.70, 0.35);
        let err_target =
            audit_single_file_envelope("src/diluted.rs", &target_deficit, false).unwrap_err();
        assert_eq!(err_target.rule_id, "BLOCK_CODE_DILUTION");
    }

    #[test]
    fn test_verified_whole_file_retirement_and_partial_truncation_blocking() {
        let retired = SingleFile5dBounds::new(false, 0, 420, 0.0, 400.0, 1.0, 1.0)
            .with_verified_whole_file_retirement(true);
        assert!(audit_single_file_envelope("src/dead_module.rs", &retired, false).is_ok());

        let partial = SingleFile5dBounds::new(false, 1, 420, 0.0, 400.0, 1.0, 1.0)
            .with_verified_whole_file_retirement(true);
        let err_partial =
            audit_single_file_envelope("src/live_module.rs", &partial, false).unwrap_err();
        assert_eq!(err_partial.rule_id, "BLOCK_CAPABILITY_EROSION");

        let live_ref = SingleFile5dBounds::new(false, 0, 420, 0.0, 400.0, 1.0, 1.0);
        let err_live =
            audit_single_file_envelope("src/live_module.rs", &live_ref, false).unwrap_err();
        assert_eq!(err_live.rule_id, "BLOCK_CAPABILITY_EROSION");
    }

    #[test]
    fn test_pure_doc_comment_backfill_exempts_density_check() {
        let backfill = SingleFile5dBounds::new(false, 14, 0, 0.0, 0.0, 0.0, 0.0)
            .with_doc_backfill_metrics(DocBackfillMetrics {
                doc_comment_added: 12,
                blank_added: 2,
                non_comment_non_blank_added: 0,
                executable_deleted: 0,
            });
        assert!(is_doc_comment_backfill_file(&backfill));
        assert!(audit_single_file_envelope("src/documented.rs", &backfill, false).is_ok());
    }

    #[test]
    fn test_expansion_policy_loc_budget_ratio_and_density_hard_ceilings() {
        // Density target clamps preserve hardCeiling caps (0.85 substantive, 0.75 TSPR).
        assert_eq!(
            clamp_substantive_target(0.95),
            SUBSTANTIVE_RATIO_HARD_CEILING
        );
        assert_eq!(clamp_tspr_target(0.95), TSPR_HARD_CEILING);

        // Existing 100-line file: max expansion without refactor = max(60, floor(100*0.35)) = 60.
        let over_ratio = SingleFile5dBounds::new(false, 75, 0, 70.0, 0.0, 0.90, 0.85)
            .with_original_line_count(100);
        let err_ratio = audit_single_file_envelope("src/mod.rs", &over_ratio, false).unwrap_err();
        assert_eq!(err_ratio.rule_id, "BLOCK_FILE_ADD_OVERFLOW");

        let within_min_allowance = SingleFile5dBounds::new(false, 55, 0, 55.0, 0.0, 0.90, 0.85)
            .with_original_line_count(100);
        assert!(audit_single_file_envelope("src/mod.rs", &within_min_allowance, false).is_ok());

        // Existing 880-line file: remaining budget = 900 - 880 = 20.
        let over_budget = SingleFile5dBounds::new(false, 35, 0, 30.0, 0.0, 0.90, 0.85)
            .with_original_line_count(880);
        let err_budget = audit_single_file_envelope("src/big.rs", &over_budget, false).unwrap_err();
        assert_eq!(err_budget.rule_id, "BLOCK_FILE_ADD_OVERFLOW");

        // Deletion erosion: 100-line file allows floor(100 * 0.4) = 40 without witness; 50 blocks.
        let over_del = SingleFile5dBounds::new(false, 0, 50, 0.0, 50.0, 1.0, 1.0)
            .with_original_line_count(100);
        let err_del = audit_single_file_envelope("src/mod.rs", &over_del, false).unwrap_err();
        assert_eq!(err_del.rule_id, "BLOCK_CAPABILITY_EROSION");

        // Small 15-line file retains minDeletionAllowanceLoc = 10.
        let small_del =
            SingleFile5dBounds::new(false, 0, 10, 0.0, 10.0, 1.0, 1.0).with_original_line_count(15);
        assert!(audit_single_file_envelope("src/tiny.rs", &small_del, false).is_ok());
    }

    #[test]
    fn test_trampoline_padding_blocks_production_and_exempts_tests() {
        let padded_prod = SingleFile5dBounds::new(false, 12, 0, 4.0, 0.0, 0.90, 0.40)
            .with_doc_backfill_metrics(DocBackfillMetrics {
                doc_comment_added: 0,
                blank_added: 0,
                non_comment_non_blank_added: 12,
                executable_deleted: 0,
            })
            .with_trampoline_lines_added(8);
        let err = audit_single_file_envelope("src/padding.rs", &padded_prod, false).unwrap_err();
        assert_eq!(err.rule_id, "BLOCK_TRAMPOLINE_PADDING");

        let test_padded = SingleFile5dBounds::new(false, 12, 0, 4.0, 0.0, 0.90, 0.40)
            .with_trampoline_lines_added(8);
        assert!(audit_single_file_envelope("tests/padding_test.rs", &test_padded, false).is_ok());

        let low_fraction = SingleFile5dBounds::new(false, 30, 0, 24.0, 0.0, 0.90, 0.80)
            .with_doc_backfill_metrics(DocBackfillMetrics {
                doc_comment_added: 0,
                blank_added: 0,
                non_comment_non_blank_added: 30,
                executable_deleted: 0,
            })
            .with_trampoline_lines_added(6);
        assert!(audit_single_file_envelope("src/mostly_real.rs", &low_fraction, false).is_ok());
    }
}
