//! Module: fg-topology::worktree_patterns — Pattern & Exclude Subsumption Matchers
//! File Path: crates/fg-topology/src/worktree_patterns.rs
//! Architecture Role: Pure pathspec/extension exclusion matchers supporting `ScopeProjection`
//!   without bloating `worktree.rs`.

use fg_core::path_matches_scope;

pub(super) fn normalize_pattern_for_core(raw: &str) -> String {
    let trimmed = raw.trim_matches(['/', '\\']);
    if trimmed == "*" || trimmed == "**" {
        return String::from("**");
    }
    if trimmed.starts_with("*.") || trimmed.ends_with("/**") {
        return String::from(trimmed);
    }
    let mut normalized = String::with_capacity(trimmed.len() + 3);
    normalized.push_str(trimmed);
    normalized.push_str("/**");
    normalized
}

pub(super) fn matches_exclude(candidate: &str, pattern: &str) -> bool {
    let clean_candidate = candidate.trim_matches(['/', '\\']);
    let trimmed = pattern.trim();
    if clean_candidate.is_empty() || trimmed.is_empty() {
        return false;
    }
    if trimmed == "*" || trimmed == "**" {
        return true;
    }
    if let Some(ext) = trimmed.strip_prefix("*.") {
        return clean_candidate
            .rsplit_once('.')
            .is_some_and(|(_, suffix)| !suffix.contains(['/', '\\']) && suffix == ext);
    }
    path_matches_scope(clean_candidate, trimmed)
}

pub(super) fn scope_inside_exclude(scope: &str, exclude: &str) -> bool {
    let excl = exclude
        .trim()
        .trim_end_matches("/**")
        .trim_matches(['/', '\\']);
    if excl.is_empty() || excl.starts_with("*.") {
        return false;
    }
    path_matches_scope(scope, excl)
}

pub(super) fn exclude_intersects_scope(scope: &str, exclude: &str) -> bool {
    let excl = exclude
        .trim()
        .trim_end_matches("/**")
        .trim_matches(['/', '\\']);
    if excl.is_empty() {
        return false;
    }
    excl.starts_with("*.") || path_matches_scope(scope, excl) || path_matches_scope(excl, scope)
}

pub(super) fn exclude_covers_parent(child_exclude: &str, parent_exclude: &str) -> bool {
    let child_trim = child_exclude
        .trim()
        .trim_end_matches("/**")
        .trim_matches(['/', '\\']);
    let parent_trim = parent_exclude
        .trim()
        .trim_end_matches("/**")
        .trim_matches(['/', '\\']);
    if child_trim == parent_trim {
        return true;
    }
    if child_trim.starts_with("*.") || parent_trim.starts_with("*.") {
        return false;
    }
    path_matches_scope(parent_trim, child_trim)
}
