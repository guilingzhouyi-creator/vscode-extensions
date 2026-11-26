//! Module: taxis_cmd::custom_hook_runner — Kernel-Controlled Constrained Subprocess Hook Runner
//! File Path: src/bin/taxis_cmd/custom_hook_runner.rs
//! Architecture Role: Executes TXPF v4 authenticated `ConstrainedCommand` custom hooks under
//!   6 hard kernel constraints: zero shell expansion, SM3 pinning (pre + post TOCTOU check),
//!   sanitized environment, file-backed stdin JSON context, Win32 Job Object / POSIX pgid
//!   isolation, and cryptographic SM3 anti-mutation seals on all phases.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-GAT-001`: Kernel-controlled hook security boundary
//! - `FGT-SAF-001`: Isolated process tree cleanup on timeout

use std::path::PathBuf;
use std::time::Duration;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{
    current_unix_seconds, is_forbidden_shell_program, CustomHookRuntime, CustomHookSpec,
    LogRetentionPolicy, MAX_CUSTOM_HOOK_OUTPUT_BYTES, MAX_CUSTOM_HOOK_TIMEOUT_MS,
    MIN_CUSTOM_HOOK_TIMEOUT_MS,
};
use fg_gate::{CustomHookExecutor, HookContext, HookVerdict, MatchedHookFile};
use fg_storage::{record_structured_op, LogOutcome, LogRecordClass, StructuredOpLogRecord};

use super::custom_hook_exec::{
    capture_container_seal, has_forbidden_inline_shell_flag, interpret_hook_output,
    resolve_safe_pin_path, resolve_safe_program, run_constrained_subprocess, verify_pinned_sm3,
};

/// Structured anomaly payload emitted when a custom hook triggers a kernel security guard.
struct HookAnomalyEvent<'a> {
    hook_id: &'a str,
    rule_id: &'a str,
    phase: &'a str,
    detail: &'a str,
}

/// Kernel-controlled subprocess executor injected into `fg_gate::HookPipeline`.
pub struct ConstrainedCustomHookRunner {
    git_dir: PathBuf,
    work_root: PathBuf,
    log_retention: LogRetentionPolicy,
}

impl ConstrainedCustomHookRunner {
    /// Creates a constrained hook runner bound to `git_dir` and `work_root`.
    #[must_use]
    pub fn new(git_dir: PathBuf, work_root: PathBuf, log_retention: LogRetentionPolicy) -> Self {
        Self {
            git_dir,
            work_root,
            log_retention,
        }
    }

    fn record_hook_anomaly(&self, event: HookAnomalyEvent<'_>) {
        let _ = record_structured_op(
            &self.git_dir,
            &self.log_retention,
            StructuredOpLogRecord {
                ts_secs: current_unix_seconds(),
                op_id: fg_core::diagnostics::trace_id().to_owned(),
                cmd: format!("hook:{}", event.hook_id),
                outcome: LogOutcome::Anomaly,
                is_mutating: false,
                rule_id: Some(event.rule_id.to_owned()),
                ref_name: Some(event.phase.to_owned()),
                summary: event.detail.to_owned(),
                class: LogRecordClass::Anomaly,
            },
        );
    }

    fn fail_security(&self, scope: (&str, &str), violation: (&str, &str)) -> FractalError {
        let (hook_id, phase) = scope;
        let (rule_id, detail) = violation;
        let full_detail = if detail.starts_with(rule_id) {
            detail.to_owned()
        } else {
            format!("{rule_id}: {detail}")
        };
        self.record_hook_anomaly(HookAnomalyEvent {
            hook_id,
            rule_id,
            phase,
            detail: &full_detail,
        });
        FractalError::PolicyViolation(full_detail)
    }

    fn resolve_and_verify_pin(
        &self,
        hook_meta: (&str, &str),
        prog_ctx: (&str, &PathBuf),
        pin_spec: (Option<&str>, Option<[u8; 32]>),
    ) -> FractalResult<Option<(PathBuf, [u8; 32])>> {
        let (hook_id, phase_label) = hook_meta;
        let (program, resolved_program) = prog_ctx;
        let (pinned_path, pinned_sm3) = pin_spec;

        if pinned_path.is_some() && pinned_sm3.is_none() {
            let reason = format!(
                "FGT-SEC-HOOK-TAMPER: custom hook '{hook_id}' sets pinned_path without pinned_sm3"
            );
            return Err(
                self.fail_security((hook_id, phase_label), ("FGT-SEC-HOOK-TAMPER", &reason))
            );
        }
        let Some(expected_sm3) = pinned_sm3 else {
            return Ok(None);
        };
        let pin_target = match pinned_path {
            Some(pin_rel) => resolve_safe_pin_path(&self.work_root, pin_rel).map_err(|reason| {
                self.fail_security((hook_id, phase_label), ("FGT-SEC-HOOK-PATH", &reason))
            })?,
            None if program.contains('/') || program.contains('\\') => resolved_program.clone(),
            None => {
                let reason = format!(
                    "FGT-SEC-HOOK-TAMPER: custom hook '{hook_id}' requires explicit pinned_path for bare program '{program}'"
                );
                return Err(
                    self.fail_security((hook_id, phase_label), ("FGT-SEC-HOOK-TAMPER", &reason))
                );
            }
        };
        if let Err(reason) = verify_pinned_sm3(&pin_target, &expected_sm3) {
            return Err(
                self.fail_security((hook_id, phase_label), ("FGT-SEC-HOOK-TAMPER", &reason))
            );
        }
        Ok(Some((pin_target, expected_sm3)))
    }
}

