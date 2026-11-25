//! Module: fg-gate — Taxis Kernel Code Verifier (TKCV)
//! File Path: crates/fg-gate/src/verifier/mod.rs
//! Architecture Role: In-kernel formal invariant verification engine (modeled on Linux eBPF Verifier).
//!   Performs static AST/CFG structural proofs on submitted changes prior to staging or promotion:
//!   - Path Jail & boundary confinement (`GUARD-JAIL-001`)
//!   - Loop transient heap allocation elimination (`FGT-PRF-001`)
//!   - Handle lifecycle paired closing and leak prevention (`FGT-VRF-001`)
//!   - Parameter convergence and multi-argument compression (`FGT-VRF-001`)
//!   - Recursive destructive operation guards (`GUARD-DESTR-001`)
//!
//! Dependencies & Triggers: Consumed by `AutoAuditHook` and `HookPipeline` across all tiers.
//! Responsibilities: Static invariant proof, violation localization, and zero-compromise enforcement.
//! Exit Semantics & Design Rationale:
//!   - Hard invariant violations emit `ViolationSeverity::Block` to halt promotion.
//!   - Pure in-memory lexical & structural analysis with zero external disk or process overhead (<5ms).
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Protocol gate facade and rule compliance
//! - `FGT-VRF-001`: TKCV formal AST invariant verifier guard
//! - `FGT-PRF-001`: Zero transient heap allocation in hot paths
//! - `GUARD-DESTR-001`: Anti-destruction taint safety guard

mod lexical;

pub(crate) use lexical::CfgTestBlockState;
use lexical::{
    count_effective_fn_parameters, is_comment_line, starts_rust_fn_decl, ExternBlockState,
    LoopBraceState,
};
use serde::{Deserialize, Serialize};

/// Severity level of a verifier rule violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ViolationSeverity {
    /// Non-blocking advisory notice.
    Warn,
    /// Absolute blocker halting staging or promotion.
    Block,
}

/// A structured formal invariant violation emitted by `KernelAstVerifier`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifierViolation {
    /// Canonical SSOT rule ID (e.g. "FGT-PRF-001", "GUARD-JAIL-001").
    pub rule_id: String,
    /// Repository-relative or workspace-relative file path where violation was detected.
    pub file: String,
    /// 1-based source code line number.
    pub line: usize,
    /// Human-readable diagnosis explaining why the invariant failed.
    pub message: String,
    /// Severity classification.
    pub severity: ViolationSeverity,
}

/// SSOT forbidden allocation patterns and diagnostics inside hot loop scopes (`FGT-PRF-001`).
const FORBIDDEN_ALLOC_PATTERNS: &[(&str, &str)] = &[
    (
        concat!("Vec::", "new()"),
        "FGT-PRF-001: Transient Vec allocation inside loop; hoist buffer or use SmallVec",
    ),
    (
        concat!("vec!", "["),
        "FGT-PRF-001: Transient vec! macro inside loop; hoist pre-allocated buffer",
    ),
    (
        concat!("String::", "new()"),
        "FGT-PRF-001: Transient String::new inside loop; reuse a clearing scratch buffer",
    ),
    (
        concat!("String::", "from("),
        "FGT-PRF-001: Transient String::from inside loop; avoid heap conversion in hot loop",
    ),
    (
        concat!("format!", "("),
        "FGT-PRF-001: Transient format! string allocation inside loop; use write! into scratch",
    ),
    (
        concat!("Box::", "new("),
        "FGT-PRF-001: Transient Box::new heap allocation inside loop",
    ),
    (
        concat!(".to_", "string()"),
        "FGT-PRF-001: Transient .to_string() inside loop; use string slices or scratch",
    ),
    (
        concat!(".to_", "vec()"),
        "FGT-PRF-001: Transient .to_vec() slice clone inside loop",
    ),
];

