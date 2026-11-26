//! Module: fg-gate — Automated Quality & Invariant Audit Hook
//! File Path: crates/fg-gate/src/auto_audit_hook.rs
//! Architecture Role: Static source and test hygiene inspection with explicit rejection of
//!   unsupported execution claims. Gaming diagnostics can preserve the submitted source in quarantine.
//!
//! Dependencies & Triggers: The hook pipeline currently checks path confinement; slice auditing
//!   is a separate entry point pending snapshot-backed review integration.
//! Responsibilities: Static invariant diagnostics, tautology detection, and quarantine preservation.
//!
//! Exit Semantics & Design Rationale:
//!   - Static slices cannot produce signed execution receipts or measured quality credit.
//!   - Work preservation: quarantined mutations remain retrievable via the quarantine registry.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Protocol gate facade and rule compliance
//! - `FGT-VRF-001`: TKCV formal AST invariant verifier guard
//! - `FGT-MUT-001`: IKCE blind mutation kill rate guard
//! - `FGT-TAU-001`: IKCE anti-tautology assertion guard
//! - `FGT-QRN-001`: Quarantine isolation and Bayesian credit circuit-breaker guard
//! - `FGT-STO-001`: Storage crash safety and zero work loss

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::quality_contracts::TrialMeasurement;
use fg_core::models::{
    ct_eq_bytes, current_unix_seconds, AuditIkceVerdict, AuditRecord, AuditScore, AuditTkcvVerdict,
    AuthoritySecret, UnsignedAuditRecordParams,
};
use fg_topology::refs::DiskRefStore;
use serde::{Deserialize, Serialize};

use crate::canary::{CanaryConfig, CanaryReport, KernelCanaryEngine};
use crate::credit::{
    AgentCreditController, AgentCreditScore, IsolateMutationRequest, QuarantineRegistry,
};
use crate::hook::{FractalHook, HookContext, HookTier, HookVerdict};
use crate::verifier::{KernelAstVerifier, VerifierConfig, VerifierViolation, ViolationSeverity};

/// Cryptographically verifiable audit receipt produced by `AutoAuditHook`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoAuditReceipt {
    /// Signed in-kernel telemetry audit record.
    pub record: AuditRecord,
    /// Statistical Jeffreys Beta credit evaluation.
    pub credit: AgentCreditScore,
    /// IKCE canary mutation and assertion hygiene report.
    pub canary_report: CanaryReport,
    /// Hex-encoded SM3 digest over the canonical audit record payload.
    pub receipt_digest: String,
}

impl AutoAuditReceipt {
    /// Unpacks the receipt into its underlying audit record and credit score tuple.
    #[must_use]
    pub fn into_parts(self) -> (AuditRecord, AgentCreditScore) {
        (self.record, self.credit)
    }

    /// Verifies that `receipt_digest` matches the SM3 digest of `record.canonical_payload()` in constant time.
    #[must_use]
    pub fn verify_digest(&self) -> bool {
        let expected = compute_payload_sm3_hex(&self.record.canonical_payload());
        ct_eq_bytes(expected.as_bytes(), self.receipt_digest.as_bytes())
    }
}

/// Automated in-kernel audit hook integrating TKCV, IKCE, and dynamic credit governance.
pub struct AutoAuditHook {
    tier: HookTier,
    verifier: KernelAstVerifier,
    canary: KernelCanaryEngine,
    credit_controller: AgentCreditController,
    quarantine_dir: Option<PathBuf>,
    telemetry_store: Option<Arc<DiskRefStore>>,
    authority_secret: Option<AuthoritySecret>,
    require_external_runner: bool,
    enforce_credit_threshold: bool,
}

impl AutoAuditHook {
    /// Creates a new `AutoAuditHook` for the designated tier with default configurations.
    pub fn new(tier: HookTier) -> Self {
        Self {
            tier,
            verifier: KernelAstVerifier::new(VerifierConfig::default()),
            canary: KernelCanaryEngine::new(CanaryConfig::default()),
            credit_controller: AgentCreditController::default(),
            quarantine_dir: None,
            telemetry_store: None,
            authority_secret: None,
            require_external_runner: false,
            enforce_credit_threshold: false,
        }
    }

