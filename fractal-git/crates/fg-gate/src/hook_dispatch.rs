//! Module: fg-gate::hook_dispatch — 3-Layer Fine-Grained Hook Scheduler & Declarative Engine
//! File Path: crates/fg-gate/src/hook_dispatch.rs
//! Architecture Role: Orchestrates strict three-layer execution across all 16 `HookPhase` points:
//!   - Layer 0: Unconditional non-bypassable kernel invariants (WorktreeScope, PathJail)
//!   - Layer 1: Hygiene-profiled built-in governance hooks matching `(phase, tier)`
//!   - Layer 2: Vault-registered custom hooks (`InProcessDeclarative`, `ConstrainedCommand`, `WasmReserved`)
//!
//! Dependencies & Triggers: Pure L3 gate logic; CLI injects `CustomHookExecutor` for subprocesses.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-GAT-001`: Three-layer non-bypassable hook governance
//! - `FGT-PRF-001`: Bounded deterministic hook evaluation

use std::time::Instant;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{CustomHookSpec, HookPhase};

use crate::hook::{HookContext, HookPipeline, HookVerdict};
use crate::hook_dispatch_eval::apply_phase_blocking_semantics;

#[path = "hook_dispatch_layer2.rs"]
mod layer2;

use self::layer2::evaluate_layer2_hooks;
pub use crate::hook_dispatch_eval::evaluate_declarative_hook;

/// Lightweight file metadata passed to constrained custom hooks via read-only stdin JSON.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MatchedHookFile {
    /// Repository-relative normalized path.
    pub path: String,
    /// Top-level artifact class (`source` | `doc` | `invalid`).
    pub kind: &'static str,
    /// Resolved orthogonal audit channel.
    pub audit_treatment: &'static str,
    /// Resolved orthogonal projection channel.
    pub projection_treatment: &'static str,
    /// Staged payload byte size (0 if unavailable).
    pub bytes: u64,
}

/// Telemetry entry recorded for each evaluated hook across Layers 0, 1, and 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRunRecord {
    /// Hook identifier.
    pub hook_id: String,
    /// Security precedence layer (`0` = invariant, `1` = built-in, `2` = custom).
    pub layer: u8,
    /// Resulting verdict.
    pub verdict: HookVerdict,
    /// Wall-clock duration in microseconds.
    pub duration_us: u64,
}

/// Structured outcome of a three-layer fine-grained phase dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookDispatchReport {
    /// Lifecycle phase evaluated.
    pub phase: HookPhase,
    /// Ordered per-hook execution records.
    pub records: Vec<HookRunRecord>,
    /// True when at least one blocking verdict halted the operation.
    pub blocked: bool,
    /// True when a `QuarantineAndBlock` custom hook flagged the staged slice.
    pub quarantine_requested: bool,
}

impl HookDispatchReport {
    /// Collects all formatted blocking violation strings.
    #[must_use]
    pub fn blocking_reasons(&self) -> Vec<String> {
        let mut reasons = Vec::with_capacity(self.records.len());
        for record in &self.records {
            if let Some(reason) = record.verdict.block_reason() {
                reasons.push(format_blocking_reason(record, reason));
            }
        }
        reasons
    }
}

/// Subprocess execution bridge injected by the CLI layer to keep `fg-gate` purely in-process.
pub trait CustomHookExecutor: Send + Sync {
    /// Executes one authenticated `ConstrainedCommand` hook with read-only matched file context.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError`] on fatal sandbox or container-tamper errors.
    fn execute_constrained_command(
        &self,
        spec: &CustomHookSpec,
        ctx: &HookContext<'_>,
        matched_files: &[MatchedHookFile],
    ) -> FractalResult<HookVerdict>;
}

