//! Unit tests for `HygieneProfile`, `HygieneCapabilities`, and `HygienePolicy`.

use super::*;

#[test]
fn hygiene_profiles_and_masks_compose_and_round_trip() {
    let mut policy = HygienePolicy::from_profile(HygieneProfile::Standard);
    let std_caps = policy.effective_capabilities();
    assert!(std_caps.secret_scan());
    assert!(std_caps.eloc_bounds());
    assert!(!std_caps.strict_no_js());
    assert!(!std_caps.strict_unknown_ext());
    assert!(!std_caps.trampoline_guard());

    policy.enable_mask |= HygieneCapabilities::DENSITY_GUARD;
    policy.disable_mask |= HygieneCapabilities::AST_DEEP_AUDIT;
    let tweaked = policy.effective_capabilities();
    assert!(tweaked.density_guard());
    assert!(!tweaked.ast_deep_audit());

    let mut buf = Vec::new();
    policy.encode_binary(&mut buf).expect("encode");
    assert_eq!(buf.len(), 5);
    let mut cursor = 0usize;
    let decoded = HygienePolicy::decode_binary(&buf, &mut cursor).expect("decode");
    assert_eq!(cursor, buf.len());
    assert_eq!(decoded, policy);
}

#[test]
fn hygiene_policy_rejects_overlapping_and_reserved_masks() {
    let overlapping = HygienePolicy {
        profile: HygieneProfile::Standard,
        enable_mask: HygieneCapabilities::DENSITY_GUARD | HygieneCapabilities::STRICT_NO_JS,
        disable_mask: HygieneCapabilities::STRICT_NO_JS,
    };
    assert!(overlapping.validate().is_err());

    let mut buf = Vec::new();
    assert!(overlapping.encode_binary(&mut buf).is_err());

    let reserved = HygienePolicy {
        profile: HygieneProfile::Strict,
        enable_mask: 1 << 15,
        disable_mask: 0,
    };
    assert!(reserved.validate().is_err());
}
