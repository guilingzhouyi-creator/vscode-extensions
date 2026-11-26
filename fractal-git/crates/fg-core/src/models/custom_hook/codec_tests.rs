//! Unit tests for `CustomHookRegistry` binary codec round-trip and unsafe env/shell checks.

use super::tests::base_cmd_spec;
use super::*;

#[test]
fn custom_hook_registry_round_trips_and_rejects_unsafe_specs() {
    let mut reg = CustomHookRegistry::default();
    reg.upsert(CustomHookSpec {
        id: "forbid-tmp-dir".to_owned(),
        enabled: true,
        phase: HookPhase::PreStage,
        tier_filter: HookTierFilter::Any,
        target_audit_mask: 0,
        target_projection_mask: 0,
        target_extensions: vec![".rs".to_owned()],
        priority: 20,
        timeout_ms: 1_000,
        max_output_bytes: 16 * 1024,
        failure_mode: CustomHookFailureMode::FailClosed,
        allow_no_verify_skip: false,
        runtime: CustomHookRuntime::InProcessDeclarative {
            kind: DeclarativeRuleKind::ForbidPathPrefix,
            pattern: "scratch/".to_owned(),
            limit: 0,
        },
    })
    .expect("upsert declarative");

    reg.upsert(CustomHookSpec {
        id: "check-proto".to_owned(),
        enabled: true,
        phase: HookPhase::PreCommit,
        tier_filter: HookTierFilter::SubToCard,
        target_audit_mask: 0b0001_1000,
        target_projection_mask: 0b0000_1000,
        target_extensions: vec![".proto".to_owned()],
        priority: 10,
        timeout_ms: DEFAULT_CUSTOM_HOOK_TIMEOUT_MS,
        max_output_bytes: MAX_CUSTOM_HOOK_OUTPUT_BYTES,
        failure_mode: CustomHookFailureMode::AdvisoryWarn,
        allow_no_verify_skip: true,
        runtime: CustomHookRuntime::ConstrainedCommand {
            program: "tools/check-proto".to_owned(),
            args: vec!["--strict".to_owned()],
            pinned_path: Some("tools/check-proto".to_owned()),
            pinned_sm3: Some([0xABu8; 32]),
            allowed_env_keys: vec!["CARGO_HOME".to_owned()],
        },
    })
    .expect("upsert constrained cmd");

    assert_eq!(reg.hooks[0].id, "check-proto");
    assert_eq!(reg.hooks[1].id, "forbid-tmp-dir");

    let mut bytes = Vec::new();
    reg.encode_binary(&mut bytes).expect("encode");
    let mut cursor = 0usize;
    let decoded = CustomHookRegistry::decode_binary(&bytes, &mut cursor).expect("decode");
    assert_eq!(cursor, bytes.len());
    assert_eq!(decoded, reg);

    let bad_shell = base_cmd_spec(
        "bad-shell",
        CustomHookRuntime::ConstrainedCommand {
            program: "bash".to_owned(),
            args: vec!["-c".to_owned(), "echo hi".to_owned()],
            pinned_path: None,
            pinned_sm3: None,
            allowed_env_keys: Vec::new(),
        },
    );
    assert!(bad_shell.validate().is_err());

    for forbidden_key in [
        "TAXIS_AUTHORITY_SECRET",
        "LD_PRELOAD",
        "NODE_OPTIONS",
        "RUSTC_WRAPPER",
        "COMSPEC",
        "MY_API_KEY",
        "CLOUD_ACCESS_KEY",
        "USER_CREDENTIAL",
        "OAUTH_AUTH_HEADER",
        "BEARER_VAL",
    ] {
        let bad_env = base_cmd_spec(
            "steal-secret",
            CustomHookRuntime::ConstrainedCommand {
                program: "tools/lint".to_owned(),
                args: Vec::new(),
                pinned_path: None,
                pinned_sm3: None,
                allowed_env_keys: vec![forbidden_key.to_owned()],
            },
        );
        assert!(
            bad_env.validate().is_err(),
            "expected forbidden env key '{forbidden_key}' to be rejected"
        );
    }
}

#[test]
fn decode_binary_rejects_duplicate_hook_ids() {
    let single = CustomHookRegistry {
        hooks: vec![base_cmd_spec("dup-hook", CustomHookRuntime::WasmReserved)],
    };
    let mut one_encoded = Vec::new();
    single
        .encode_binary(&mut one_encoded)
        .expect("encode single");
    let mut dup_wire = Vec::new();
    dup_wire.extend_from_slice(&2u16.to_le_bytes());
    dup_wire.extend_from_slice(&one_encoded[2..]);
    dup_wire.extend_from_slice(&one_encoded[2..]);
    let mut cursor = 0usize;
    assert!(CustomHookRegistry::decode_binary(&dup_wire, &mut cursor).is_err());
}
