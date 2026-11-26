//! Unit tests for `CustomHookRegistry` validation and shell/path security checks.

use super::*;

pub(super) fn base_cmd_spec(id: &str, runtime: CustomHookRuntime) -> CustomHookSpec {
    CustomHookSpec {
        id: id.to_owned(),
        enabled: true,
        phase: HookPhase::PreCommit,
        tier_filter: HookTierFilter::Any,
        target_audit_mask: 0,
        target_projection_mask: 0,
        target_extensions: Vec::new(),
        priority: 50,
        timeout_ms: 1_000,
        max_output_bytes: 4096,
        failure_mode: CustomHookFailureMode::FailClosed,
        allow_no_verify_skip: true,
        runtime,
    }
}

#[test]
fn hardened_shell_pinning_path_masks_and_duplicate_id_checks() {
    // Mismatched pinned_path / pinned_sm3 must fail
    let missing_path = base_cmd_spec(
        "missing-path",
        CustomHookRuntime::ConstrainedCommand {
            program: "tools/lint".to_owned(),
            args: Vec::new(),
            pinned_path: None,
            pinned_sm3: Some([1u8; 32]),
            allowed_env_keys: Vec::new(),
        },
    );
    assert!(missing_path.validate().is_err());

    let missing_sm3 = base_cmd_spec(
        "missing-sm3",
        CustomHookRuntime::ConstrainedCommand {
            program: "tools/lint".to_owned(),
            args: Vec::new(),
            pinned_path: Some("tools/lint".to_owned()),
            pinned_sm3: None,
            allowed_env_keys: Vec::new(),
        },
    );
    assert!(missing_sm3.validate().is_err());

    // Bad pinned_path values rejected
    for bad_pin in [
        "",
        "../escape",
        "a\0b",
        "C:drive",
        ".TAXIS/hook.sh",
        "sub/.taxis/x",
    ] {
        let spec = base_cmd_spec(
            "bad-pin",
            CustomHookRuntime::ConstrainedCommand {
                program: "tools/lint".to_owned(),
                args: Vec::new(),
                pinned_path: Some(bad_pin.to_owned()),
                pinned_sm3: Some([2u8; 32]),
                allowed_env_keys: Vec::new(),
            },
        );
        assert!(
            spec.validate().is_err(),
            "expected bad pinned_path '{bad_pin}' rejected"
        );
    }

    // Case-insensitive .taxis or ':' in program rejected
    for bad_prog in [
        ".TAXIS/bin",
        "dir/.TaXiS/tool",
        "C:evil.exe",
        "c:\\win\\cmd.exe",
    ] {
        let spec = base_cmd_spec(
            "bad-prog",
            CustomHookRuntime::ConstrainedCommand {
                program: bad_prog.to_owned(),
                args: Vec::new(),
                pinned_path: None,
                pinned_sm3: None,
                allowed_env_keys: Vec::new(),
            },
        );
        assert!(
            spec.validate().is_err(),
            "expected bad program '{bad_prog}' rejected"
        );
    }

    // Forbidden shells (including .exe, wsl, cscript, wscript, .bat, .cmd) require pin and forbid inline eval
    for shell in [
        "sh.exe",
        "bash.exe",
        "wsl.exe",
        "cscript.exe",
        "wscript.exe",
        "tools/run.bat",
        "tools/run.CMD",
    ] {
        assert!(
            is_forbidden_shell_program(shell),
            "expected shell '{shell}' detected"
        );
        let unpinned = base_cmd_spec(
            "shell-unpinned",
            CustomHookRuntime::ConstrainedCommand {
                program: shell.to_owned(),
                args: vec!["scripts/check.sh".to_owned()],
                pinned_path: None,
                pinned_sm3: None,
                allowed_env_keys: Vec::new(),
            },
        );
        assert!(unpinned.validate().is_err());

        let with_eval = base_cmd_spec(
            "shell-eval",
            CustomHookRuntime::ConstrainedCommand {
                program: shell.to_owned(),
                args: vec!["-EncodedCommand".to_owned(), "AA==".to_owned()],
                pinned_path: Some("scripts/check.sh".to_owned()),
                pinned_sm3: Some([3u8; 32]),
                allowed_env_keys: Vec::new(),
            },
        );
        assert!(with_eval.validate().is_err());

        let pinned_safe = base_cmd_spec(
            "shell-safe",
            CustomHookRuntime::ConstrainedCommand {
                program: shell.to_owned(),
                args: vec!["scripts/check.sh".to_owned()],
                pinned_path: Some("scripts/check.sh".to_owned()),
                pinned_sm3: Some([3u8; 32]),
                allowed_env_keys: Vec::new(),
            },
        );
        assert!(pinned_safe.validate().is_ok());
    }

    // Rejects out-of-range audit / projection masks
    let mut bad_audit = base_cmd_spec("bad-audit", CustomHookRuntime::WasmReserved);
    bad_audit.target_audit_mask = 0x20;
    assert!(bad_audit.validate().is_err());

    let mut bad_proj = base_cmd_spec("bad-proj", CustomHookRuntime::WasmReserved);
    bad_proj.target_projection_mask = 0x10;
    assert!(bad_proj.validate().is_err());
}
