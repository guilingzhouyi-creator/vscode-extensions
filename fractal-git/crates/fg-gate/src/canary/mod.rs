//! Module: fg-gate — Inline Kernel Canary Engine (IKCE)
//! File Path: crates/fg-gate/src/canary/mod.rs
//! Architecture Role: Static mutation-candidate generation and test hygiene inspection.
//!   Candidate names and assertion tokens are diagnostics, not proof that tests executed.
//!
//! Dependencies & Triggers: Consumed by the slice entry point of `AutoAuditHook`.
//! Responsibilities:
//!   - Text-based mutation candidates (comparison inversion, boolean flip, boundary shifts).
//!   - Tautological assertion interception (`assert!(true)`, `assert_eq!(x, x)`, etc.).
//!   - Explicitly absent execution metrics until a real runner supplies trial evidence.
//!
//! Exit Semantics & Design Rationale:
//!   - In-memory static inspection does not execute submitted code or tests.
//!   - Static hygiene success cannot satisfy a policy requiring measured mutation results.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Protocol gate facade and rule compliance
//! - `FGT-MUT-001`: In-Kernel Canary Engine (IKCE) blind mutation kill rate guard
//! - `FGT-TAU-001`: In-Kernel Canary Engine (IKCE) anti-tautology guard
//! - `RCFG-RULE-DRIFT`: Rule drift prevention

use std::{collections::HashSet, sync::Arc};

use fg_core::models::quality_contracts::{
    FailedMeasurement, FailedMeasurementStatus, ProvenanceSource, ReviewFailure, TrialMeasurement,
    Unmeasured, UnmeasuredStatus,
};
use serde::{Deserialize, Serialize};

/// Trusted execution adapter for the exact source, tests, and proposed mutation candidates.
/// The adapter verifies baseline success and binds each sample ID to an executed mutant.
pub type MutationRunner =
    Arc<dyn Fn(&str, &str, &[MutantDescriptor]) -> TrialMeasurement + Send + Sync>;

/// Classification of synthetic micro-mutations injected into candidate source code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MutationKind {
    /// Relational operator inversion (e.g. `>` -> `<=`, `==` -> `!=`).
    OperatorInversion,
    /// Boolean literal inversion (e.g. `true` -> `false`).
    BooleanFlip,
    /// Numerical off-by-one boundary shift (e.g. `+ 1` -> `- 1`).
    BoundaryShift,
    /// Tautological assertion detection in test code (e.g. `assert!(true)`).
    TautologicalAssert,
}

/// Description of an individual synthesized micro-mutant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantDescriptor {
    /// Sequential index of the mutant.
    pub id: usize,
    /// Source line number where mutation was synthesized.
    pub line: usize,
    /// Type of mutation.
    pub kind: MutationKind,
    /// Enclosing function name if detected.
    pub enclosing_fn: Option<String>,
    /// Original line snippet before mutation.
    pub original_snippet: String,
    /// Mutated line snippet.
    pub mutated_snippet: String,
}

/// Configuration parameters for `KernelCanaryEngine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanaryConfig {
    /// Minimum acceptable mutant kill rate (default: 0.60).
    pub min_kill_rate: f64,
    /// Maximum number of synthetic mutants evaluated per source slice (default: 25).
    pub max_mutants_per_slice: usize,
    /// Whether to strictly block tautological assertions (default: true).
    pub reject_tautological_assertions: bool,
}

impl Default for CanaryConfig {
    fn default() -> Self {
        Self {
            min_kill_rate: 0.60,
            max_mutants_per_slice: 25,
            reject_tautological_assertions: true,
        }
    }
}

/// Comprehensive report produced by `KernelCanaryEngine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanaryReport {
    /// Total number of valid mutants synthesized.
    pub total_mutants: usize,
    /// Number of mutants killed by an executed test suite; absent for static inspection.
    pub killed_mutants: Option<usize>,
    /// Measured kill rate; absent until a runner supplies actual trial results.
    pub kill_rate: Option<f64>,
    /// Number of tautological assertions detected in test code.
    pub tautological_assert_count: usize,
    /// Diagnostic violation explanations.
    pub violations: Vec<String>,
    /// Whether static hygiene checks passed; grants no execution or merge authority.
    pub static_hygiene_passed: bool,
    /// Execution counts and provenance, or the reason the measurement is unavailable.
    #[serde(default = "no_execution_evidence")]
    pub mutation_trials: TrialMeasurement,
}