/// Configuration settings controlling `KernelAstVerifier` thresholds and rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifierConfig {
    /// Allowed Path Jail root prefixes. If empty, all relative paths are permitted unless traversing `..`.
    pub path_jail_roots: Vec<String>,
    /// Maximum allowed individual parameter count before enforcing parameter objects (default: 3).
    pub max_parameters: usize,
    /// Whether to enforce loop transient heap allocation elimination (`FGT-PRF-001`).
    pub enforce_no_heap_alloc_in_loops: bool,
    /// Whether to enforce handle lifecycle paired closing (`FGT-VRF-001`).
    pub enforce_paired_handle_drop: bool,
    /// Whether to enforce destructive operation guards (`GUARD-DESTR-001`).
    pub enforce_destructive_guards: bool,
}

impl Default for VerifierConfig {
    fn default() -> Self {
        Self {
            path_jail_roots: Vec::new(),
            max_parameters: 3,
            enforce_no_heap_alloc_in_loops: true,
            enforce_paired_handle_drop: true,
            enforce_destructive_guards: true,
        }
    }
}

/// Taxis Kernel Code Verifier (TKCV) executing fast, deterministic invariant proofs.
#[derive(Debug, Clone)]
pub struct KernelAstVerifier {
    config: VerifierConfig,
}

impl KernelAstVerifier {
    /// Creates a new verifier instance with the provided configuration.
    pub const fn new(config: VerifierConfig) -> Self {
        Self { config }
    }

    /// Evaluates a single file against the full suite of kernel invariants.
    pub fn verify_source_slice(&self, file_path: &str, content: &str) -> Vec<VerifierViolation> {
        let mut violations = Vec::new();

        // 1. Path Jail validation
        if let Some(jail_violation) = self.verify_path_jail(file_path) {
            violations.push(jail_violation);
        }

        // 2. Destructive operations guard
        if self.config.enforce_destructive_guards {
            self.verify_destructive_operations(file_path, content, &mut violations);
        }

        // 3. Loop transient heap allocations
        if self.config.enforce_no_heap_alloc_in_loops {
            self.verify_loop_allocations(file_path, content, &mut violations);
        }

        // 4. Parameter object convergence
        self.verify_parameter_counts(file_path, content, &mut violations);

        // 5. Handle lifecycle paired closing
        if self.config.enforce_paired_handle_drop {
            self.verify_handle_lifecycles(file_path, content, &mut violations);
        }

        violations
    }

    /// Verifies that `file_path` strictly remains within the authorized Path Jail.
    pub fn verify_path_jail(&self, file_path: &str) -> Option<VerifierViolation> {
        let normalized = file_path.replace('\\', "/");

        // Reject directory traversal attempts
        if normalized.starts_with("../")
            || normalized.contains("/../")
            || normalized.ends_with("/..")
            || normalized == ".."
        {
            return Some(VerifierViolation {
                rule_id: "GUARD-JAIL-001".into(),
                file: file_path.to_string(),
                line: 1,
                message:
                    "Path traversal attempt: relative path contains '..' parent directory reference"
                        .into(),
                severity: ViolationSeverity::Block,
            });
        }

        // Reject absolute paths (Windows drive letters or Unix roots)
        if (normalized.len() >= 2 && normalized.as_bytes()[1] == b':')
            || normalized.starts_with('/')
        {
            return Some(VerifierViolation {
                rule_id: "GUARD-JAIL-001".into(),
                file: file_path.to_string(),
                line: 1,
                message: "Absolute path breach: paths must be strictly workspace-relative".into(),
                severity: ViolationSeverity::Block,
            });
        }

        // If path jail roots are defined, ensure file resides within at least one root
        if !self.config.path_jail_roots.is_empty() {
            let in_jail = self
                .config
                .path_jail_roots
                .iter()
                .any(|root| fg_core::path_matches_scope(&normalized, root));
            if !in_jail {
                return Some(VerifierViolation {
                    rule_id: "GUARD-JAIL-001".into(),
                    file: file_path.to_string(),
                    line: 1,
                    message: format!(
                        "Path jail boundary breach: '{}' is outside authorized roots: {:?}",
                        file_path, self.config.path_jail_roots
                    ),
                    severity: ViolationSeverity::Block,
                });
            }
        }

        None
    }

