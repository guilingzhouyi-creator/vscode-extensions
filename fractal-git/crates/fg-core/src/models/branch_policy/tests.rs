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
fn v4_hygiene_taxonomy_custom_hooks_and_log_retention_round_trip() {
    use crate::models::custom_hook::{
        CustomHookFailureMode, CustomHookRuntime, CustomHookSpec, DeclarativeRuleKind, HookPhase,
        HookTierFilter, DEFAULT_CUSTOM_HOOK_TIMEOUT_MS, MAX_CUSTOM_HOOK_OUTPUT_BYTES,
    };
    use crate::models::file_taxonomy::{
        AuditTreatment, ExtensionRule, FileArtifactKind, FileTaxonomyPolicy, ProjectionTreatment,
    };
    use crate::models::fractal_limits::{FractalLimitOverrides, TierLimitOverride};
    use crate::models::hygiene_profile::{HygienePolicy, HygieneProfile};
    use crate::models::projection_tier::ProjectionTier;

    let mut payload = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Strict,
        true,
        1_760_000_000,
    );
    payload.hygiene_policy = HygienePolicy::from_profile(HygieneProfile::Standard);
    payload.file_taxonomy.strict_reject_unknown_extensions = true;
    let mut proto =
        FileTaxonomyPolicy::template_rule("proto", FileArtifactKind::SourceCode).expect("proto");
    proto.audit_treatment = AuditTreatment::SecretAndConflict;
    proto.projection_treatment = ProjectionTreatment::SharedReadOnly;
    proto.sync_flags_from_treatments();
    payload
        .file_taxonomy
        .upsert_override(proto)
        .expect("upsert proto");
    payload
        .custom_hooks
        .upsert(CustomHookSpec {
            id: "ban-scratch".to_owned(),
            enabled: true,
            phase: HookPhase::PreStage,
            tier_filter: HookTierFilter::Any,
            target_audit_mask: 0,
            target_projection_mask: 0,
            target_extensions: vec![".proto".to_owned()],
            priority: 10,
            timeout_ms: DEFAULT_CUSTOM_HOOK_TIMEOUT_MS,
            max_output_bytes: MAX_CUSTOM_HOOK_OUTPUT_BYTES,
            failure_mode: CustomHookFailureMode::FailClosed,
            allow_no_verify_skip: false,
            runtime: CustomHookRuntime::InProcessDeclarative {
                kind: DeclarativeRuleKind::ForbidPathPrefix,
                pattern: "tmp/".to_owned(),
                limit: 0,
            },
        })
        .expect("upsert custom hook");
    payload.log_retention.auto_gc_enabled = false;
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

    let envelope = seal_policy_envelope(&payload, [0x71u8; 16], [0x82u8; 16]).expect("seal v4");
    let rendered = String::from_utf8_lossy(&envelope);
    assert!(
        !rendered.contains("proto")
            && !rendered.contains("ban-scratch")
            && !rendered.contains("\"file_taxonomy\""),
        "must be opaque binary"
    );

    let decoded = unseal_policy_envelope(&envelope, Some(&sample_repo_id())).expect("unseal v4");
    assert_eq!(decoded, payload);
    assert_eq!(decoded.hygiene_policy.profile, HygieneProfile::Standard);
    assert!(!decoded.log_retention.auto_gc_enabled);
    assert_eq!(decoded.custom_hooks.hooks.len(), 1);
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
    assert_eq!(
        proto_info.audit_treatment,
        AuditTreatment::SecretAndConflict
    );
    assert_eq!(
        proto_info.projection_treatment,
        ProjectionTreatment::SharedReadOnly
    );
    let _: Option<&ExtensionRule> = decoded.file_taxonomy.overrides.first();
}

#[test]
fn retired_legacy_schema_versions_and_trailing_bytes_fail_closed() {
    for legacy_ver in [2u16, 3u16] {
        let mut legacy = vec![0u8; 32];
        legacy[..2].copy_from_slice(&legacy_ver.to_le_bytes());
        let err = SealedPolicyPayload::decode_binary(&legacy)
            .expect_err("retired legacy schema must fail closed");
        assert!(matches!(err, FractalError::PolicyViolation(_)));
    }

    let base = SealedPolicyPayload::with_tiers(
        sample_repo_id(),
        EnforcementTier::Strict,
        BranchEnforcementTier::Native,
        false,
        1_700_000_000,
    );
    let mut with_trailing = base.encode_binary().expect("encode v4");
    with_trailing.push(0xFF);
    let trailing_err =
        SealedPolicyPayload::decode_binary(&with_trailing).expect_err("trailing byte must fail");
    assert!(matches!(trailing_err, FractalError::PolicyViolation(_)));
}