    /// Configures a custom [`AgentCreditController`] and enforces its `min_credit_threshold`.
    #[must_use]
    pub fn with_credit_controller(mut self, credit_controller: AgentCreditController) -> Self {
        self.credit_controller = credit_controller;
        self.enforce_credit_threshold = true;
        self
    }

    /// Configures the minimum Jeffreys posterior credit threshold and enforces it during audits.
    #[must_use]
    pub fn with_min_credit_threshold(mut self, min_credit_threshold: f64) -> Self {
        self.credit_controller = AgentCreditController::new(min_credit_threshold);
        self.enforce_credit_threshold = true;
        self
    }

    /// Configures whether an external test runner is strictly required when probe kill rate is absent.
    #[must_use]
    pub const fn with_require_external_runner(mut self, required: bool) -> Self {
        self.require_external_runner = required;
        self
    }

    /// Replaces the canary engine instance (e.g., with an execution adapter).
    #[must_use]
    pub fn with_canary_engine(mut self, canary: KernelCanaryEngine) -> Self {
        self.canary = canary;
        self
    }

    /// Sets the quarantine directory for isolating rejected/gaming mutations.
    #[must_use]
    pub fn with_quarantine_dir(mut self, path: impl AsRef<Path>) -> Self {
        self.quarantine_dir = Some(path.as_ref().to_path_buf());
        self
    }

    /// Attaches an authority secret for signing telemetry audit records.
    #[must_use]
    pub fn with_authority_secret(mut self, secret: AuthoritySecret) -> Self {
        self.authority_secret = Some(secret);
        self
    }

    /// Attaches a ref store for persisting telemetry records.
    #[must_use]
    pub fn with_telemetry_store(mut self, store: Arc<DiskRefStore>) -> Self {
        self.telemetry_store = Some(store);
        self
    }

    /// Directly audits source code and test code slices in-memory and issues a verifiable receipt.
    pub fn audit_source_and_test(
        &self,
        rel_path: &str,
        source_code: &str,
        test_code: &str,
        actor_name: &str,
    ) -> FractalResult<AutoAuditReceipt> {
        let verifier_violations = self.verifier.verify_source_slice(rel_path, source_code);
        let (mut block_summary, transient_allocs) = collect_verifier_blocks(&verifier_violations);

        let canary_report = self.canary.evaluate_slice(source_code, test_code);
        let canary_gaming =
            !canary_report.static_hygiene_passed && canary_report.tautological_assert_count > 0;
        append_canary_blocks(&canary_report, &mut block_summary);
        let mut trampoline_gaming = false;
        if !crate::audit_engine::rule_registry::is_test_or_fixture_path(rel_path) {
            let before_len = block_summary.len();
            append_trampoline_chain_blocks(rel_path, source_code.as_bytes(), &mut block_summary);
            trampoline_gaming = block_summary.len() > before_len;
        }
        let gaming_detected = canary_gaming || trampoline_gaming;

        if !block_summary.is_empty() {
            if let Some(quarantine_dir) = self.quarantine_dir.as_ref().filter(|_| gaming_detected) {
                QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
                    quarantine_dir,
                    project_id: "taxis",
                    agent_id: actor_name,
                    rel_path,
                    file_uid: None,
                    patch_or_content: source_code,
                    reason: "BLOCK_GAMING_DETECTED: static tautological assertion intercepted",
                    current_time: current_unix_seconds().max(0) as u64,
                    nonce: 0,
                })?;
            }
            return Err(FractalError::PolicyViolation(block_summary));
        }

        let (passed_trials, total_trials) = match &canary_report.mutation_trials {
            TrialMeasurement::MeasuredTrials(trials) => {
                (trials.value.passed as usize, trials.value.total as usize)
            }
            TrialMeasurement::FailedMeasurement(failure) => {
                return Err(FractalError::ReviewUnavailable {
                    reason: format!("{}: {}", failure.error.code, failure.error.message),
                });
            }
            _ if self.require_external_runner => {
                return Err(FractalError::ReviewUnavailable {
                    reason: "mutation execution evidence is required".into(),
                });
            }
            _ => (0, 0),
        };
        let credit =
            self.credit_controller
                .compute_credit(passed_trials, total_trials, gaming_detected);

        if self.enforce_credit_threshold || self.require_external_runner {
            let fallback_dir = self
                .quarantine_dir
                .as_deref()
                .unwrap_or_else(|| Path::new("."));
            self.credit_controller.assert_credit_or_quarantine(
                crate::credit::QuarantineRequestParams {
                    credit: &credit,
                    quarantine_dir: fallback_dir,
                    agent_id: actor_name,
                    project_id: "taxis",
                    rel_path,
                    patch_or_content: source_code,
                    now_secs: current_unix_seconds().max(0) as u64,
                },
            )?;
        }

        let record = self.build_signed_record(
            (rel_path, actor_name),
            (transient_allocs, verifier_violations.len()),
            (&canary_report, &credit),
        );
        let receipt_digest = compute_payload_sm3_hex(&record.canonical_payload());

        Ok(AutoAuditReceipt {
            record,
            credit,
            canary_report,
            receipt_digest,
        })
    }

    /// Constructs and optionally signs an `AuditRecord` from verified TKCV/IKCE outcomes.
    fn build_signed_record(
        &self,
        ident: (&str, &str),
        tkcv_counts: (usize, usize),
        outcomes: (&CanaryReport, &AgentCreditScore),
    ) -> AuditRecord {
        let (rel_path, actor_name) = ident;
        let (transient_allocs, total_violations) = tkcv_counts;
        let (canary_report, credit) = outcomes;
        let timestamp_secs = current_unix_seconds().max(0) as u64;
        let mut record = AuditRecord::new_unsigned(UnsignedAuditRecordParams {
            t: timestamp_secs,
            clk: 1,
            rev: "00000001".into(),
            prev: "00000000".into(),
            actor: actor_name.to_string(),
            mod_id: extract_module_id(rel_path),
            tkcv: AuditTkcvVerdict {
                cfg: true,
                alloc: transient_allocs as u32,
                viol: total_violations as u32,
            },
            ikce: AuditIkceVerdict {
                mut_kill: canary_report.kill_rate.map(|rate| rate as f32),
                roundtrip: false,
                taut: canary_report.tautological_assert_count as u32,
            },
            score: AuditScore {
                net: 0.0,
                cred: (credit.posterior_mean * 100.0) as f32,
                ci_lo: credit.credible_interval_lower as f32,
                d_norm: 0.0,
                quar: false,
                turn: 0.0,
            },
        });
        if let Some(ref secret) = self.authority_secret {
            record.sign(secret);
        }
        record
    }
}