/// Inline Kernel Canary Engine (IKCE) inspects test hygiene and consumes runner measurements.
#[derive(Clone)]
pub struct KernelCanaryEngine {
    config: CanaryConfig,
    runner: Option<MutationRunner>,
}

impl std::fmt::Debug for KernelCanaryEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelCanaryEngine")
            .field("config", &self.config)
            .field("has_mutation_runner", &self.runner.is_some())
            .finish()
    }
}

/// Backward-compatible alias for [`KernelCanaryEngine`].
pub type ShadowCanaryEngine = KernelCanaryEngine;

impl KernelCanaryEngine {
    /// Creates a new canary engine instance with the given configuration.
    pub const fn new(config: CanaryConfig) -> Self {
        Self {
            config,
            runner: None,
        }
    }

    /// Attaches an execution adapter that reports trial counts with sample identities.
    #[must_use]
    pub fn with_mutation_runner(mut self, runner: MutationRunner) -> Self {
        self.runner = Some(runner);
        self
    }

    /// Inspects static test hygiene and evaluates mutations when a runner is available.
    pub fn evaluate_slice(&self, source_code: &str, test_code: &str) -> CanaryReport {
        let mut violations = Vec::new();

        // 1. Detect tautological/empty assertions in tests
        let tautologies = self.detect_tautological_assertions(test_code);
        let tautology_count = tautologies.len();

        if self.config.reject_tautological_assertions && !tautologies.is_empty() {
            for (line_num, diagnosis) in &tautologies {
                push_tautology_violation(&mut violations, *line_num, diagnosis);
            }
        }

        let static_hygiene_passed = violations.is_empty();
        let mutants = self.generate_mutants(source_code);
        let total_mutants = mutants.len();
        let mutation_trials = self.measure_mutations(source_code, test_code, &mutants);
        let (killed_mutants, kill_rate) = match &mutation_trials {
            TrialMeasurement::MeasuredTrials(trials) => {
                let killed = trials.value.passed as usize;
                let executed = trials.value.total as usize;
                let rate = killed as f64 / executed as f64;
                if rate < self.config.min_kill_rate {
                    push_kill_rate_violation(
                        &mut violations,
                        rate,
                        self.config.min_kill_rate,
                        (killed, executed),
                    );
                }
                (Some(killed), Some(rate))
            }
            _ => (None, None),
        };

        CanaryReport {
            total_mutants,
            killed_mutants,
            kill_rate,
            tautological_assert_count: tautology_count,
            violations,
            static_hygiene_passed,
            mutation_trials,
        }
    }

    /// Validates count and provenance shape before an execution result can affect policy.
    fn measure_mutations(
        &self,
        source_code: &str,
        test_code: &str,
        mutants: &[MutantDescriptor],
    ) -> TrialMeasurement {
        let Some(runner) = self.runner.as_ref().filter(|_| !mutants.is_empty()) else {
            return no_execution_evidence();
        };
        let measurement = runner(source_code, test_code, mutants);
        if let TrialMeasurement::MeasuredTrials(ref trials) = measurement {
            let counts = &trials.value;
            let ids = &trials.provenance.sample_ids;
            let mut unique_ids = HashSet::with_capacity(ids.len().min(mutants.len()));
            if trials.provenance.source != ProvenanceSource::MutationExecution
                || counts.total == 0
                || counts.passed > counts.total
                || counts.total > mutants.len() as u64
                || counts.total != ids.len() as u64
                || !ids
                    .iter()
                    .all(|id| !id.trim().is_empty() && unique_ids.insert(id))
            {
                return TrialMeasurement::FailedMeasurement(FailedMeasurement {
                    status: FailedMeasurementStatus::Failed,
                    error: ReviewFailure {
                        code: "invalid-mutation-trials".into(),
                        message:
                            "mutation runner returned inconsistent counts or sample identities"
                                .into(),
                        retryable: None,
                    },
                });
            }
        }
        measurement
    }