impl CustomHookExecutor for ConstrainedCustomHookRunner {
    fn execute_constrained_command(
        &self,
        spec: &CustomHookSpec,
        ctx: &HookContext<'_>,
        matched_files: &[MatchedHookFile],
    ) -> FractalResult<HookVerdict> {
        let CustomHookRuntime::ConstrainedCommand {
            program,
            args,
            pinned_path,
            pinned_sm3,
            allowed_env_keys,
        } = &spec.runtime
        else {
            return Ok(HookVerdict::Pass);
        };
        let phase_label = ctx.phase.as_str();
        let hook_scope = (spec.id.as_str(), phase_label);

        if is_forbidden_shell_program(program)
            && (pinned_sm3.is_none() || has_forbidden_inline_shell_flag(args))
        {
            let reason = format!(
                "FGT-SEC-HOOK-SHELL: custom hook '{}' attempted forbidden shell invocation '{program}'",
                spec.id
            );
            return Err(self.fail_security(hook_scope, ("FGT-SEC-HOOK-SHELL", &reason)));
        }

        let resolved_program = resolve_safe_program(&self.work_root, program)
            .map_err(|reason| self.fail_security(hook_scope, ("FGT-SEC-HOOK-PATH", &reason)))?;
        let verified_pin = self.resolve_and_verify_pin(
            hook_scope,
            (program, &resolved_program),
            (pinned_path.as_deref(), *pinned_sm3),
        )?;

        let seal_before = capture_container_seal(&self.git_dir);
        let stdin_bytes = build_hook_stdin_payload(spec, ctx, matched_files);
        let timeout_ms = spec
            .timeout_ms
            .clamp(MIN_CUSTOM_HOOK_TIMEOUT_MS, MAX_CUSTOM_HOOK_TIMEOUT_MS);
        let max_out = spec
            .max_output_bytes
            .clamp(1024, MAX_CUSTOM_HOOK_OUTPUT_BYTES) as usize;
        let exec_outcome = run_constrained_subprocess(
            (&resolved_program, args),
            (&self.work_root, allowed_env_keys, &stdin_bytes),
            (Duration::from_millis(u64::from(timeout_ms)), max_out),
        );

        if seal_before != capture_container_seal(&self.git_dir) {
            let reason = format!(
                "FGT-SEC-HOOK-MUTATION: custom hook '{}' mutated protected .taxis state during phase '{phase_label}'",
                spec.id
            );
            return Err(self.fail_security(hook_scope, ("FGT-SEC-HOOK-MUTATION", &reason)));
        }
        if let Some((pin_target, expected_sm3)) = verified_pin {
            if let Err(reason) = verify_pinned_sm3(&pin_target, &expected_sm3) {
                return Err(self.fail_security(hook_scope, ("FGT-SEC-HOOK-TAMPER", &reason)));
            }
        }

        match exec_outcome {
            Err(spawn_err) => {
                let reason = format!(
                    "FGT-HOOK-SPAWN: custom hook '{}' failed: {spawn_err}",
                    spec.id
                );
                self.record_hook_anomaly(HookAnomalyEvent {
                    hook_id: &spec.id,
                    rule_id: "FGT-HOOK-SPAWN",
                    phase: phase_label,
                    detail: &reason,
                });
                Ok(HookVerdict::Block { reason })
            }
            Ok(outcome) if outcome.timed_out => {
                let reason = format!(
                    "FGT-HOOK-TIMEOUT: custom hook '{}' exceeded {timeout_ms}ms wall-clock budget (process tree terminated)",
                    spec.id
                );
                self.record_hook_anomaly(HookAnomalyEvent {
                    hook_id: &spec.id,
                    rule_id: "FGT-HOOK-TIMEOUT",
                    phase: phase_label,
                    detail: &reason,
                });
                Ok(HookVerdict::Block { reason })
            }
            Ok(outcome) => Ok(interpret_hook_output(&spec.id, &outcome)),
        }
    }
}

fn build_hook_stdin_payload(
    spec: &CustomHookSpec,
    ctx: &HookContext<'_>,
    matched_files: &[MatchedHookFile],
) -> Vec<u8> {
    let actor_label = match ctx.actor {
        fg_core::models::ActorIdentity::Human { username, .. } => username.as_str(),
        fg_core::models::ActorIdentity::Agent(agent) => agent.agent_uid.as_str(),
    };
    let payload = serde_json::json!({
        "schema": "taxis-hook-input/v1",
        "hook_id": spec.id,
        "phase": ctx.phase.as_str(),
        "tier": ctx.tier.name(),
        "source_ref": ctx.source_ref,
        "target_ref": ctx.target_ref,
        "actor": actor_label,
        "commit_message": ctx.commit_message,
        "matched_files": matched_files,
    });
    serde_json::to_vec(&payload).unwrap_or_default()
}