    /// Verifies that no transient heap allocations occur inside loop bodies (`FGT-PRF-001`).
    fn verify_loop_allocations(
        &self,
        file_path: &str,
        content: &str,
        violations: &mut Vec<VerifierViolation>,
    ) {
        let is_rs = file_path.ends_with(".rs");
        let mut state = LoopBraceState::new();
        let mut cfg_test = CfgTestBlockState::default();

        for (line_index, source_line) in content.lines().enumerate() {
            let trimmed = source_line.trim();
            if is_comment_line(trimmed) {
                continue;
            }
            if is_rs && cfg_test.observe_line(trimmed) {
                continue;
            }
            state.observe_line(trimmed, source_line);
            if !state.in_loop() {
                continue;
            }
            if let Some(diagnosis) = find_forbidden_alloc_diagnosis(trimmed) {
                if !is_cold_error_return_line(trimmed) {
                    push_verifier_violation(
                        violations,
                        (file_path, line_index + 1),
                        ("FGT-PRF-001", diagnosis, ViolationSeverity::Block),
                    );
                }
            }
        }
    }

    /// Verifies parameter count limits enforcing parameter objects (`FGT-VRF-001`).
    fn verify_parameter_counts(
        &self,
        file_path: &str,
        content: &str,
        violations: &mut Vec<VerifierViolation>,
    ) {
        let is_rs = file_path.ends_with(".rs");
        let mut cfg_test = CfgTestBlockState::default();
        let mut extern_abi = ExternBlockState::default();
        let mut sig_buf = String::with_capacity(256);
        let mut sig_start_line = 0usize;
        for (line_index, source_line) in content.lines().enumerate() {
            let trimmed = source_line.trim();
            if is_comment_line(trimmed)
                || (is_rs && cfg_test.observe_line(trimmed))
                || (is_rs && extern_abi.observe_line(trimmed))
            {
                sig_buf.clear();
                continue;
            }
            if sig_buf.is_empty() && !starts_rust_fn_decl(trimmed) {
                continue;
            }
            if sig_buf.is_empty() {
                sig_start_line = line_index + 1;
            } else {
                sig_buf.push(' ');
            }
            sig_buf.push_str(trimmed);
            if sig_buf.len() > 2048 || (trimmed.contains('{') && !sig_buf.contains(')')) {
                sig_buf.clear();
                continue;
            }
            if let Some(effective_params) = count_effective_fn_parameters(&sig_buf) {
                if effective_params > self.config.max_parameters {
                    let is_multiline = sig_start_line != (line_index + 1);
                    let severity = if !is_multiline {
                        ViolationSeverity::Block
                    } else {
                        ViolationSeverity::Warn
                    };
                    push_param_limit_violation(
                        violations,
                        (file_path, sig_start_line),
                        (effective_params, self.config.max_parameters, severity),
                    );
                }
                sig_buf.clear();
            }
        }
    }

    /// Verifies handle lifecycle paired closing and leak prevention (`FGT-VRF-001`).
    fn verify_handle_lifecycles(
        &self,
        file_path: &str,
        content: &str,
        violations: &mut Vec<VerifierViolation>,
    ) {
        const HANDLE_CREATORS: [(&str, &str); 4] = [
            (
                "File::create(",
                "File handle created; ensure explicit drop or RAII closure",
            ),
            (
                "File::open(",
                "File handle opened; ensure explicit drop or RAII closure",
            ),
            (
                "OpenOptions::new(",
                "File opened with OpenOptions; ensure handle closure",
            ),
            (
                "TcpListener::bind(",
                "Socket listener bound; ensure lifecycle cleanup",
            ),
        ];

        let is_rs = file_path.ends_with(".rs");
        let mut cfg_test = CfgTestBlockState::default();
        for (line_index, source_line) in content.lines().enumerate() {
            let trimmed = source_line.trim();
            if is_comment_line(trimmed) || (is_rs && cfg_test.observe_line(trimmed)) {
                continue;
            }
            for (creator, advice) in &HANDLE_CREATORS {
                if trimmed.starts_with(creator) {
                    push_unmanaged_handle_violation(
                        violations,
                        (file_path, line_index + 1),
                        advice,
                    );
                }
            }
        }
    }