impl FractalHook for AutoAuditHook {
    fn id(&self) -> &'static str {
        "fgt-hook-auto-audit"
    }

    fn tier(&self) -> HookTier {
        self.tier
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        if ctx.staged_files.is_empty() {
            return Ok(HookVerdict::Pass);
        }
        let caps = ctx.effective_hygiene();
        let default_tax = fg_core::models::FileTaxonomyPolicy::default();
        let taxonomy = ctx.taxonomy.unwrap_or(&default_tax);

        for path in ctx.staged_files {
            if let Some(reason) = self.inspect_staged_path(path, (taxonomy, caps), ctx) {
                return Ok(HookVerdict::Block { reason });
            }
        }

        Ok(HookVerdict::Pass)
    }
}

impl AutoAuditHook {
    /// Inspects a staged path for Path Jail confinement and taxonomy-routed audit checks.
    fn inspect_staged_path(
        &self,
        path: &str,
        policy_pair: (
            &fg_core::models::FileTaxonomyPolicy,
            fg_core::models::HygieneCapabilities,
        ),
        ctx: &HookContext<'_>,
    ) -> Option<String> {
        let (taxonomy, caps) = policy_pair;
        if let Some(jail_violation) = self.verifier.verify_path_jail(path) {
            return Some(format!(
                "[{}] {}",
                jail_violation.rule_id, jail_violation.message
            ));
        }
        if crate::audit_engine::rule_registry::is_test_or_fixture_path(path) {
            return None;
        }
        let is_binary_hint = ctx
            .staged_blobs
            .and_then(|blobs| blobs.get(path))
            .is_some_and(|raw| raw.iter().take(8000).any(|&b| b == 0));
        let resolved = taxonomy.classify_for_hygiene(path, is_binary_hint, caps);
        if resolved.audit_treatment == fg_core::models::AuditTreatment::Exempt {
            return None;
        }
        let needs_content = match resolved.audit_treatment {
            fg_core::models::AuditTreatment::Exempt => false,
            fg_core::models::AuditTreatment::BinaryBounded => resolved.max_file_bytes > 0,
            fg_core::models::AuditTreatment::SecretAndConflict
            | fg_core::models::AuditTreatment::TextEloc => caps.secret_scan(),
            fg_core::models::AuditTreatment::AstDeep => caps.ast_deep_audit() || caps.secret_scan(),
        };
        if !needs_content {
            return None;
        }
        if let Some(blobs) = ctx.staged_blobs {
            let raw_bytes = blobs.get(path)?;
            return self.audit_by_treatment(path, raw_bytes, resolved, caps);
        }
        let file_path = match ctx.work_root {
            Some(root) => match fg_core::safe_join(root, path) {
                Ok(safe) => safe,
                Err(jail_err) => {
                    return Some(format!("[GUARD-JAIL-001] {jail_err}"));
                }
            },
            None => Path::new(path).to_path_buf(),
        };
        if !file_path.exists() {
            return Some(format!(
                "[FGT-GAT-001] Staged path '{path}' does not exist on disk"
            ));
        }
        if !file_path.is_file() {
            return Some(format!(
                "[FGT-GAT-001] Staged path '{path}' is not a regular file"
            ));
        }
        let raw_bytes = match std::fs::read(&file_path) {
            Ok(bytes) => bytes,
            Err(err) => {
                return Some(format!(
                    "[FGT-GAT-001] Failed to read staged file '{path}': {err}"
                ));
            }
        };
        self.audit_by_treatment(path, &raw_bytes, resolved, caps)
    }