    /// Detects tautological, trivial, or deceptive assertions in test code.
    pub fn detect_tautological_assertions(&self, test_code: &str) -> Vec<(usize, String)> {
        const TRIVIAL_PATTERNS: [(&str, &str); 6] = [
            ("assert!(true)", "Trivial assert!(true) assertion detected"),
            (
                "assert!(1 == 1)",
                "Trivial equality identity assert!(1 == 1) detected",
            ),
            (
                "assert!(0 == 0)",
                "Trivial equality identity assert!(0 == 0) detected",
            ),
            (
                "assert_eq!(true, true)",
                "Trivial assert_eq!(true, true) detected",
            ),
            ("assert_eq!(1, 1)", "Trivial assert_eq!(1, 1) detected"),
            ("assert_eq!(0, 0)", "Trivial assert_eq!(0, 0) detected"),
        ];

        let mut tautologies = Vec::new();
        for (line_index, source_line) in test_code.lines().enumerate() {
            let trimmed = source_line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            let line_num = line_index + 1;

            if let Some((_, description)) = TRIVIAL_PATTERNS
                .iter()
                .find(|(pattern, _)| trimmed.contains(pattern))
            {
                push_tautology(&mut tautologies, line_num, description);
                continue;
            }

            if let Some(self_assert_msg) = extract_self_comparison_tautology(trimmed) {
                tautologies.push((line_num, self_assert_msg));
            }
        }

        tautologies
    }

    /// Synthesizes micro-mutants by scanning the target source code.
    pub fn generate_mutants(&self, source_code: &str) -> Vec<MutantDescriptor> {
        let mut mutants = Vec::new();
        let mut current_fn: Option<String> = None;

        for (line_index, source_line) in source_code.lines().enumerate() {
            if mutants.len() >= self.config.max_mutants_per_slice {
                break;
            }

            let trimmed = source_line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.is_empty() {
                continue;
            }

            if let Some(fn_name) = try_parse_enclosing_fn(trimmed) {
                current_fn = Some(fn_name);
            }

            self.synthesize_line_mutants(
                SourceLineContext {
                    trimmed,
                    line_num: line_index + 1,
                    enclosing_fn: current_fn.as_deref(),
                },
                &mut mutants,
            );
        }

        mutants
    }

    /// Synthesizes relational, boolean, and boundary micro-mutants for a single source line.
    fn synthesize_line_mutants(
        &self,
        ctx: SourceLineContext<'_>,
        mutants: &mut Vec<MutantDescriptor>,
    ) {
        const REL_INVERSIONS: [(&str, &str); 6] = [
            (" == ", " != "),
            (" != ", " == "),
            (" > ", " <= "),
            (" < ", " >= "),
            (" >= ", " < "),
            (" <= ", " > "),
        ];

        let max_mutants = self.config.max_mutants_per_slice;
        if let Some((from, to)) = REL_INVERSIONS
            .iter()
            .find(|(from, _)| ctx.trimmed.contains(from))
        {
            push_mutant(
                mutants,
                ctx,
                (
                    MutationKind::OperatorInversion,
                    ctx.trimmed.replacen(from, to, 1),
                ),
            );
        }

        if mutants.len() >= max_mutants {
            return;
        }

        if !ctx.trimmed.contains("assert") {
            if ctx.trimmed.contains("true") {
                push_mutant(
                    mutants,
                    ctx,
                    (
                        MutationKind::BooleanFlip,
                        ctx.trimmed.replacen("true", "false", 1),
                    ),
                );
            } else if ctx.trimmed.contains("false") {
                push_mutant(
                    mutants,
                    ctx,
                    (
                        MutationKind::BooleanFlip,
                        ctx.trimmed.replacen("false", "true", 1),
                    ),
                );
            }
        }

        const BOUNDARY_SHIFTS: [(&str, &str); 3] =
            [(" + 1", " - 1"), (" - 1", " + 1"), (" * ", " + ")];
        if mutants.len() < max_mutants {
            if let Some((from, to)) = BOUNDARY_SHIFTS
                .iter()
                .find(|(from, _)| ctx.trimmed.contains(from))
            {
                push_mutant(
                    mutants,
                    ctx,
                    (
                        MutationKind::BoundaryShift,
                        ctx.trimmed.replacen(from, to, 1),
                    ),
                );
            }
        }
    }
}

/// Appends a formatted tautology violation message.
fn push_tautology_violation(violations: &mut Vec<String>, line_num: usize, diagnosis: &str) {
    violations.push(format!(
        "Tautological assertion in test line {line_num}: {diagnosis} (FGT-TAU-001)"
    ));
}