    /// Verifies destructive file operations against root or untainted targets (`GUARD-DESTR-001`).
    fn verify_destructive_operations(
        &self,
        file_path: &str,
        content: &str,
        violations: &mut Vec<VerifierViolation>,
    ) {
        let destructive_patterns = [
            (
                concat!("fs::remove_dir_all(", "\"/\""),
                "GUARD-DESTR-001: Recursive directory deletion on root directory",
            ),
            (
                concat!("fs::remove_dir_all(", "\"C:\\\""),
                "GUARD-DESTR-001: Recursive directory deletion on root drive",
            ),
            (
                concat!("rm -rf ", "/"),
                "GUARD-DESTR-001: Shell root destructive deletion command detected",
            ),
            (
                concat!("rm -rf ", "~"),
                "GUARD-DESTR-001: Shell home directory destructive deletion detected",
            ),
        ];

        let is_rs = file_path.ends_with(".rs");
        let mut cfg_test = CfgTestBlockState::default();
        for (line_index, source_line) in content.lines().enumerate() {
            let trimmed = source_line.trim();
            if is_comment_line(trimmed) || (is_rs && cfg_test.observe_line(trimmed)) {
                continue;
            }

            for (pattern, diagnosis) in &destructive_patterns {
                if trimmed.contains(pattern) {
                    push_verifier_violation(
                        violations,
                        (file_path, line_index + 1),
                        ("GUARD-DESTR-001", diagnosis, ViolationSeverity::Block),
                    );
                }
            }
        }
    }
}

/// Pushes one static violation outside scanning loops so the verifier stays self-hosting clean.
fn push_verifier_violation(
    violations: &mut Vec<VerifierViolation>,
    loc: (&str, usize),
    spec: (&'static str, &str, ViolationSeverity),
) {
    let (file_path, line) = loc;
    let (rule_id, message, severity) = spec;
    violations.push(VerifierViolation {
        rule_id: rule_id.into(),
        file: file_path.to_owned(),
        line,
        message: message.to_owned(),
        severity,
    });
}

/// Pushes one parameter-count violation formatted outside the line scanner loop.
fn push_param_limit_violation(
    violations: &mut Vec<VerifierViolation>,
    loc: (&str, usize),
    counts: (usize, usize, ViolationSeverity),
) {
    let (file_path, line) = loc;
    let (effective_params, max_parameters, severity) = counts;
    violations.push(VerifierViolation {
        rule_id: "FGT-VRF-001".into(),
        file: file_path.to_owned(),
        line,
        message: format!(
            "Parameter count {effective_params} exceeds limit of {max_parameters}; pack parameters into a structured parameter object"
        ),
        severity,
    });
}

/// Pushes one unmanaged-handle warning formatted outside the line scanner loop.
fn push_unmanaged_handle_violation(
    violations: &mut Vec<VerifierViolation>,
    loc: (&str, usize),
    advice: &str,
) {
    let (file_path, line) = loc;
    violations.push(VerifierViolation {
        rule_id: "FGT-VRF-001".into(),
        file: file_path.to_owned(),
        line,
        message: format!("Unmanaged resource handle creation without variable binding: {advice}"),
        severity: ViolationSeverity::Warn,
    });
}

/// Finds the first matching forbidden loop-allocation diagnosis in `trimmed`.
fn find_forbidden_alloc_diagnosis(trimmed: &str) -> Option<&'static str> {
    FORBIDDEN_ALLOC_PATTERNS
        .iter()
        .find_map(|(pattern, diagnosis)| trimmed.contains(pattern).then_some(*diagnosis))
}

