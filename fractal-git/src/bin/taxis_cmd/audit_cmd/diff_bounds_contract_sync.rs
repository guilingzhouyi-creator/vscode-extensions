//! Module: taxis_cmd::audit_cmd::diff_bounds_contract_sync — Differential Bounds SSOT Verifier
//! File Path: src/bin/taxis_cmd/audit_cmd/diff_bounds_contract_sync.rs
//! Architecture Role: Validates `contracts/diff-bounds-contract.json` numeric fields against
//!   compiled `fg_gate::diff_bounds` constants and workspace SSOT alignment.
//!
//! Domain Governance Rules: FGT-COR-001, FGT-GAT-001.

use std::path::Path;

use fg_gate::diff_bounds::{
    ADMISSION_TURNOVER_CAP, ADMISSION_TURNOVER_FLOOR, DEFAULT_FILE_LOC_BUDGET,
    DEFAULT_TRAJECTORY_WINDOW_SIZE, DELETION_TURNOVER_WEIGHT, JEFFREYS_PRIOR_ALPHA,
    JEFFREYS_PRIOR_BETA, MAX_COMMIT_BATCH_ADD_5D_ELOC, MAX_COMMIT_BATCH_DEL_5D_ELOC,
    MAX_COMMIT_BATCH_REFACTOR_ADD_5D_ELOC, MAX_EXISTING_FILE_ADD_5D_ELOC, MAX_FILE_DEL_5D_ELOC,
    MAX_NEW_FILE_5D_ELOC, MAX_NOISE_CEILING, MAX_REFACTOR_FILE_ADD_5D_ELOC,
    MAX_WITNESSED_FILE_DEL_5D_ELOC, MIN_TRAJECTORY_SAMPLES, STANDARD_DEVIATION_DISCOUNT_FACTOR,
    TARGET_COMMIT_BATCH_ADD_5D_ELOC, TARGET_COMMIT_BATCH_DEL_5D_ELOC, TARGET_NEW_FILE_5D_ELOC,
    TEST_BATCH_WEIGHT,
};
use serde_json::Value;

pub(super) fn verify_diff_bounds_contract(
    project_root: &Path,
    schemas_checked: &mut usize,
    types_verified: &mut usize,
    violations: &mut Vec<String>,
) {
    let local_path = project_root.join("contracts/diff-bounds-contract.json");
    let Ok(local_raw) = std::fs::read_to_string(&local_path) else {
        violations.push(format!(
            "FGT-GAT-001: Missing self-contained contract '{}'",
            local_path.display()
        ));
        return;
    };
    *schemas_checked += 1;
    let Ok(doc): Result<Value, _> = serde_json::from_str(&local_raw) else {
        violations
            .push("FGT-GAT-001: Invalid JSON in contracts/diff-bounds-contract.json".to_owned());
        return;
    };

    let checks: [(&[&str], f64); 21] = [
        (
            &["fileAddBands", "newFile", "target"],
            TARGET_NEW_FILE_5D_ELOC,
        ),
        (
            &["fileAddBands", "newFile", "ceiling"],
            MAX_NEW_FILE_5D_ELOC,
        ),
        (
            &["fileAddBands", "existingFile", "ceiling"],
            MAX_EXISTING_FILE_ADD_5D_ELOC,
        ),
        (
            &["fileAddBands", "refactorWitness", "ceiling"],
            MAX_REFACTOR_FILE_ADD_5D_ELOC,
        ),
        (&["fileDelBands", "plain", "ceiling"], MAX_FILE_DEL_5D_ELOC),
        (
            &["fileDelBands", "witnessed", "ceiling"],
            MAX_WITNESSED_FILE_DEL_5D_ELOC,
        ),
        (
            &["expansionPolicy", "defaultFileLocBudget"],
            DEFAULT_FILE_LOC_BUDGET as f64,
        ),
        (
            &["batchBands", "add", "target"],
            TARGET_COMMIT_BATCH_ADD_5D_ELOC,
        ),
        (
            &["batchBands", "add", "ceiling"],
            MAX_COMMIT_BATCH_ADD_5D_ELOC,
        ),
        (
            &["batchBands", "del", "target"],
            TARGET_COMMIT_BATCH_DEL_5D_ELOC,
        ),
        (
            &["batchBands", "del", "ceiling"],
            MAX_COMMIT_BATCH_DEL_5D_ELOC,
        ),
        (
            &["batchBands", "refactorWitnessAddCeiling"],
            MAX_COMMIT_BATCH_REFACTOR_ADD_5D_ELOC,
        ),
        (
            &["batchBands", "deletionTurnoverWeight"],
            DELETION_TURNOVER_WEIGHT,
        ),
        (&["batchBands", "testBatchWeight"], TEST_BATCH_WEIGHT),
        (
            &["empiricalAdmission", "turnoverFloor"],
            ADMISSION_TURNOVER_FLOOR,
        ),
        (
            &["empiricalAdmission", "turnoverCap"],
            ADMISSION_TURNOVER_CAP,
        ),
        (
            &["empiricalAdmission", "minTrajectorySamples"],
            MIN_TRAJECTORY_SAMPLES as f64,
        ),
        (
            &["empiricalAdmission", "trajectoryWindowSize"],
            DEFAULT_TRAJECTORY_WINDOW_SIZE as f64,
        ),
        (
            &["empiricalAdmission", "jeffreysPriorAlpha"],
            JEFFREYS_PRIOR_ALPHA,
        ),
        (
            &["empiricalAdmission", "jeffreysPriorBeta"],
            JEFFREYS_PRIOR_BETA,
        ),
        (
            &["empiricalAdmission", "stdDevDiscountFactor"],
            STANDARD_DEVIATION_DISCOUNT_FACTOR,
        ),
    ];
    for (path, expected) in checks {
        check_f64(&doc, path, expected, types_verified, violations);
    }
    check_f64(
        &doc,
        &["empiricalAdmission", "maxNoiseCeiling"],
        MAX_NOISE_CEILING,
        types_verified,
        violations,
    );

    if let Some(parent) = project_root.parent() {
        let monorepo_contract = parent.join("scripts/common/diff-bounds-contract.json");
        if monorepo_contract.is_file() {
            if let Ok(mono_raw) = std::fs::read_to_string(&monorepo_contract) {
                let norm_local = local_raw.replace("\r\n", "\n");
                let norm_mono = mono_raw.replace("\r\n", "\n");
                if norm_local != norm_mono {
                    violations.push(
                        "FGT-GAT-001: fractal-git/contracts/diff-bounds-contract.json drifted from workspace scripts/common/diff-bounds-contract.json".to_owned(),
                    );
                } else {
                    *types_verified += 1;
                }
            }
        }
    }
}

fn check_f64(
    root: &Value,
    path: &[&str],
    expected: f64,
    checks: &mut usize,
    violations: &mut Vec<String>,
) {
    let mut cur = root;
    for &seg in path {
        cur = &cur[seg];
    }
    *checks += 1;
    let actual = cur.as_f64();
    if actual != Some(expected) {
        violations.push(format!(
            "FGT-GAT-001: diff-bounds contract drift at '{}': json={actual:?}, rust={expected}",
            path.join(".")
        ));
    }
}