    fn audit_by_treatment(
        &self,
        path: &str,
        raw_bytes: &[u8],
        resolved: fg_core::models::ResolvedFilePolicy,
        caps: fg_core::models::HygieneCapabilities,
    ) -> Option<String> {
        match resolved.audit_treatment {
            fg_core::models::AuditTreatment::Exempt => None,
            fg_core::models::AuditTreatment::BinaryBounded => {
                let len = raw_bytes.len() as u64;
                if resolved.max_file_bytes > 0 && len > resolved.max_file_bytes {
                    Some(format!(
                        "[FGT-POL-001] Staged binary artifact '{path}' ({len} B) exceeds ceiling ({} B)",
                        resolved.max_file_bytes
                    ))
                } else {
                    None
                }
            }
            fg_core::models::AuditTreatment::SecretAndConflict
            | fg_core::models::AuditTreatment::TextEloc => {
                if caps.secret_scan() {
                    audit_config_text_secrets(path, raw_bytes)
                } else {
                    None
                }
            }
            fg_core::models::AuditTreatment::AstDeep => {
                if caps.ast_deep_audit() {
                    self.audit_utf8_source_slice(path, raw_bytes, caps)
                } else if caps.secret_scan() {
                    audit_config_text_secrets(path, raw_bytes)
                } else {
                    None
                }
            }
        }
    }

    fn audit_utf8_source_slice(
        &self,
        path: &str,
        raw_bytes: &[u8],
        caps: fg_core::models::HygieneCapabilities,
    ) -> Option<String> {
        let Ok(source_code) = std::str::from_utf8(raw_bytes) else {
            return Some(format!(
                "[FGT-GAT-001] Staged file '{path}' contains invalid UTF-8"
            ));
        };
        let violations = self.verifier.verify_source_slice(path, source_code);
        let (mut summary, _) = collect_verifier_blocks_for_caps(&violations, caps);
        if !crate::audit_engine::rule_registry::is_test_or_fixture_path(path) {
            if caps.secret_scan() {
                for (line, reason) in crate::audit_engine::scan_content_secrets(source_code) {
                    if !summary.is_empty() {
                        summary.push_str("; ");
                    }
                    let _ = write!(summary, "[HC-SECRET] {path}:{line}: {reason}");
                }
            }
            for (line, rule_id, message) in
                crate::audit_engine::scan_destructive_taint(path, source_code)
            {
                if !summary.is_empty() {
                    summary.push_str("; ");
                }
                let _ = write!(summary, "[{rule_id}] {path}:{line}: {message}");
            }
            if caps.trampoline_guard() {
                append_trampoline_chain_blocks(path, raw_bytes, &mut summary);
            }
        }
        (!summary.is_empty()).then_some(summary)
    }
}

