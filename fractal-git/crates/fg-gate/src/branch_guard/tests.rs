//! Module: fg-gate — Branch Governance Guard Unit Tests
//! File Path: crates/fg-gate/src/branch_guard/tests.rs
//! Architecture Role: Regression suite proving Strict ad-hoc/4-segment rejection,
//!   5-tier derivation, trunk rename/delete protection, and ref mutation enforcement.

use super::*;
use crate::test_support::TempDir;
use fg_core::models::{BranchEnforcementTier, EnforcementTier};
use fg_topology::PolicyVaultStore;

fn floor_with_tier(tmp: &TempDir, tier: BranchEnforcementTier) -> BranchGovernanceFloor {
    let git_dir = tmp.path().join(".taxis");
    std::fs::create_dir_all(&git_dir).expect("mkdir");
    let mut loaded =
        PolicyVaultStore::initialize_or_regenerate(&git_dir, EnforcementTier::Strict, tier, false)
            .expect("seal vault");
    loaded.payload.branch_spec.recognized_cells =
        vec!["fractal-git".into(), "webgames".into(), "infra".into()];
    let updated = PolicyVaultStore::save_sealed(&git_dir, &loaded.payload).expect("save cells");
    let _ = updated;
    BranchGovernanceFloor::resolve(&git_dir)
}

fn strict_floor(tmp: &TempDir) -> BranchGovernanceFloor {
    floor_with_tier(tmp, BranchEnforcementTier::Strict)
}

#[test]
fn strict_rejects_adhoc_wip_four_seg_and_unknown_cell() {
    let tmp = TempDir::new().expect("tempdir");
    let floor = strict_floor(&tmp);
    assert_eq!(floor.tier, BranchEnforcementTier::Strict);

    for invalid in [
        "wip-scratch",
        "temp/hack",
        "arbitrary-branch",
        "cell/fractal-git/card/k1",
        "cell/nonexistent/main",
    ] {
        let result = BranchGuard::check_branch_creation(
            &floor,
            Some("cell/fractal-git/main"),
            invalid,
            None,
        );
        assert!(
            result.is_err(),
            "Strict must reject non-canonical branch '{invalid}'"
        );
    }
}

#[test]
fn strict_accepts_five_tier_canonical_hierarchy() {
    let tmp = TempDir::new().expect("tempdir");
    let floor = strict_floor(&tmp);

    assert!(BranchGuard::check_branch_creation(&floor, Some("main"), "integration", None).is_ok());
    assert!(BranchGuard::check_branch_creation(
        &floor,
        Some("integration"),
        "cell/fractal-git/main",
        None
    )
    .is_ok());
    assert!(BranchGuard::check_branch_creation(
        &floor,
        Some("cell/fractal-git/main"),
        "cell/fractal-git/card/phase-5/main",
        None
    )
    .is_ok());
    assert!(BranchGuard::check_branch_creation(
        &floor,
        Some("cell/fractal-git/card/phase-5/main"),
        "cell/fractal-git/card/phase-5/sub/fg-construct",
        None
    )
    .is_ok());
}

#[test]
fn rename_and_delete_protections_block_trunk_and_cross_cell() {
    let tmp = TempDir::new().expect("tempdir");
    let floor = strict_floor(&tmp);

    assert!(BranchGuard::check_branch_rename(
        &floor,
        "cell/fractal-git/card/k1/main",
        "cell/webgames/card/k1/main"
    )
    .is_err());
    assert!(BranchGuard::check_branch_rename(
        &floor,
        "cell/fractal-git/card/k1/main",
        "cell/fractal-git/card/k2/main"
    )
    .is_ok());
    assert!(BranchGuard::check_branch_delete(&floor, "integration", true, true).is_err());
    assert!(
        BranchGuard::check_branch_delete(&floor, "cell/fractal-git/main", true, false).is_err()
    );
    assert!(BranchGuard::check_branch_delete(&floor, "cell/fractal-git/main", true, true).is_ok());
}

#[test]
fn ref_mutation_blocks_rogue_head_in_strict_and_allows_remotes() {
    let tmp = TempDir::new().expect("tempdir");
    let floor = strict_floor(&tmp);

    assert!(BranchGuard::check_ref_mutation(&floor, "refs/heads/rogue", false, false).is_err());
    assert!(BranchGuard::check_ref_mutation(
        &floor,
        "refs/heads/cell/fractal-git/card/k1/main",
        false,
        false
    )
    .is_ok());
    assert!(
        BranchGuard::check_ref_mutation(&floor, "refs/remotes/origin/foo", false, false).is_ok()
    );
}

#[test]
fn ref_mutation_protects_telemetry_and_audit_across_all_tiers_while_keeping_advisory_trunk() {
    for tier in [
        BranchEnforcementTier::Native,
        BranchEnforcementTier::Advisory,
        BranchEnforcementTier::Strict,
    ] {
        let tmp = TempDir::new().expect("tempdir");
        let floor = floor_with_tier(&tmp, tier);

        for evidence_ref in [
            "refs/fractal/telemetry/cell/fractal-git/ledger",
            "refs/fractal/audit/trunk",
        ] {
            assert!(
                BranchGuard::check_ref_mutation(&floor, evidence_ref, false, false).is_err(),
                "{tier:?} must reject unprivileged write to {evidence_ref}"
            );
            assert!(
                BranchGuard::check_ref_mutation(&floor, evidence_ref, false, true).is_ok(),
                "{tier:?} must allow authorized write to {evidence_ref}"
            );
            assert!(
                BranchGuard::check_ref_mutation(&floor, evidence_ref, true, true).is_err(),
                "{tier:?} must forbid delete of append-only {evidence_ref}"
            );
        }
    }

    let tmp_strict = TempDir::new().expect("tempdir strict");
    let strict = floor_with_tier(&tmp_strict, BranchEnforcementTier::Strict);
    assert!(BranchGuard::check_ref_mutation(&strict, "refs/heads/main", false, false).is_err());
    assert!(BranchGuard::check_ref_mutation(&strict, "refs/heads/main", false, true).is_ok());

    let tmp_adv = TempDir::new().expect("tempdir advisory");
    let advisory = floor_with_tier(&tmp_adv, BranchEnforcementTier::Advisory);
    assert!(BranchGuard::check_ref_mutation(&advisory, "refs/heads/main", false, false).is_ok());
}