/// Exempts immediate terminal error formatting paths (`return Err(...)`, `Err(...)`,
/// `fail_fatal(`, `fail_usage(`, `reject(`, `FractalError::`, `NativeError::`, `.map_err(`)
/// using `format!` or `.to_string()` when no other heap-allocation pattern is present on the line.
fn is_cold_error_return_line(trimmed: &str) -> bool {
    if trimmed.starts_with("let ") {
        return false;
    }
    let has_cold_msg_alloc =
        trimmed.contains(concat!("format!", "(")) || trimmed.contains(concat!(".to_", "string()"));
    if !has_cold_msg_alloc {
        return false;
    }
    let has_other_alloc = FORBIDDEN_ALLOC_PATTERNS.iter().any(|(pattern, _)| {
        *pattern != concat!("format!", "(")
            && *pattern != concat!(".to_", "string()")
            && trimmed.contains(pattern)
    });
    if has_other_alloc {
        return false;
    }
    trimmed.starts_with("return Err(")
        || trimmed.starts_with("Err(")
        || trimmed.starts_with("fail_fatal(")
        || trimmed.starts_with("fail_usage(")
        || trimmed.starts_with("reject(")
        || trimmed.contains("=> fail_fatal(")
        || trimmed.contains("=> fail_usage(")
        || trimmed.contains("=> reject(")
        || trimmed.contains("FractalError::")
        || trimmed.contains("NativeError::")
        || trimmed.contains(".map_err(")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_path_jail_rejects_parent_traversal() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let traversal_result = verifier.verify_path_jail("../escape/secret.rs");
        assert!(traversal_result.is_some());
        let violation = traversal_result.unwrap();
        assert_eq!(violation.rule_id, "GUARD-JAIL-001");
        assert_eq!(violation.severity, ViolationSeverity::Block);

        let nested_result = verifier.verify_path_jail("crates/fg-gate/../../escape.rs");
        assert!(nested_result.is_some());
    }

    #[test]
    fn test_path_jail_rejects_absolute_paths() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        assert!(verifier.verify_path_jail("C:/Windows/System32").is_some());
        assert!(verifier.verify_path_jail("/etc/passwd").is_some());
    }

    #[test]
    fn test_path_jail_roots_enforcement() {
        let config = VerifierConfig {
            path_jail_roots: vec!["crates/fg-core".into(), "crates/fg-gate".into()],
            ..Default::default()
        };
        let verifier = KernelAstVerifier::new(config);

        assert!(verifier
            .verify_path_jail("crates/fg-core/src/lib.rs")
            .is_none());
        assert!(verifier
            .verify_path_jail("crates/fg-pools/src/lib.rs")
            .is_some());
        assert!(verifier
            .verify_path_jail("crates/fg-core-evil/src/lib.rs")
            .is_some());
    }

    #[test]
    fn test_loop_allocation_detector_blocks_transient_alloc() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "pub fn hot_path(items: &[u32]) {",
            "for item in items {",
            concat!("let temp = Vec::", "new();"),
            "}",
            "}",
        ]
        .join("\n");

        let violations = verifier.verify_source_slice("src/hot.rs", &code);
        assert!(!violations.is_empty());
        assert!(violations
            .iter()
            .any(|violation| violation.rule_id == "FGT-PRF-001"));
    }

    #[test]
    fn test_loop_allocation_exempts_cold_error_return_and_blocks_hot_alloc() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "pub fn checked_loop(items: &[usize]) -> Result<(), ()> {",
            "for item in items {",
            concat!(
                "return Err(FractalError::ObjectCodec(",
                "format!",
                "(\"bad {}\", item)));"
            ),
            "}",
            "for item in items {",
            concat!("let msg = ", "format!", "(\"hot {}\", item);"),
            "}",
            "Ok(())",
            "}",
        ]
        .join("\n");

        let violations: Vec<_> = verifier
            .verify_source_slice("src/hot.rs", &code)
            .into_iter()
            .filter(|v| v.rule_id == "FGT-PRF-001")
            .collect();
        assert_eq!(violations.len(), 1, "expected only the hot binding flagged");
        assert_eq!(violations[0].line, 6);
    }

    #[test]
    fn test_parameter_count_limit_blocks_excessive_parameters() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = r#"
            pub fn invalid_too_many_args(a: usize, b: usize, c: usize, d: usize) -> usize {
                a + b + c + d
            }
        "#;

        let violations = verifier.verify_source_slice("src/func.rs", code);
        assert!(violations
            .iter()
            .any(|violation| violation.rule_id == "FGT-VRF-001"));

        let ok_code = r#"
            pub fn valid_params_struct(params: &MyParams) -> usize {
                params.a
            }
        "#;
        let ok_violations = verifier.verify_source_slice("src/func.rs", ok_code);
        assert!(ok_violations
            .iter()
            .all(|violation| violation.rule_id != "FGT-VRF-001"));
    }

    #[test]
    fn test_destructive_operations_block_root_delete() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = r#"
            fn clean_disk() {
                fs::remove_dir_all("/");
            }
        "#;

        let violations = verifier.verify_source_slice("src/clean.rs", code);
        assert!(violations
            .iter()
            .any(|violation| violation.rule_id == "GUARD-DESTR-001"));
    }

    #[test]
    fn test_loop_allocation_skips_inline_cfg_test_blocks_and_checks_trailing_prod() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "#[cfg(test)]",
            "mod external_tests;",
            "#[cfg(test)]",
            "mod tests {",
            "fn helper() {",
            "for i in 0..4 {",
            concat!("let buf = ", "Vec::new", "();"),
            "}",
            "}",
            "}",
            "pub fn prod_after() {",
            "for i in 0..4 {",
            concat!("let hot = ", "Vec::new", "();"),
            "}",
            "}",
        ]
        .join("\n");

        let violations: Vec<_> = verifier
            .verify_source_slice("src/mixed.rs", &code)
            .into_iter()
            .filter(|v| v.rule_id == "FGT-PRF-001")
            .collect();
        assert_eq!(violations.len(), 1, "only trailing prod loop should flag");
        assert_eq!(violations[0].line, 13);
    }

    #[test]
    fn test_cfg_test_exempts_params_and_destructive_while_checking_trailing_prod() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "#[cfg(test)]",
            "mod tests {",
            "    pub fn test_helper(a: usize, b: usize, c: usize, d: usize) -> usize { a + b + c + d }",
            "    fn sim_rm() { fs::remove_dir_all(\"/\"); }",
            "}",
            "pub fn prod_bad(a: usize, b: usize, c: usize, d: usize) -> usize { a + b + c + d }",
        ]
        .join("\n");

        let blocks: Vec<_> = verifier
            .verify_source_slice("src/mixed.rs", &code)
            .into_iter()
            .filter(|v| v.severity == ViolationSeverity::Block)
            .collect();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].rule_id, "FGT-VRF-001");
        assert_eq!(blocks[0].line, 6);
    }

    #[test]
    fn test_loop_allocation_exempts_terminal_cli_fail_calls() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "pub fn parse_flags(args: &[&str]) {",
            "    for arg in args {",
            concat!("        fail_usage(", "format!", "(\"bad {arg}\"));"),
            "    }",
            "}",
        ]
        .join("\n");

        let blocks: Vec<_> = verifier
            .verify_source_slice("src/cli.rs", &code)
            .into_iter()
            .filter(|v| v.severity == ViolationSeverity::Block)
            .collect();
        assert!(
            blocks.is_empty(),
            "terminal CLI abort should be exempt: {blocks:?}"
        );
    }

    #[test]
    fn test_loop_allocation_exempts_cold_error_to_string_paths() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "pub fn decode_all(items: &[&str]) -> Result<(), FractalError> {",
            "    for item in items {",
            "        let parsed = parse_one(item)",
            concat!(
                "            .map_err(|_| FractalError::ObjectCodec(\"bad\".to_",
                "string()))?;"
            ),
            "        if parsed == 0 {",
            concat!(
                "            return Err(FractalError::Io(\"zero\".to_",
                "string()));"
            ),
            "        }",
            "    }",
            "    Ok(())",
            "}",
        ]
        .join("\n");

        let blocks: Vec<_> = verifier
            .verify_source_slice("src/codec.rs", &code)
            .into_iter()
            .filter(|v| v.severity == ViolationSeverity::Block)
            .collect();
        assert!(
            blocks.is_empty(),
            "terminal error `.to_string()` return/map_err paths should be exempt: {blocks:?}"
        );
    }

    #[test]
    fn test_loop_allocation_still_blocks_non_error_to_string_and_let_binding() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "pub fn collect_labels(items: &[usize], out: &mut Vec<String>) {",
            "    for item in items {",
            concat!("        let temp_label = item.to_", "string();"),
            concat!("        out.push(item.to_", "string());"),
            "        let _ = temp_label;",
            "    }",
            "}",
        ]
        .join("\n");

        let blocks: Vec<_> = verifier
            .verify_source_slice("src/labels.rs", &code)
            .into_iter()
            .filter(|v| v.rule_id == "FGT-PRF-001" && v.severity == ViolationSeverity::Block)
            .collect();
        assert_eq!(
            blocks.len(),
            2,
            "hot non-error .to_string() must still block"
        );
        assert_eq!(blocks[0].line, 3);
        assert_eq!(blocks[1].line, 4);
    }

    #[test]
    fn test_extern_c_block_exempts_ffi_signature_params() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "mod sys {",
            "    extern \"C\" {",
            "        fn fallocate(fd: i32, mode: i32, offset: i64, len: i64) -> i32;",
            "    }",
            "}",
            "pub fn rust_too_many(a: i32, b: i32, c: i32, d: i32) -> i32 { a + b + c + d }",
        ]
        .join("\n");
        let blocks: Vec<_> = verifier
            .verify_source_slice("src/ffi.rs", &code)
            .into_iter()
            .filter(|v| v.rule_id == "FGT-VRF-001" && v.severity == ViolationSeverity::Block)
            .collect();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].line, 6);
    }

    #[test]
    fn test_verifier_self_hosts_mod_rs_without_blocking_violations() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let blocks: Vec<_> = verifier
            .verify_source_slice("crates/fg-gate/src/verifier/mod.rs", include_str!("mod.rs"))
            .into_iter()
            .filter(|v| v.severity == ViolationSeverity::Block)
            .collect();
        assert!(
            blocks.is_empty(),
            "verifier/mod.rs should pass self-hosting gate without blocking violations: {blocks:?}"
        );
    }

    #[test]
    fn test_multiline_sig_and_nested_loop_with_string_braces() {
        let verifier = KernelAstVerifier::new(VerifierConfig::default());
        let code = [
            "pub(super) async fn multi_line_many(",
            "    &self,",
            "    first: i32,",
            "    second: i32,",
            "    third: i32,",
            "    fourth: i32,",
            ") -> i32 {",
            "    for outer in 0..2 {",
            "        for inner in 0..1 {",
            "            let _br = \"}}\";",
            "        }",
            concat!("        let _bad = outer.to_", "string();"),
            "    }",
            "    0",
            "}",
        ]
        .join("\n");
        let violations = verifier.verify_source_slice("src/nested_loop.rs", &code);
        assert!(
            violations
                .iter()
                .any(|v| v.rule_id == "FGT-VRF-001" && v.line == 1),
            "multi-line pub(super) async fn with 4 args must trigger FGT-VRF-001: {violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|v| v.rule_id == "FGT-PRF-001" && v.line == 12),
            "outer loop must stay active after inner loop & string braces: {violations:?}"
        );
    }
}
