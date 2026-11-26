//! Module: taxis_cmd::policy::hook_parse — Custom Hook CLI Flag Parsers & JSON Formatting
//! File Path: src/bin/taxis_cmd/policy/hook_parse.rs
//! Architecture Role: Parses `taxis policy hook add` runtime/filter flags, resolves worktree
//!   SM3 pins via `repo_view::resolve_work_root`, and formats `CustomHookSpec` JSON rows.

use fg_core::crypto::sm3_hash;
use fg_core::models::{
    normalize_extension_key, AuditTreatment, CustomHookRuntime, CustomHookSpec,
    DeclarativeRuleKind, ProjectionTreatment,
};
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_usage, find_arg_value, reject, CliContext};

pub(super) fn build_runtime_from_flags(ctx: &CliContext, flags: &[String]) -> CustomHookRuntime {
    if let Some(raw_rule) = find_arg_value(flags, &["--rule"]) {
        let Some(kind) = DeclarativeRuleKind::parse_str(raw_rule) else {
            reject(
                CliTag::ERROR,
                format!("unknown declarative --rule '{raw_rule}'"),
            );
        };
        let pattern = find_arg_value(flags, &["--pattern"])
            .unwrap_or("")
            .to_owned();
        let limit = find_arg_value(flags, &["--limit"])
            .map(|raw| {
                raw.parse::<u64>()
                    .unwrap_or_else(|_| reject(CliTag::ERROR, format!("invalid --limit '{raw}'")))
            })
            .unwrap_or(0);
        return CustomHookRuntime::InProcessDeclarative {
            kind,
            pattern,
            limit,
        };
    }

    if let Some(program) = find_arg_value(flags, &["--program"]) {
        let args = collect_repeated_flag(flags, "--arg");
        let allowed_env_keys = collect_repeated_flag(flags, "--env");
        let (pinned_path, pinned_sm3) = match find_arg_value(flags, &["--pin-file"]) {
            Some(rel) => {
                let normalized_pin = rel.trim().replace('\\', "/");
                let work_root = super::super::repo_view::resolve_work_root(&ctx.git_dir);
                let target = fg_core::safe_join(&work_root, &normalized_pin).unwrap_or_else(|e| {
                    reject(CliTag::ERROR, format!("invalid --pin-file '{rel}': {e}"))
                });
                let bytes = std::fs::read(&target).unwrap_or_else(|e| {
                    reject(
                        CliTag::ERROR,
                        format!("unable to read --pin-file '{}': {e}", target.display()),
                    )
                });
                (Some(normalized_pin), Some(sm3_hash(&bytes)))
            }
            None => (None, None),
        };
        return CustomHookRuntime::ConstrainedCommand {
            program: program.to_owned(),
            args,
            pinned_path,
            pinned_sm3,
            allowed_env_keys,
        };
    }

    fail_usage(
        "specify either '--rule <kind>' (declarative) or '--program <path>' (constrained command)",
    );
}

pub(super) fn collect_repeated_flag(args: &[String], flag: &str) -> Vec<String> {
    let mut collected = Vec::new();
    let mut idx = 0usize;
    while idx < args.len() {
        if args[idx] == flag {
            if let Some(val) = args.get(idx + 1) {
                collected.push(val.clone());
                idx += 2;
                continue;
            }
        }
        idx += 1;
    }
    collected
}

pub(super) fn parse_ext_list(csv: Option<&str>) -> Vec<String> {
    let Some(raw) = csv else {
        return Vec::new();
    };
    let mut parsed = Vec::new();
    for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match normalize_extension_key(token) {
            Ok(norm) => parsed.push(norm),
            Err(err) => reject_hook_parse_error(&err),
        }
    }
    parsed
}

pub(super) fn parse_audit_mask(csv: Option<&str>) -> u8 {
    let Some(raw) = csv else {
        return 0;
    };
    let mut mask = 0u8;
    for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let Some(treatment) = AuditTreatment::parse_str(token) else {
            reject_invalid_audit_treatment(token);
        };
        mask |= treatment.bit();
    }
    mask
}

pub(super) fn parse_projection_mask(csv: Option<&str>) -> u8 {
    let Some(raw) = csv else {
        return 0;
    };
    let mut mask = 0u8;
    for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let Some(treatment) = ProjectionTreatment::parse_str(token) else {
            reject_invalid_projection_treatment(token);
        };
        mask |= treatment.bit();
    }
    mask
}

pub(super) fn hook_spec_to_json(spec: &CustomHookSpec) -> serde_json::Value {
    serde_json::json!({
        "id": spec.id,
        "enabled": spec.enabled,
        "phase": spec.phase.as_str(),
        "tier_filter": spec.tier_filter.as_str(),
        "priority": spec.priority,
        "timeout_ms": spec.timeout_ms,
        "failure_mode": spec.failure_mode.as_str(),
        "allow_no_verify_skip": spec.allow_no_verify_skip,
        "target_extensions": spec.target_extensions,
        "target_audit_mask": spec.target_audit_mask,
        "target_projection_mask": spec.target_projection_mask,
        "runtime": match &spec.runtime {
            CustomHookRuntime::InProcessDeclarative { kind, pattern, limit } => serde_json::json!({
                "type": "declarative",
                "kind": kind.as_str(),
                "pattern": pattern,
                "limit": limit,
            }),
            CustomHookRuntime::ConstrainedCommand {
                program,
                args,
                pinned_path,
                pinned_sm3,
                allowed_env_keys,
            } => serde_json::json!({
                "type": "constrained_command",
                "program": program,
                "args": args,
                "pinned_path": pinned_path,
                "sm3_pinned": pinned_sm3.is_some(),
                "allowed_env_keys": allowed_env_keys,
            }),
            CustomHookRuntime::WasmReserved => serde_json::json!({ "type": "wasm_reserved" }),
        },
    })
}

#[cold]
fn reject_hook_parse_error(err: &dyn std::fmt::Display) -> ! {
    reject(CliTag::ERROR, err.to_string())
}

#[cold]
fn reject_invalid_audit_treatment(token: &str) -> ! {
    reject(
        CliTag::ERROR,
        format!("invalid --audit treatment '{token}'"),
    )
}

#[cold]
fn reject_invalid_projection_treatment(token: &str) -> ! {
    reject(
        CliTag::ERROR,
        format!("invalid --projection treatment '{token}'"),
    )
}