fn append_trampoline_chain_blocks(path: &str, raw_bytes: &[u8], summary: &mut String) {
    use crate::audit_engine::{analyze_polyglot_slice, SnapshotFileSlice, SourceLanguage};

    let language = SourceLanguage::detect(path);
    let slice = SnapshotFileSlice {
        rel_path: path,
        content: raw_bytes,
    };
    match language {
        SourceLanguage::TypeScript =>
        {
            #[cfg(feature = "ast-gate")]
            match crate::audit_engine::analyze_typescript_ast(&slice) {
                Ok(analysis) => {
                    collect_blocking_trampoline_findings(path, &analysis.findings, summary)
                }
                Err(err) => append_trampoline_eval_error(path, &err, summary),
            }
        }
        SourceLanguage::Rust =>
        {
            #[cfg(feature = "ast-gate")]
            match analyze_polyglot_slice(&slice, language) {
                Ok(analysis) => {
                    collect_blocking_trampoline_findings(path, &analysis.findings, summary)
                }
                Err(err) => append_trampoline_eval_error(path, &err, summary),
            }
        }
        SourceLanguage::Go | SourceLanguage::Python | SourceLanguage::GdScript => {
            match analyze_polyglot_slice(&slice, language) {
                Ok(analysis) => {
                    collect_blocking_trampoline_findings(path, &analysis.findings, summary)
                }
                Err(err) => append_trampoline_eval_error(path, &err, summary),
            }
        }
        SourceLanguage::Shell | SourceLanguage::Other => {}
    }
}

fn collect_blocking_trampoline_findings(
    path: &str,
    findings: &[crate::audit_engine::AuditFinding],
    summary: &mut String,
) {
    for finding in findings {
        if finding.severity == crate::audit_engine::AuditSeverity::Error
            && matches!(
                finding.rule_id.as_str(),
                "HYG-WRAP-001" | "HYG-WRAP-002" | "GOV-GAM-001"
            )
        {
            if !summary.is_empty() {
                summary.push_str("; ");
            }
            let _ = write!(
                summary,
                "[{}] {}:{}: {}",
                finding.rule_id, path, finding.line, finding.message
            );
        }
    }
}

fn append_trampoline_eval_error(path: &str, err: &FractalError, summary: &mut String) {
    if !summary.is_empty() {
        summary.push_str("; ");
    }
    let _ = write!(
        summary,
        "[GOV-GAM-001] {path}:1: trampoline audit failed closed: {err}"
    );
}

fn audit_config_text_secrets(path: &str, raw_bytes: &[u8]) -> Option<String> {
    if raw_bytes.iter().take(8000).any(|&b| b == 0) {
        return Some(format!(
            "[FGT-GAT-001] Staged text/config '{path}' contains unexpected NUL byte (use BinaryBounded treatment for binaries)"
        ));
    }
    let Ok(text) = std::str::from_utf8(raw_bytes) else {
        return Some(format!(
            "[FGT-GAT-001] Staged config '{path}' contains invalid UTF-8"
        ));
    };
    let mut summary = String::new();
    for (line, reason) in crate::audit_engine::scan_content_secrets(text) {
        if !summary.is_empty() {
            summary.push_str("; ");
        }
        let _ = write!(summary, "[HC-SECRET] {path}:{line}: {reason}");
    }
    (!summary.is_empty()).then_some(summary)
}

/// Returns true when `path` requires content auditing under `taxonomy` and `hygiene`.
#[must_use]
pub fn is_auditable_or_secret_path_with(
    path: &str,
    taxonomy: &fg_core::models::FileTaxonomyPolicy,
    hygiene: fg_core::models::HygieneCapabilities,
) -> bool {
    let resolved = taxonomy.classify_for_hygiene(path, false, hygiene);
    matches!(
        resolved.audit_treatment,
        fg_core::models::AuditTreatment::AstDeep
            | fg_core::models::AuditTreatment::TextEloc
            | fg_core::models::AuditTreatment::SecretAndConflict
    )
}

/// Returns true when `path` is AST-auditable source code or a secret-scannable config file
/// under compiled strict defaults.
#[must_use]
pub fn is_auditable_or_secret_path(path: &str) -> bool {
    let default_tax = fg_core::models::FileTaxonomyPolicy::default();
    let strict_caps = fg_core::models::HygieneProfile::Strict.default_capabilities();
    is_auditable_or_secret_path_with(path, &default_tax, strict_caps)
}

