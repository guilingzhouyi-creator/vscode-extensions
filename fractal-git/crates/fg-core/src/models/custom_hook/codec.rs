//! Module: fg-core::models::custom_hook::codec — Binary Wire Codec for Custom Hook Registry
//! File Path: crates/fg-core/src/models/custom_hook/codec.rs
//! Architecture Role: Zero-JSON little-endian binary serialization of `CustomHookRegistry` inside
//!   authenticated TXPF v4 `.taxis-policy.txp` vaults.

use crate::error::{FractalError, FractalResult};
use crate::models::branch_policy::wire_decode::{
    read_bool, read_len_str, read_str_list, read_u16, read_u32, read_u64, read_u8,
};
use crate::models::branch_policy::wire_encode::{
    write_bool, write_len_str, write_str_list, write_u16, write_u32, write_u64, write_u8,
};

use super::{
    CustomHookFailureMode, CustomHookRegistry, CustomHookRuntime, CustomHookSpec,
    DeclarativeRuleKind, HookPhase, HookTierFilter, MAX_CUSTOM_HOOKS,
};

const RUNTIME_TAG_DECLARATIVE: u8 = 0;
const RUNTIME_TAG_CONSTRAINED_CMD: u8 = 1;
const RUNTIME_TAG_WASM_RESERVED: u8 = 2;

impl CustomHookRegistry {
    /// Encodes `CustomHookRegistry` into compact little-endian binary bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when any hook fails validation or exceeds ceilings.
    pub fn encode_binary(&self, out: &mut Vec<u8>) -> FractalResult<()> {
        if self.hooks.len() > MAX_CUSTOM_HOOKS {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook count ({}) exceeds ceiling {MAX_CUSTOM_HOOKS}",
                self.hooks.len()
            )));
        }
        let count = u16::try_from(self.hooks.len()).map_err(|_| {
            FractalError::PolicyViolation("custom hook count overflows u16".to_owned())
        })?;
        write_u16(out, count);
        for (idx, spec) in self.hooks.iter().enumerate() {
            if self.hooks[..idx].iter().any(|prev| prev.id == spec.id) {
                return Err(err_duplicate_hook_id(&spec.id));
            }
            spec.validate()?;
            encode_single_hook(out, spec)?;
        }
        Ok(())
    }

    /// Decodes `CustomHookRegistry` from `payload` at `cursor`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on truncation, duplicate IDs, invalid enums, or unsafe specs.
    pub fn decode_binary(payload: &[u8], cursor: &mut usize) -> FractalResult<Self> {
        let count = usize::from(read_u16(payload, cursor, "custom_hook_count")?);
        if count > MAX_CUSTOM_HOOKS {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook count {count} exceeds ceiling {MAX_CUSTOM_HOOKS}"
            )));
        }
        let mut hooks: Vec<CustomHookSpec> = Vec::with_capacity(count);
        for _ in 0..count {
            let spec = decode_single_hook(payload, cursor)?;
            if hooks.iter().any(|existing| existing.id == spec.id) {
                return Err(err_duplicate_hook_id(&spec.id));
            }
            hooks.push(spec);
        }
        hooks.sort_by(|left, right| (left.priority, &left.id).cmp(&(right.priority, &right.id)));
        Ok(Self { hooks })
    }
}

#[cold]
fn err_duplicate_hook_id(hook_id: &str) -> FractalError {
    FractalError::PolicyViolation(format!(
        "duplicate custom hook id '{hook_id}' in policy registry"
    ))
}

fn encode_single_hook(out: &mut Vec<u8>, spec: &CustomHookSpec) -> FractalResult<()> {
    write_len_str(out, &spec.id)?;
    write_bool(out, spec.enabled);
    write_u8(out, spec.phase.to_u8());
    write_u8(out, spec.tier_filter.to_u8());
    write_u8(out, spec.target_audit_mask);
    write_u8(out, spec.target_projection_mask);
    write_str_list(out, &spec.target_extensions)?;
    write_u16(out, spec.priority);
    write_u32(out, spec.timeout_ms);
    write_u32(out, spec.max_output_bytes);
    write_u8(out, spec.failure_mode.to_u8());
    write_bool(out, spec.allow_no_verify_skip);
    encode_runtime(out, &spec.runtime)
}