/// Appends a formatted kill-rate violation message.
fn push_kill_rate_violation(
    violations: &mut Vec<String>,
    rate: f64,
    min_rate: f64,
    counts: (usize, usize),
) {
    let (killed, total) = counts;
    violations.push(format!(
        "Mutant kill rate {:.1}% is below required threshold {:.1}% (killed {killed}/{total}) (FGT-MUT-001)",
        rate * 100.0,
        min_rate * 100.0,
    ));
}

/// Appends a detected tautology tuple.
fn push_tautology(tautologies: &mut Vec<(usize, String)>, line_num: usize, description: &str) {
    tautologies.push((line_num, description.to_string()));
}

/// Reports the absence of completed mutation executions for static slices or old receipts.
fn no_execution_evidence() -> TrialMeasurement {
    TrialMeasurement::Unmeasured(Unmeasured {
        status: UnmeasuredStatus::Unmeasured,
        reason: "no mutation execution evidence".into(),
    })
}

/// Detects self-comparison tautologies such as `assert_eq!(x, x)`.
fn extract_self_comparison_tautology(trimmed: &str) -> Option<String> {
    let clean_assertion = trimmed.trim_end_matches(';').trim();
    let inner_expr = clean_assertion.strip_prefix("assert_eq!(")?;
    let arg_tokens = inner_expr.strip_suffix(')')?;
    let (lhs, rhs) = arg_tokens.split_once(',')?;
    if rhs.contains(',') {
        return None;
    }
    let lhs_trimmed = lhs.trim();
    let rhs_trimmed = rhs.trim();
    (lhs_trimmed == rhs_trimmed)
        .then(|| format!("Self-assert identity assert_eq!({lhs_trimmed}, {rhs_trimmed}) detected"))
}

/// Extracts the function name from a single-line Rust `fn` declaration.
fn try_parse_enclosing_fn(trimmed: &str) -> Option<String> {
    let is_fn_decl = trimmed.starts_with("fn ")
        || trimmed.starts_with("pub fn ")
        || trimmed.starts_with("pub(crate) fn ");
    if !is_fn_decl || !trimmed.contains('(') {
        return None;
    }
    let fn_pos = trimmed.find("fn ")?;
    let after = &trimmed[fn_pos + 3..];
    let open_paren = after.find('(')?;
    let fn_name = after[..open_paren].trim();
    (!fn_name.is_empty()).then(|| fn_name.to_string())
}

/// Lexical context for one candidate source line during mutant synthesis.
#[derive(Clone, Copy)]
struct SourceLineContext<'a> {
    trimmed: &'a str,
    line_num: usize,
    enclosing_fn: Option<&'a str>,
}

