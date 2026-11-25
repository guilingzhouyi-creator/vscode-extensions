//! Module: fg-core — Sparse Projection Path Explanations & Canonicalization
//! File Path: crates/fg-core/src/models/projection_explain.rs
//! Architecture Role: Implements scope canonicalization and per-path visibility explanation
//!   (`PathVisibilityExplain` / `PathVisibilityVerdict`) for [`super::projection::ProjectionScope`].
//! Dependencies & Triggers: Paired with [`super::projection`] and [`super::projection_rules`].
//! Responsibilities: Deduplicate, sort, and prune redundant include patterns cleanly and attribute
//!   every path's admission or exclusion verdict to its deciding rule.

use serde::{Deserialize, Serialize};

use super::projection::ProjectionScope;
use super::projection_patterns::{pattern_matches, region_within};
use super::projection_rules::{canonicalize_pattern_string, normalize_rule_path};
use super::projection_tier::ProjectionTier;

/// High-level reason why a path is admitted or hidden by a [`ProjectionScope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PathVisibilityVerdict {
    /// Path is admitted by the scope (and its ancestor scope, when checked hierarchically).
    Visible,
    /// Path matched an explicit exclude pattern in the scope or an ancestor scope.
    ExcludedByRule,
    /// Path did not match any include pattern in the restricted scope.
    OutsideInclude,
    /// Path was admitted locally, or restricted, outside the parent ancestor scope.
    OutsideParentScope,
}

/// Detailed diagnostic explaining why a candidate repository path is visible or hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathVisibilityExplain {
    /// Normalized candidate repository-relative path.
    pub path: String,
    /// Whether the path is visible under the evaluated scope.
    pub visible: bool,
    /// Verdict classification explaining visibility or exclusion reason.
    pub verdict: PathVisibilityVerdict,
    /// Pattern string that determined the outcome, when an include/exclude rule matched.
    pub matched_rule: Option<String>,
    /// Tier of the evaluated projection scope.
    pub tier: ProjectionTier,
}

/// Produces canonical sorted, deduplicated include and exclude pattern lists without subsumed
/// includes when no intervening exclude carves out a subset differently.
pub(super) fn canonicalize_scope_parts(
    tier: ProjectionTier,
    include_patterns: &[String],
    exclude_patterns: &[String],
) -> ProjectionScope {
    let mut canonical_includes: Vec<String> = Vec::with_capacity(include_patterns.len());
    for raw_pattern in include_patterns {
        let normalized = canonicalize_pattern_string(raw_pattern);
        if !normalized.is_empty() && !canonical_includes.contains(&normalized) {
            canonical_includes.push(normalized);
        }
    }
    canonical_includes.sort();

    let mut canonical_excludes: Vec<String> = Vec::with_capacity(exclude_patterns.len());
    for raw_pattern in exclude_patterns {
        let normalized = canonicalize_pattern_string(raw_pattern);
        if !normalized.is_empty() && !canonical_excludes.contains(&normalized) {
            canonical_excludes.push(normalized);
        }
    }
    canonical_excludes.sort();

    let all_includes = canonical_includes;
    let mut pruned_includes: Vec<String> = Vec::with_capacity(all_includes.len());
    let mut broader_only = ProjectionScope {
        tier,
        include_patterns: Vec::with_capacity(all_includes.len()),
        exclude_patterns: Vec::new(),
    };
    for candidate in &all_includes {
        broader_only.include_patterns.clear();
        for existing in &all_includes {
            if existing != candidate {
                broader_only.include_patterns.push(existing.clone());
            }
        }
        let covered_by_other = !broader_only.include_patterns.is_empty()
            && region_within(candidate, &broader_only)
            && !canonical_excludes
                .iter()
                .any(|excl| pattern_matches(candidate, excl) || pattern_matches(excl, candidate));
        if !covered_by_other {
            pruned_includes.push(candidate.clone());
        }
    }

    ProjectionScope {
        tier,
        include_patterns: pruned_includes,
        exclude_patterns: canonical_excludes,
    }
}

/// Evaluates visibility for `path` against `scope` with full rule attribution.
pub(super) fn evaluate_path_explain(scope: &ProjectionScope, path: &str) -> PathVisibilityExplain {
    let normalized_path = normalize_rule_path(path);
    if normalized_path.is_empty() {
        return PathVisibilityExplain {
            path: normalized_path,
            visible: false,
            verdict: PathVisibilityVerdict::OutsideInclude,
            matched_rule: None,
            tier: scope.tier,
        };
    }

    if let Some(excluded_rule) = scope
        .exclude_patterns
        .iter()
        .find(|pattern| pattern_matches(pattern, &normalized_path))
    {
        return PathVisibilityExplain {
            path: normalized_path,
            visible: false,
            verdict: PathVisibilityVerdict::ExcludedByRule,
            matched_rule: Some(excluded_rule.clone()),
            tier: scope.tier,
        };
    }

    if scope.is_whole() {
        return PathVisibilityExplain {
            path: normalized_path,
            visible: true,
            verdict: PathVisibilityVerdict::Visible,
            matched_rule: Some("**".to_owned()),
            tier: scope.tier,
        };
    }

    if let Some(included_rule) = scope
        .include_patterns
        .iter()
        .find(|pattern| pattern_matches(pattern, &normalized_path))
    {
        return PathVisibilityExplain {
            path: normalized_path,
            visible: true,
            verdict: PathVisibilityVerdict::Visible,
            matched_rule: Some(included_rule.clone()),
            tier: scope.tier,
        };
    }

    PathVisibilityExplain {
        path: normalized_path,
        visible: false,
        verdict: PathVisibilityVerdict::OutsideInclude,
        matched_rule: None,
        tier: scope.tier,
    }
}