/// Collects blocking TKCV violations filtered by active [`fg_core::models::HygieneCapabilities`].
fn collect_verifier_blocks_for_caps(
    violations: &[VerifierViolation],
    caps: fg_core::models::HygieneCapabilities,
) -> (String, usize) {
    let mut summary = String::with_capacity(256);
    let mut transient_allocs = 0usize;
    for v in violations {
        if v.severity == ViolationSeverity::Block {
            let is_loop_alloc = v.rule_id == "FGT-PRF-001" || v.rule_id == "ADV-PRF-002";
            if is_loop_alloc && !caps.loop_alloc_guard() {
                continue;
            }
            if !summary.is_empty() {
                summary.push_str("; ");
            }
            let _ = write!(
                summary,
                "[{}] {}:{}: {}",
                v.rule_id, v.file, v.line, v.message
            );
            transient_allocs += usize::from(is_loop_alloc);
        }
    }
    (summary, transient_allocs)
}

/// Collects blocking TKCV violations into one pre-allocated summary buffer without loop formatting.
fn collect_verifier_blocks(violations: &[VerifierViolation]) -> (String, usize) {
    collect_verifier_blocks_for_caps(
        violations,
        fg_core::models::HygieneProfile::Strict.default_capabilities(),
    )
}

/// Appends blocking IKCE canary violations into `summary`.
fn append_canary_blocks(canary_report: &CanaryReport, summary: &mut String) {
    for v in &canary_report.violations {
        let tag = if v.contains("FGT-TAU-001") {
            "FGT-TAU-001"
        } else {
            "FGT-MUT-001"
        };
        if !summary.is_empty() {
            summary.push_str("; ");
        }
        let _ = write!(summary, "[{tag}] [IKCE] {v}");
    }
}

/// Extracts a concise domain module identifier from a repository-relative path.
fn extract_module_id(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut parts = normalized.split('/');
    let first = parts.next().unwrap_or("root");
    let chosen = if first == "crates" {
        parts.next().unwrap_or(first)
    } else {
        first
    };
    if chosen.is_empty() {
        "root".into()
    } else {
        chosen.to_string()
    }
}