fn decode_single_hook(payload: &[u8], cursor: &mut usize) -> FractalResult<CustomHookSpec> {
    let id = read_len_str(payload, cursor, "custom_hook_id")?;
    let enabled = read_bool(payload, cursor, "custom_hook_enabled")?;
    let phase = HookPhase::from_u8(read_u8(payload, cursor, "custom_hook_phase")?)?;
    let tier_filter =
        HookTierFilter::from_u8(read_u8(payload, cursor, "custom_hook_tier_filter")?)?;
    let target_audit_mask = read_u8(payload, cursor, "custom_hook_audit_mask")?;
    let target_projection_mask = read_u8(payload, cursor, "custom_hook_proj_mask")?;
    let target_extensions = read_str_list(payload, cursor, "custom_hook_target_extensions")?;
    let priority = read_u16(payload, cursor, "custom_hook_priority")?;
    let timeout_ms = read_u32(payload, cursor, "custom_hook_timeout_ms")?;
    let max_output_bytes = read_u32(payload, cursor, "custom_hook_max_output_bytes")?;
    let failure_mode =
        CustomHookFailureMode::from_u8(read_u8(payload, cursor, "custom_hook_failure_mode")?)?;
    let allow_no_verify_skip = read_bool(payload, cursor, "custom_hook_allow_no_verify_skip")?;
    let runtime = decode_runtime(payload, cursor)?;

    let spec = CustomHookSpec {
        id,
        enabled,
        phase,
        tier_filter,
        target_audit_mask,
        target_projection_mask,
        target_extensions,
        priority,
        timeout_ms,
        max_output_bytes,
        failure_mode,
        allow_no_verify_skip,
        runtime,
    };
    spec.validate()?;
    Ok(spec)
}

fn encode_runtime(out: &mut Vec<u8>, runtime: &CustomHookRuntime) -> FractalResult<()> {
    match runtime {
        CustomHookRuntime::InProcessDeclarative {
            kind,
            pattern,
            limit,
        } => {
            write_u8(out, RUNTIME_TAG_DECLARATIVE);
            write_u8(out, kind.to_u8());
            write_len_str(out, pattern)?;
            write_u64(out, *limit);
            Ok(())
        }
        CustomHookRuntime::ConstrainedCommand {
            program,
            args,
            pinned_path,
            pinned_sm3,
            allowed_env_keys,
        } => {
            write_u8(out, RUNTIME_TAG_CONSTRAINED_CMD);
            write_len_str(out, program)?;
            write_str_list(out, args)?;
            match (pinned_path, pinned_sm3) {
                (Some(pin_rel), Some(digest)) => {
                    write_bool(out, true);
                    write_len_str(out, pin_rel)?;
                    out.extend_from_slice(digest);
                }
                (None, None) => write_bool(out, false),
                _ => {
                    return Err(FractalError::PolicyViolation(
                        "constrained command pinned_path and pinned_sm3 must be set together"
                            .to_owned(),
                    ));
                }
            }
            write_str_list(out, allowed_env_keys)?;
            Ok(())
        }
        CustomHookRuntime::WasmReserved => {
            write_u8(out, RUNTIME_TAG_WASM_RESERVED);
            Ok(())
        }
    }
}

fn decode_runtime(payload: &[u8], cursor: &mut usize) -> FractalResult<CustomHookRuntime> {
    match read_u8(payload, cursor, "custom_hook_runtime_tag")? {
        RUNTIME_TAG_DECLARATIVE => {
            let kind =
                DeclarativeRuleKind::from_u8(read_u8(payload, cursor, "declarative_rule_kind")?)?;
            let pattern = read_len_str(payload, cursor, "declarative_rule_pattern")?;
            let limit = read_u64(payload, cursor, "declarative_rule_limit")?;
            Ok(CustomHookRuntime::InProcessDeclarative {
                kind,
                pattern,
                limit,
            })
        }
        RUNTIME_TAG_CONSTRAINED_CMD => {
            let program = read_len_str(payload, cursor, "constrained_cmd_program")?;
            let args = read_str_list(payload, cursor, "constrained_cmd_args")?;
            let has_pin = read_bool(payload, cursor, "constrained_cmd_has_sm3")?;
            let (pinned_path, pinned_sm3) = if has_pin {
                let pin_rel = read_len_str(payload, cursor, "constrained_cmd_pinned_path")?;
                let mut digest = [0u8; 32];
                for slot in &mut digest {
                    *slot = read_u8(payload, cursor, "constrained_cmd_sm3_byte")?;
                }
                (Some(pin_rel), Some(digest))
            } else {
                (None, None)
            };
            let allowed_env_keys = read_str_list(payload, cursor, "constrained_cmd_env_keys")?;
            Ok(CustomHookRuntime::ConstrainedCommand {
                program,
                args,
                pinned_path,
                pinned_sm3,
                allowed_env_keys,
            })
        }
        RUNTIME_TAG_WASM_RESERVED => Ok(CustomHookRuntime::WasmReserved),
        other => Err(FractalError::PolicyViolation(format!(
            "invalid custom hook runtime tag byte '{other}'"
        ))),
    }
}
