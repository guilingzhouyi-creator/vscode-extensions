//! Module: fg-core — Structured Sparse Projection Rules
//! File Path: crates/fg-core/src/models/projection_rules.rs
//! Architecture Role: Provides structured `SparseRule` parsing (`(include|exclude):(dir|files|exact):<path>`)
//!   and canonical normalization onto `ProjectionScope` pattern strings.
//! Dependencies & Triggers: Paired with [`super::projection`] and [`super::projection_explain`].
//! Responsibilities: Parse typed sparse projection rules and normalize pattern targets cleanly.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-TOP-001`: Fractal topology reference guard

use serde::{Deserialize, Serialize};

use crate::error::{FractalError, FractalResult};

/// Whether a sparse rule admits or subtracts matching paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SparseRuleAction {
    /// Includes paths matching the rule.
    Include,
    /// Subtracts paths matching the rule from any broader include.
    Exclude,
}

/// Granularity of a structured [`SparseRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SparseRuleKind {
    /// Recursive subtree match (`<dir>/**` or `**` for repo root).
    Dir,
    /// Immediate non-recursive children of a directory (`files:<dir>`).
    Files,
    /// Single exact repository path (or `*.ext` extension pattern).
    Exact,
}

/// Parsed sparse projection rule combining action, matching kind, and normalized path pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SparseRule {
    /// Include or exclude action.
    pub action: SparseRuleAction,
    /// Directory, immediate-files, or exact/glob matching kind.
    pub kind: SparseRuleKind,
    /// Normalized pattern target without action/kind prefix (e.g. `"crates/fg-core"` or `"."`).
    pub path: String,
}

impl SparseRule {
    /// Parses a sparse rule string in structured (`(include|exclude):(dir|files|exact):<path>`)
    /// or shorthand (`files:<dir>`, `<dir>/**`, `*.rs`, `src/lib.rs`) syntax.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when the rule syntax or path is empty or invalid.
    pub fn parse(raw: &str) -> FractalResult<Self> {
        let trimmed = raw.trim().replace('\\', "/");
        if trimmed.is_empty() {
            return Err(FractalError::PolicyViolation(
                "sparse projection rule cannot be empty".to_owned(),
            ));
        }

        let (action, remainder) = if let Some(after_inc) = trimmed.strip_prefix("include:") {
            (SparseRuleAction::Include, after_inc)
        } else if let Some(after_exc) = trimmed.strip_prefix("exclude:") {
            (SparseRuleAction::Exclude, after_exc)
        } else if let Some(after_bang) = trimmed.strip_prefix('!') {
            (SparseRuleAction::Exclude, after_bang)
        } else {
            (SparseRuleAction::Include, trimmed.as_str())
        };

        let (kind, raw_path) = if let Some(dir_path) = remainder.strip_prefix("dir:") {
            (SparseRuleKind::Dir, dir_path)
        } else if let Some(files_path) = remainder.strip_prefix("files:") {
            (SparseRuleKind::Files, files_path)
        } else if let Some(exact_path) = remainder.strip_prefix("exact:") {
            (SparseRuleKind::Exact, exact_path)
        } else if remainder == "**" || remainder == "*" {
            (SparseRuleKind::Dir, ".")
        } else if let Some(prefix) = remainder.strip_suffix("/**") {
            (SparseRuleKind::Dir, prefix)
        } else {
            (SparseRuleKind::Exact, remainder)
        };

        let cleaned = normalize_rule_path(raw_path);
        if cleaned.is_empty() && kind != SparseRuleKind::Files && kind != SparseRuleKind::Dir {
            return Err(FractalError::PolicyViolation(format!(
                "sparse rule '{raw}' requires a non-empty path target"
            )));
        }
        if cleaned.split('/').any(|segment| segment == "..") {
            return Err(FractalError::PolicyViolation(format!(
                "sparse rule '{raw}' cannot contain '..' traversal segments"
            )));
        }

        let path = if cleaned.is_empty() {
            ".".to_owned()
        } else {
            cleaned
        };

        Ok(Self { action, kind, path })
    }

    /// Formats the rule as its structured canonical string representation.
    #[must_use]
    pub fn to_canonical_string(&self) -> String {
        let action_label = match self.action {
            SparseRuleAction::Include => "include",
            SparseRuleAction::Exclude => "exclude",
        };
        let kind_label = match self.kind {
            SparseRuleKind::Dir => "dir",
            SparseRuleKind::Files => "files",
            SparseRuleKind::Exact => "exact",
        };
        format!("{action_label}:{kind_label}:{}", self.path)
    }

    /// Converts this rule to the pattern string stored inside `ProjectionScope` vectors.
    #[must_use]
    pub fn to_scope_pattern(&self) -> String {
        match self.kind {
            SparseRuleKind::Dir => {
                if self.path == "." || self.path.is_empty() {
                    "**".to_owned()
                } else {
                    format!("{}/**", self.path)
                }
            }
            SparseRuleKind::Files => format!("files:{}", self.path),
            SparseRuleKind::Exact => self.path.clone(),
        }
    }
}

/// Normalizes a pattern target path cleanly.
pub(super) fn normalize_rule_path(raw: &str) -> String {
    let mut normalized = raw.trim().replace('\\', "/");
    while let Some(stripped) = normalized.strip_prefix("./") {
        normalized = stripped.to_owned();
    }
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        trimmed.to_owned()
    }
}

/// Normalizes a stored pattern (including `files:`, `dir:`, `exact:`, `/**`, `*.ext`).
pub(super) fn canonicalize_pattern_string(raw: &str) -> String {
    match SparseRule::parse(raw) {
        Ok(rule) => rule.to_scope_pattern(),
        Err(_) => normalize_rule_path(raw),
    }
}