/// Computes the lowercase hex SM3 digest over a canonical audit payload.
fn compute_payload_sm3_hex(payload: &str) -> String {
    let digest = fg_core::crypto::sm3_hash(payload.as_bytes());
    fg_core::models::hex::encode_hex(&digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_audit_hook_evaluates_clean_code() {
        let secret = AuthoritySecret::from_bytes(&[0x42; 32]).unwrap();
        let hook = AutoAuditHook::new(HookTier::SubToCard).with_authority_secret(secret.clone());

        let source = "pub fn safe_calc(val: u32) -> u32 {\n    val * 2\n}\n";
        let tests = "#[test]\nfn test_safe_calc() {\n    assert_eq!(safe_calc(10), 20);\n    assert_eq!(safe_calc(0), 0);\n}\n";

        let receipt = hook
            .audit_source_and_test("crates/fg-gate/calc.rs", source, tests, "agent-01")
            .expect("clean static inspection should produce a verifiable receipt");
        assert!(receipt.verify_digest());
        assert_eq!(receipt.record.actor, "agent-01");
        assert_eq!(receipt.record.mod_id, "fg-gate");
        assert!(receipt.record.verify_signature(&secret));
        assert_eq!(receipt.credit.total_trials, 0);
        assert_eq!(receipt.credit.passed_trials, 0);
        assert_eq!(receipt.credit.posterior_mean, 0.5);
        assert_eq!(receipt.canary_report.kill_rate, None);
        let strict = hook.with_require_external_runner(true);
        assert!(matches!(
            strict.audit_source_and_test("crates/fg-gate/calc.rs", source, tests, "agent-01"),
            Err(FractalError::ReviewUnavailable { .. })
        ));
    }

    #[test]
    fn verified_runner_trials_use_the_observed_denominator() {
        use fg_core::models::quality_contracts::{
            MeasuredTrials, MeasuredTrialsStatus, Provenance, ProvenanceSource, TrialCounts,
        };

        let source = "pub fn bounded(value: i32) -> bool {\n    let lower = value > 0;\n    let upper = value < 5;\n    lower && upper\n}\n";
        let hook = AutoAuditHook::new(HookTier::SubToCard)
            .with_canary_engine(
                KernelCanaryEngine::new(CanaryConfig::default()).with_mutation_runner(Arc::new(
                    |_, _, candidates| {
                        assert!(candidates.len() > 1);
                        TrialMeasurement::MeasuredTrials(MeasuredTrials {
                            status: MeasuredTrialsStatus::Measured,
                            value: TrialCounts {
                                passed: 1,
                                total: 1,
                            },
                            provenance: Provenance {
                                source: ProvenanceSource::MutationExecution,
                                sample_ids: vec![format!("mutation-{}", candidates[0].id)],
                            },
                        })
                    },
                )),
            )
            .with_require_external_runner(true);
        let receipt = hook
            .audit_source_and_test("src/bounded.rs", source, "", "agent-01")
            .expect("a single observed trial is sufficient for this policy");
        assert_eq!(receipt.credit.total_trials, 1);
        assert_eq!(receipt.credit.passed_trials, 1);
        assert_eq!(receipt.credit.posterior_mean, 0.75);
        assert_eq!(receipt.record.ikce.mut_kill, Some(1.0));
    }

    #[test]
    fn test_auto_audit_hook_blocks_and_quarantines_gaming() {
        let quarantine_test_dir = std::path::PathBuf::from("target/test_tmp/auto_audit_quarantine");
        let _ = std::fs::remove_dir_all(&quarantine_test_dir);
        std::fs::create_dir_all(&quarantine_test_dir).unwrap();

        let hook =
            AutoAuditHook::new(HookTier::SubToCard).with_quarantine_dir(&quarantine_test_dir);

        let source = r#"
            pub fn tricky_calc(val: u32) -> u32 {
                val + 1
            }
        "#;
        let tautology_tests = r#"
            #[test]
            fn test_tricky() {
                assert!(true);
            }
        "#;

        let audit_result = hook.audit_source_and_test(
            "crates/fg-gate/tricky.rs",
            source,
            tautology_tests,
            "agent-gaming",
        );

        assert!(audit_result.is_err());
        let rejection_error = audit_result.err().unwrap();
        match rejection_error {
            FractalError::PolicyViolation(reason) => {
                assert!(reason.contains("IKCE"));
            }
            _ => panic!("Expected PolicyViolation"),
        }
    }

    #[test]
    fn staged_path_fails_closed_on_missing_and_non_utf8_files() {
        let dir = crate::test_support::TempDir::new().expect("temp dir");
        let missing = dir.path().join("missing.rs");
        let invalid_utf8 = dir.path().join("binary.rs");
        std::fs::write(&invalid_utf8, [0xffu8, 0xfe, 0x00]).expect("write invalid utf8");

        let actor = fg_core::models::ActorIdentity::unverified_human("Op", "op@internal");
        let policy = fg_core::models::TaxisPolicy::strict_default();
        let hook = AutoAuditHook::new(HookTier::SubToCard);

        let missing_files = vec![missing.to_string_lossy().into_owned()];
        let ctx_missing = HookContext {
            phase: fg_core::models::HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
            target_ref: "refs/fractal/cell/c1/card/k1/main",
            actor: &actor,
            policy: &policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &missing_files,
            commit_message: None,
            work_root: None,
            staged_blobs: None,
        };
        assert!(!hook.evaluate(&ctx_missing).expect("eval").is_passing());

        let bad_utf8_files = vec![invalid_utf8.to_string_lossy().into_owned()];
        let ctx_utf8 = HookContext {
            staged_files: &bad_utf8_files,
            ..ctx_missing
        };
        assert!(!hook.evaluate(&ctx_utf8).expect("eval").is_passing());
    }

    #[test]
    fn min_credit_threshold_is_enforced_when_configured() {
        let hook = AutoAuditHook::new(HookTier::SubToCard).with_min_credit_threshold(0.80);
        let source = "pub fn safe_calc(val: u32) -> u32 {\n    val * 2\n}\n";
        let tests = "#[test]\nfn test_safe_calc() {\n    assert_eq!(safe_calc(10), 20);\n}\n";
        let err = hook
            .audit_source_and_test("crates/fg-gate/calc.rs", source, tests, "agent-01")
            .expect_err("0 trials yields posterior mean 0.50 < 0.80");
        assert!(matches!(err, FractalError::GateRejection { .. }));
    }

    #[test]
    fn auto_audit_hook_exempts_test_files_from_loop_alloc_while_keeping_path_jail() {
        let actor = fg_core::models::ActorIdentity::unverified_human("Op", "op@internal");
        let policy = fg_core::models::TaxisPolicy::strict_default();
        let hook = AutoAuditHook::new(HookTier::SubToCard);

        let allowed = vec!["crates/fg-demo/src/helper_tests.rs".to_owned()];
        let ctx_ok = HookContext {
            phase: fg_core::models::HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
            target_ref: "refs/fractal/cell/c1/card/k1/main",
            actor: &actor,
            policy: &policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &allowed,
            commit_message: None,
            work_root: None,
            staged_blobs: None,
        };
        assert!(hook.evaluate(&ctx_ok).expect("eval").is_passing());

        let prod_violations = hook.verifier.verify_source_slice(
            "crates/fg-demo/src/hot.rs",
            "pub fn hot() {\n    for i in 0..2 {\n        let s = i.to_string();\n        let _ = s;\n    }\n}\n",
        );
        assert!(prod_violations.iter().any(|v| v.rule_id == "FGT-PRF-001"));

        let escaped = vec!["crates/../outside_tests.rs".to_owned()];
        let ctx_jail = HookContext {
            staged_files: &escaped,
            ..ctx_ok
        };
        assert!(!hook.evaluate(&ctx_jail).expect("eval").is_passing());
    }

    #[cfg(feature = "ast-gate")]
    #[test]
    fn auto_audit_hook_blocks_jump_chain_and_allows_trait_facade() {
        use std::collections::BTreeMap;

        let actor = fg_core::models::ActorIdentity::unverified_human("Op", "op@internal");
        let policy = fg_core::models::TaxisPolicy::strict_default();
        let hook = AutoAuditHook::new(HookTier::SubToCard);

        let jump_chain = concat!(
            "/// Hop A\npub fn hop_a(x: i32) -> i32 {\n    hop_b(x)\n}\n",
            "fn hop_b(x: i32) -> i32 {\n    hop_c(x)\n}\n",
            "fn hop_c(x: i32) -> i32 {\n    if x > 0 { x + 1 } else { 0 }\n}\n",
        );
        let files_bad = vec!["crates/fg-demo/src/chain.rs".to_owned()];
        let mut blobs_bad = BTreeMap::new();
        blobs_bad.insert(files_bad[0].clone(), jump_chain.as_bytes().to_vec());
        let ctx_bad = HookContext {
            phase: fg_core::models::HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
            target_ref: "refs/fractal/cell/c1/card/k1/main",
            actor: &actor,
            policy: &policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &files_bad,
            commit_message: None,
            work_root: None,
            staged_blobs: Some(&blobs_bad),
        };
        let verdict_bad = hook.evaluate(&ctx_bad).expect("eval");
        assert!(!verdict_bad.is_passing());
        let reason = format!("{verdict_bad:?}");
        assert!(reason.contains("HYG-WRAP-002") || reason.contains("GOV-GAM-001"));

        let valid_facade = concat!(
            "/// Inner\npub struct Inner;\n",
            "impl Inner {\n    /// Compute\n    pub fn compute(&self, x: i32) -> i32 { x + 1 }\n}\n",
            "/// Facade\npub struct Facade { inner: Inner }\n",
            "impl Facade {\n    /// Forward\n    pub fn compute(&self, x: i32) -> i32 { self.inner.compute(x) }\n}\n",
            "impl Default for Inner { fn default() -> Self { Self } }\n",
        );
        let files_ok = vec!["crates/fg-demo/src/facade.rs".to_owned()];
        let mut blobs_ok = BTreeMap::new();
        blobs_ok.insert(files_ok[0].clone(), valid_facade.as_bytes().to_vec());
        let ctx_ok = HookContext {
            staged_files: &files_ok,
            staged_blobs: Some(&blobs_ok),
            ..ctx_bad
        };
        assert!(hook.evaluate(&ctx_ok).expect("eval").is_passing());
    }
}