impl HookPipeline {
    /// Evaluates Layers 0 -> 1 -> 2 for `ctx.phase` with strict non-bypassable precedence.
    ///
    /// # Errors
    ///
    /// Propagates unexpected hook I/O or execution errors.
    pub fn evaluate_phase_layered(
        &self,
        ctx: &HookContext<'_>,
        no_verify: bool,
        executor: Option<&dyn CustomHookExecutor>,
    ) -> FractalResult<HookDispatchReport> {
        let mut records = Vec::new();
        let (mut blocked, mut quarantine_requested) = (false, false);

        // Layer 0: Unconditional kernel invariants (PathJail + WorktreeScopeHook).
        for path in ctx.staged_files {
            if let Err(jail_err) = fg_core::validate_repo_relative_path(path) {
                records.push(make_path_jail_record(path, &jail_err));
                return Ok(blocked_layer0_report(ctx.phase, records));
            }
        }
        if !ctx.staged_files.is_empty() || ctx.phase == HookPhase::PreCommit {
            for hook in self.hooks_slice() {
                if hook.is_layer0_invariant() {
                    let started = Instant::now();
                    let verdict = hook.evaluate(ctx)?;
                    let is_block = !verdict.is_passing();
                    records.push(make_hook_run_record(
                        hook.id(),
                        0,
                        (verdict, elapsed_us(started)),
                    ));
                    if is_block {
                        return Ok(blocked_layer0_report(ctx.phase, records));
                    }
                }
            }
        }

        // Layer 1: Hygiene-profiled built-in hooks matching phase & tier.
        for hook in self.hooks_slice() {
            if !hook.is_layer0_invariant() && hook_matches_context(hook.as_ref(), ctx) {
                let started = Instant::now();
                let verdict = apply_phase_blocking_semantics(ctx.phase, hook.evaluate(ctx)?);
                blocked |= !verdict.is_passing();
                records.push(make_hook_run_record(
                    hook.id(),
                    1,
                    (verdict, elapsed_us(started)),
                ));
            }
        }

        // Layer 2: Vault-registered kernel-constrained custom hooks.
        if let Some(registry) = ctx.custom_hooks {
            let (l2_blocked, l2_quarantine) =
                evaluate_layer2_hooks((registry, ctx, no_verify), executor, &mut records)?;
            blocked |= l2_blocked;
            quarantine_requested |= l2_quarantine;
        }
        Ok(HookDispatchReport {
            phase: ctx.phase,
            records,
            blocked,
            quarantine_requested,
        })
    }

    /// Evaluates `ctx.phase` across all three layers and returns `Err(GateRejection)` if blocked.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::GateRejection`] carrying all blocking reasons.
    pub fn assert_phase_approved(
        &self,
        ctx: &HookContext<'_>,
        no_verify: bool,
        executor: Option<&dyn CustomHookExecutor>,
    ) -> FractalResult<HookDispatchReport> {
        let report = self.evaluate_phase_layered(ctx, no_verify, executor)?;
        if report.blocked {
            return Err(FractalError::GateRejection {
                score: 0.0,
                violations: report.blocking_reasons(),
            });
        }
        Ok(report)
    }
}

fn hook_matches_context(hook: &dyn crate::hook::FractalHook, ctx: &HookContext<'_>) -> bool {
    hook.tier() == ctx.tier
        && (hook.phase() == ctx.phase
            || (ctx.phase == HookPhase::PreCommit && hook.phase() == HookPhase::CommitMsg))
}

pub(super) fn elapsed_us(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

fn blocked_layer0_report(phase: HookPhase, records: Vec<HookRunRecord>) -> HookDispatchReport {
    HookDispatchReport {
        phase,
        records,
        blocked: true,
        quarantine_requested: false,
    }
}

pub(super) fn make_hook_run_record(
    hook_id: &str,
    layer: u8,
    outcome: (HookVerdict, u64),
) -> HookRunRecord {
    HookRunRecord {
        hook_id: hook_id.to_owned(),
        layer,
        verdict: outcome.0,
        duration_us: outcome.1,
    }
}

#[cold]
fn make_path_jail_record(path: &str, jail_err: &dyn std::fmt::Display) -> HookRunRecord {
    HookRunRecord {
        hook_id: "fgt-kernel-path-jail".to_owned(),
        layer: 0,
        verdict: HookVerdict::Block {
            reason: format!("FGT-GAT-001: Path jail violation for '{path}': {jail_err}"),
        },
        duration_us: 0,
    }
}

#[cold]
fn format_blocking_reason(record: &HookRunRecord, reason: &str) -> String {
    format!("[L{}:{}] {reason}", record.layer, record.hook_id)
}
