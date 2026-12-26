//! Unit tests for `fg-gate::diff_bounds::tier_envelope`.

use fg_core::models::{
    FileTaxonomyPolicy, FractalLimitOverrides, ProjectionTier, ResolvedFilePolicy,
};

use super::super::batch_envelope::CommitBatchTotals;
use super::super::micro_envelope::SingleFile5dBounds;
use super::super::DiffBoundsGovernor;
use super::{EvaluatedArtifactEntry, TierBatchInput};

fn rs_policy(taxonomy: &FileTaxonomyPolicy) -> ResolvedFilePolicy {
    taxonomy.classify_path("crates/a.rs", false)
}

fn bounds_with(is_new: bool, add_eloc: f64, del_eloc: f64) -> SingleFile5dBounds {
    SingleFile5dBounds::new(
        is_new,
        add_eloc.round() as usize + 5,
        del_eloc.round() as usize,
        add_eloc,
        del_eloc,
        0.9,
        0.85,
    )
}

#[test]
fn enforces_tiered_50_percent_scaled_eloc_bounds() {
    let taxonomy = FileTaxonomyPolicy::default();
    let overrides = FractalLimitOverrides::default();
    let rp = rs_policy(&taxonomy);

    // SubAgent plain ceiling: 270.0 weighted ELOC (+50% over 180.0).
    // Use 2 files x 135 = 270 -> admitted on SubAgent, 2 files x 140 = 280 -> blocked on SubAgent but admitted on Card!
    let entries_270 = [
        EvaluatedArtifactEntry {
            path: "src/a.rs",
            file_bytes: 4096,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(bounds_with(true, 135.0, 0.0)),
            is_refactor_witness: false,
            is_deleted: false,
        },
        EvaluatedArtifactEntry {
            path: "src/b.rs",
            file_bytes: 4096,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(bounds_with(true, 135.0, 0.0)),
            is_refactor_witness: false,
            is_deleted: false,
        },
    ];
    let totals_270 = CommitBatchTotals::new(280, 0, 270.0, 0.0, 270.0);
    let v_sub_ok = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "feat",
        is_strict: true,
        entries: &entries_270,
        totals: &totals_270,
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    assert!(v_sub_ok.is_admitted, "270 ELOC must pass SubAgent (+50%)");

    let entries_280 = [
        EvaluatedArtifactEntry {
            bounds: Some(bounds_with(true, 140.0, 0.0)),
            ..entries_270[0]
        },
        EvaluatedArtifactEntry {
            bounds: Some(bounds_with(true, 140.0, 0.0)),
            ..entries_270[1]
        },
    ];
    let totals_280 = CommitBatchTotals::new(290, 0, 280.0, 0.0, 280.0);
    let v_sub_fail = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "feat",
        is_strict: true,
        entries: &entries_280,
        totals: &totals_280,
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    assert!(!v_sub_fail.is_admitted);
    assert_eq!(
        v_sub_fail.batch_violation.as_ref().map(|v| v.rule_id),
        Some("BLOCK_BATCH_ADD_OVERFLOW")
    );

    let v_card_ok = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::AgentCard,
        commit_type: "feat",
        is_strict: true,
        entries: &entries_280,
        totals: &totals_280,
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    assert!(
        v_card_ok.is_admitted,
        "280 ELOC must pass AgentCard (540 cap)"
    );

    // Cell ceiling 810.0 plain (+50% over 540.0), 1080.0 refactor
    let e_180 = bounds_with(true, 180.0, 0.0);
    let five_files = [
        EvaluatedArtifactEntry {
            path: "src/f1.rs",
            file_bytes: 2048,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(e_180),
            is_refactor_witness: false,
            is_deleted: false,
        },
        EvaluatedArtifactEntry {
            path: "src/f2.rs",
            file_bytes: 2048,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(e_180),
            is_refactor_witness: false,
            is_deleted: false,
        },
        EvaluatedArtifactEntry {
            path: "src/f3.rs",
            file_bytes: 2048,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(e_180),
            is_refactor_witness: false,
            is_deleted: false,
        },
        EvaluatedArtifactEntry {
            path: "src/f4.rs",
            file_bytes: 2048,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(e_180),
            is_refactor_witness: false,
            is_deleted: false,
        },
        EvaluatedArtifactEntry {
            path: "src/f5.rs",
            file_bytes: 2048,
            is_binary: false,
            resolved_policy: rp,
            bounds: Some(bounds_with(true, 90.0, 0.0)),
            is_refactor_witness: false,
            is_deleted: false,
        },
    ];
    let v_cell_810 = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::IntegrationCell,
        commit_type: "feat",
        is_strict: true,
        entries: &five_files,
        totals: &CommitBatchTotals::new(835, 0, 810.0, 0.0, 810.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    assert!(v_cell_810.is_admitted, "810 ELOC must pass IntegrationCell");
}

#[test]
fn enforces_doc_exemption_invalid_blocking_and_micro_spam_streak() {
    let taxonomy = FileTaxonomyPolicy::default();
    let overrides = FractalLimitOverrides::default();

    // Documentation commit with small net ELOC exempt from turnover floor
    let md_policy = taxonomy.classify_path("docs/guide.md", false);
    let doc_entries = [EvaluatedArtifactEntry {
        path: "docs/guide.md",
        file_bytes: 512,
        is_binary: false,
        resolved_policy: md_policy,
        bounds: Some(SingleFile5dBounds::new(false, 4, 0, 1.0, 0.0, 0.0, 0.0)),
        is_refactor_witness: false,
        is_deleted: false,
    }];
    let v_doc = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "docs",
        is_strict: true,
        entries: &doc_entries,
        totals: &CommitBatchTotals::new(4, 0, 1.0, 0.0, 1.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 5,
        overrides: &overrides,
    });
    assert!(v_doc.is_admitted);

    // .js addition under Strict defaults to InvalidOther disallowing strict commit
    let js_policy = taxonomy.classify_path("scripts/legacy.js", false);
    let js_entries = [EvaluatedArtifactEntry {
        path: "scripts/legacy.js",
        file_bytes: 200,
        is_binary: false,
        resolved_policy: js_policy,
        bounds: None,
        is_refactor_witness: false,
        is_deleted: false,
    }];
    let v_js = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "feat",
        is_strict: true,
        entries: &js_entries,
        totals: &CommitBatchTotals::new(10, 0, 0.0, 0.0, 0.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    assert!(!v_js.is_admitted);
    assert_eq!(
        v_js.file_violations.first().map(|v| v.rule_id),
        Some("BLOCK_DISALLOWED_ARTIFACT_KIND")
    );

    // Deleting a disallowed .js/.tmp artifact under Strict must be admitted cleanly
    let del_entries = [EvaluatedArtifactEntry {
        is_deleted: true,
        file_bytes: 0,
        ..js_entries[0]
    }];
    let v_js_del = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "refactor",
        is_strict: true,
        entries: &del_entries,
        totals: &CommitBatchTotals::new(0, 120, 0.0, 90.0, 72.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    assert!(
        v_js_del.is_admitted,
        "deleting a disallowed artifact under Strict must pass"
    );

    // Consecutive low-turnover non-fix commits >= 3 trigger anti-micro-spam
    let rs_p = taxonomy.classify_path("src/a.rs", false);
    let micro_entries = [EvaluatedArtifactEntry {
        path: "src/a.rs",
        file_bytes: 256,
        is_binary: false,
        resolved_policy: rs_p,
        bounds: Some(bounds_with(false, 5.0, 0.0)),
        is_refactor_witness: false,
        is_deleted: false,
    }];
    let v_spam = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "feat",
        is_strict: true,
        entries: &micro_entries,
        totals: &CommitBatchTotals::new(6, 0, 5.0, 0.0, 5.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 3,
        overrides: &overrides,
    });
    assert!(!v_spam.is_admitted);
    assert_eq!(
        v_spam.admission_violation.as_ref().map(|v| v.rule_id),
        Some("BLOCK_MICRO_COMMIT_SPAM")
    );

    // Same low turnover with fix type is exempt from micro-spam
    let v_fix = DiffBoundsGovernor::evaluate_for_tier(&TierBatchInput {
        tier: ProjectionTier::SubAgent,
        commit_type: "fix",
        is_strict: true,
        entries: &micro_entries,
        totals: &CommitBatchTotals::new(6, 0, 5.0, 0.0, 5.0),
        history_samples: &[],
        consecutive_low_turnover_commits: 5,
        overrides: &overrides,
    });
    assert!(v_fix.is_admitted);
}
