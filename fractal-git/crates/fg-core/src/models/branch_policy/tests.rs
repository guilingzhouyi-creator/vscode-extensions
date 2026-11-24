//! Module: fg-core — Encrypted Binary Policy Vault Unit Tests
//! File Path: crates/fg-core/src/models/branch_policy/tests.rs
//! Architecture Role: Unit test suite verifying TXPF round-trip encryption, MAC
//!   tamper rejection, cross-repo transplant detection, forged lengths, and TXSL seals.

use super::*;
use crate::error::FractalError;
use crate::models::policy::EnforcementTier;

fn sample_repo_id() -> [u8; POLICY_REPO_ID_LEN] {
    [
        0xA1, 0xB2, 0xC3, 0xD4, 0x05, 0x16, 0x27, 0x38, 0x49, 0x5A, 0x6B, 0x7C, 0x8D, 0x9E, 0xAF,
        0x10,
    ]
}

#[test]
fn sealed_policy_round_trip_hides_plaintext_and_verifies_mac() {
    let payload = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Strict,
        true,
        1_750_000_000,
    );
    let salt = [0x11u8; 16];
    let nonce = [0x22u8; 16];
    let envelope = seal_policy_envelope(&payload, salt, nonce).expect("seal");

    let rendered_lossy = String::from_utf8_lossy(&envelope);
    assert!(
        !rendered_lossy.contains("auto-refactor")
            && !rendered_lossy.contains("fractal-git")
            && !rendered_lossy.contains("strict")
            && !rendered_lossy.contains("\"branch"),
        "encrypted vault must not expose plaintext policy tokens or JSON payloads"
    );

    let decoded = unseal_policy_envelope(&envelope, Some(&sample_repo_id())).expect("unseal");
    assert_eq!(decoded, payload);
}

#[test]
fn tamper_single_bit_or_wrong_repo_id_fails_closed() {
    let payload = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Strict,
        false,
        1_750_000_000,
    );
    let mut envelope = seal_policy_envelope(&payload, [0x33u8; 16], [0x44u8; 16]).expect("seal");

    let other_repo = [0xFFu8; 16];
    let wrong_repo_err =
        unseal_policy_envelope(&envelope, Some(&other_repo)).expect_err("wrong repo_id must fail");
    assert!(matches!(wrong_repo_err, FractalError::AuthProofInvalid(_)));

    envelope[POLICY_VAULT_HEADER_LEN + 5] ^= 0x01;
    let tamper_err = unseal_policy_envelope(&envelope, Some(&sample_repo_id()))
        .expect_err("bit flip must fail HMAC-SM3");
    assert!(matches!(tamper_err, FractalError::AuthProofInvalid(_)));
}

#[test]
fn forged_length_prefix_is_rejected_before_allocating() {
    let payload = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Native,
        false,
        100,
    );
    let mut envelope = seal_policy_envelope(&payload, [0x55u8; 16], [0x66u8; 16]).expect("seal");
    let huge = u32::MAX.to_le_bytes();
    envelope[64..68].copy_from_slice(&huge);
    let err = unseal_policy_envelope(&envelope, Some(&sample_repo_id()))
        .expect_err("forged length must fail");
    assert!(matches!(err, FractalError::PolicyViolation(_)));
}

#[test]
fn seal_record_round_trips_and_rejects_corruption() {
    let id = sample_repo_id();
    let mut seal = encode_seal_record(&id);
    let parsed = verify_seal_record(&seal).expect("verify seal");
    assert_eq!(parsed, id);

    seal[10] ^= 0x80;
    let err = verify_seal_record(&seal).expect_err("tampered seal must fail");
    assert!(matches!(err, FractalError::AuthProofInvalid(_)));
}