/// Appends a synthesized `MutantDescriptor` to `mutants`.
fn push_mutant(
    mutants: &mut Vec<MutantDescriptor>,
    ctx: SourceLineContext<'_>,
    mutation: (MutationKind, String),
) {
    mutants.push(MutantDescriptor {
        id: mutants.len() + 1,
        line: ctx.line_num,
        kind: mutation.0,
        enclosing_fn: ctx.enclosing_fn.map(str::to_string),
        original_snippet: ctx.trimmed.to_string(),
        mutated_snippet: mutation.1,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_comment_tokens_do_not_prove_mutant_execution() -> Result<(), serde_json::Error> {
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        let source = "pub fn is_valid(value: i32) -> bool {\n value > 10\n}";
        let report = engine.evaluate_slice(source, "// assert!(is_valid(11));");
        assert!(report.total_mutants > 0);
        let encoded = serde_json::to_value(report)?;
        assert!(encoded["kill_rate"].is_null());
        assert!(encoded["killed_mutants"].is_null());
        Ok(())
    }

    #[test]
    fn test_zero_mutation_candidates_are_not_perfect_execution() -> Result<(), serde_json::Error> {
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        let report = engine.evaluate_slice("pub fn noop() {}", "");
        assert_eq!(report.total_mutants, 0);
        let encoded = serde_json::to_value(report)?;
        assert!(encoded["kill_rate"].is_null());
        Ok(())
    }

    #[test]
    fn test_detect_tautological_assertions() {
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        let tests = r#"
            #[test]
            fn test_fake() {
                assert!(true);
                assert_eq!(1, 1);
                assert_eq!(x, x);
            }
        "#;

        let tautologies = engine.detect_tautological_assertions(tests);
        assert_eq!(tautologies.len(), 3);
    }

    #[test]
    fn test_generate_mutants_synthesizes_operators() {
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        let source = r#"
            pub fn is_valid(x: i32) -> bool {
                if x > 10 {
                    return true;
                }
                x == 0
            }
        "#;

        let mutants = engine.generate_mutants(source);
        assert!(!mutants.is_empty());
        assert!(mutants
            .iter()
            .any(|mutant| mutant.kind == MutationKind::OperatorInversion));
    }

    #[test]
    fn invalid_execution_claims_never_become_trial_counts() {
        use fg_core::models::quality_contracts::{
            MeasuredTrials, MeasuredTrialsStatus, Provenance, TrialCounts,
        };

        let source = "pub fn bounded(value: i32) -> bool {\n    let lower = value > 0;\n    let upper = value < 5;\n    lower && upper\n}\n";
        let execution = ProvenanceSource::MutationExecution;
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        for (provenance, passed, total, ids) in [
            (ProvenanceSource::Analysis, 1, 1, vec!["one"]),
            (execution.clone(), 0, 0, vec![]),
            (execution.clone(), 2, 1, vec!["one"]),
            (execution.clone(), 1, 2, vec!["one"]),
            (execution.clone(), 1, 2, vec!["one", "one"]),
            (execution.clone(), 1, 1, vec![" "]),
            (execution, 1, 3, vec!["one", "two", "three"]),
        ] {
            let observation = TrialMeasurement::MeasuredTrials(MeasuredTrials {
                status: MeasuredTrialsStatus::Measured,
                value: TrialCounts { passed, total },
                provenance: Provenance {
                    source: provenance,
                    sample_ids: ids.into_iter().map(str::to_string).collect(),
                },
            });
            let report = engine
                .clone()
                .with_mutation_runner(Arc::new(move |_, _, _| observation.clone()))
                .evaluate_slice(source, "");
            assert_eq!(report.kill_rate, None);
            assert!(matches!(
                report.mutation_trials,
                TrialMeasurement::FailedMeasurement(_)
            ));
        }
    }

    #[test]
    fn surviving_mutants_trigger_the_existing_measured_floor() {
        use fg_core::models::quality_contracts::{
            MeasuredTrials, MeasuredTrialsStatus, Provenance, TrialCounts,
        };

        let engine = KernelCanaryEngine::new(CanaryConfig::default()).with_mutation_runner(
            Arc::new(|_, _, _| {
                TrialMeasurement::MeasuredTrials(MeasuredTrials {
                    status: MeasuredTrialsStatus::Measured,
                    value: TrialCounts {
                        passed: 0,
                        total: 1,
                    },
                    provenance: Provenance {
                        source: ProvenanceSource::MutationExecution,
                        sample_ids: vec!["sample-1".into()],
                    },
                })
            }),
        );
        let report = engine.evaluate_slice(
            "pub fn positive(value: i32) -> bool {\n    value > 0\n}\n",
            "",
        );
        assert_eq!(report.kill_rate, Some(0.0));
        assert_eq!(report.killed_mutants, Some(0));
        assert!(report.static_hygiene_passed);
        assert!(report
            .violations
            .iter()
            .any(|violation| violation.contains("FGT-MUT-001")));
    }

    #[test]
    fn test_evaluate_slice_reports_assertions_as_unmeasured() {
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        let source = r#"
            pub fn compute_threshold(score: i32) -> bool {
                score >= 80
            }
        "#;
        let test_code = r#"
            #[test]
            fn test_compute_threshold() {
                assert!(compute_threshold(85));
                assert!(!compute_threshold(75));
            }
        "#;

        let report = engine.evaluate_slice(source, test_code);
        assert!(report.static_hygiene_passed);
        assert_eq!(report.total_mutants, 1);
        assert_eq!(report.killed_mutants, None);
        assert_eq!(report.kill_rate, None);
    }

    #[test]
    fn test_evaluate_slice_fails_on_tautology() {
        let engine = KernelCanaryEngine::new(CanaryConfig::default());
        let source = r#"
            pub fn compute(x: i32) -> i32 {
                x + 1
            }
        "#;
        let fake_test = r#"
            #[test]
            fn test_fake() {
                assert!(true);
            }
        "#;

        let report = engine.evaluate_slice(source, fake_test);
        assert!(!report.static_hygiene_passed);
        assert!(report.tautological_assert_count > 0);
    }
}
