//! Unit tests for `FractalLimitOverrides` defaults, monotonicity, and binary codec.

use super::*;
use crate::models::projection_tier::ProjectionTier;

#[test]
fn default_limits_are_monotone_and_apply_plus_50_percent_add_eloc() {
    let overrides = FractalLimitOverrides::default();
    assert!(overrides.validate_monotonicity().is_ok());

    let sub_proj = overrides.resolve_projection_budget(ProjectionTier::SubAgent);
    let card_proj = overrides.resolve_projection_budget(ProjectionTier::AgentCard);
    let cell_proj = overrides.resolve_projection_budget(ProjectionTier::IntegrationCell);
    assert_eq!(sub_proj.max_writable_files, 24);
    assert_eq!(card_proj.max_writable_files, 96);
    assert_eq!(cell_proj.max_writable_files, 512);
    assert!(!sub_proj.allow_full_in_strict);
    assert!(!card_proj.allow_full_in_strict);

    let sub_batch = overrides.resolve_batch_policy(ProjectionTier::SubAgent);
    let card_batch = overrides.resolve_batch_policy(ProjectionTier::AgentCard);
    let cell_batch = overrides.resolve_batch_policy(ProjectionTier::IntegrationCell);
    assert_eq!(sub_batch.max_batch_add_eloc, 270.0);
    assert_eq!(sub_batch.max_batch_refactor_add_eloc, 390.0);
    assert_eq!(card_batch.max_batch_add_eloc, 540.0);
    assert_eq!(card_batch.max_batch_refactor_add_eloc, 750.0);
    assert_eq!(cell_batch.max_batch_add_eloc, 810.0);
    assert_eq!(cell_batch.max_batch_refactor_add_eloc, 1080.0);
}

#[test]
fn rejects_non_monotonic_tier_overrides_and_round_trips_valid_binary() {
    let mut bad = FractalLimitOverrides::default();
    let mut sub = TierLimitOverride::from_defaults(ProjectionTier::SubAgent);
    sub.max_writable_files = 200;
    bad.sub_agent = Some(sub);
    assert!(bad.validate_monotonicity().is_err());

    let mut good = FractalLimitOverrides::default();
    let mut sub_ok = TierLimitOverride::from_defaults(ProjectionTier::SubAgent);
    sub_ok.max_writable_files = 16;
    good.sub_agent = Some(sub_ok);
    good.global = Some(GlobalQuotaOverride {
        max_concurrent_worktrees: 48,
        ..GlobalQuotaOverride::default()
    });

    let mut buf = Vec::new();
    good.encode_binary(&mut buf).expect("encode overrides");
    let mut cursor = 0usize;
    let decoded = FractalLimitOverrides::decode_binary(&buf, &mut cursor).expect("decode");
    assert_eq!(cursor, buf.len());
    assert_eq!(decoded, good);
}