#[test]
fn v3_taxonomy_and_limit_overrides_round_trip_without_json() {
    use crate::models::file_taxonomy::{ExtensionRule, FileArtifactKind, FileTaxonomyPolicy};
    use crate::models::fractal_limits::{FractalLimitOverrides, TierLimitOverride};
    use crate::models::projection_tier::ProjectionTier;

    let mut payload = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Strict,
        true,
        1_760_000_000,
    );
    payload.file_taxonomy.strict_reject_unknown_extensions = true;
    payload
        .file_taxonomy
        .upsert_override(
            FileTaxonomyPolicy::template_rule("proto", FileArtifactKind::SourceCode)
                .expect("proto"),
        )
        .expect("upsert proto");
    let custom_sub = TierLimitOverride {
        max_writable_files: 64,
        max_sparse_root_shared: 1200,
        max_batch_files: 6,
        max_batch_refactor_files: 10,
        max_batch_add_eloc_tenths: 2700,
        max_batch_refactor_add_eloc_tenths: 3900,
        max_batch_del_eloc_tenths: 1200,
        admission_cap_tenths: 80,
        max_batch_payload_bytes: 256 * 1024,
    };
    payload.limit_overrides = FractalLimitOverrides {
        sub_agent: Some(custom_sub),
        ..FractalLimitOverrides::default()
    };

    let envelope = seal_policy_envelope(&payload, [0x71u8; 16], [0x82u8; 16]).expect("seal v3");
    let rendered = String::from_utf8_lossy(&envelope);
    assert!(
        !rendered.contains("proto") && !rendered.contains("\"file_taxonomy\""),
        "must be opaque binary"
    );

    let decoded = unseal_policy_envelope(&envelope, Some(&sample_repo_id())).expect("unseal v3");
    assert_eq!(decoded, payload);
    assert!(decoded.file_taxonomy.strict_reject_unknown_extensions);
    assert_eq!(
        decoded
            .limit_overrides
            .resolve_batch_policy(ProjectionTier::SubAgent)
            .max_batch_add_eloc,
        270.0
    );
    let proto_info = decoded
        .file_taxonomy
        .classify_path("api/service.proto", false);
    assert_eq!(proto_info.kind, FileArtifactKind::SourceCode);
    let _: Option<&ExtensionRule> = decoded.file_taxonomy.overrides.first();
}

#[test]
fn v2_legacy_payload_remains_readable_with_v3_defaults() {
    use super::wire_encode::{
        commit_tier_to_u8, write_len_str, write_pair_list, write_str_list, write_u16,
    };
    use crate::models::file_taxonomy::FileTaxonomyPolicy;
    use crate::models::fractal_limits::FractalLimitOverrides;

    let base = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Native,
        false,
        1_700_000_000,
    );
    let mut legacy = Vec::with_capacity(128);
    write_u16(&mut legacy, 2);
    legacy.extend_from_slice(&base.repo_id);
    legacy.extend_from_slice(&base.revision.to_le_bytes());
    legacy.push(commit_tier_to_u8(base.commit_floor));
    legacy.push(base.branch_floor.as_u8());
    legacy.push(u8::from(base.locked_by_authority));
    legacy.extend_from_slice(&base.updated_at_secs.to_le_bytes());
    write_len_str(&mut legacy, &base.branch_spec.card_canonical_leaf).expect("card leaf");
    legacy.push(u8::from(base.branch_spec.require_kebab_case));
    legacy.extend_from_slice(&base.branch_spec.max_segment_len.to_le_bytes());
    legacy.push(u8::from(base.branch_spec.enforce_dynamic_leases));
    write_str_list(&mut legacy, &base.branch_spec.recognized_cells).expect("cells");
    write_pair_list(&mut legacy, &base.branch_spec.cell_aliases).expect("aliases");
    write_str_list(&mut legacy, &base.branch_spec.facade_types).expect("facades");
    write_str_list(&mut legacy, &base.branch_spec.forbidden_prefixes).expect("prefixes");

    let decoded = SealedPolicyPayload::decode_binary(&legacy).expect("decode v2");
    assert_eq!(decoded.commit_floor, EnforcementTier::Strict);
    assert_eq!(decoded.branch_floor, BranchEnforcementTier::Native);
    assert_eq!(decoded.file_taxonomy, FileTaxonomyPolicy::default());
    assert_eq!(decoded.limit_overrides, FractalLimitOverrides::default());

    let mut truncated_v3 = base.encode_binary().expect("encode v3");
    truncated_v3.push(0xFF);
    let trailing_err =
        SealedPolicyPayload::decode_binary(&truncated_v3).expect_err("trailing byte must fail");
    assert!(matches!(trailing_err, FractalError::PolicyViolation(_)));
}
