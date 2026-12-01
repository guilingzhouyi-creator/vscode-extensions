//! Module: fg-algorithms::query::fileset — Composable Fileset Expression Engine
//! File Path: crates/fg-algorithms/src/query/fileset.rs
//! Architecture Role: Evaluates boolean combinations of path, directory, glob, extension, and
//!   `ProjectionScope` predicates, including directory-level pruning hints.
//! Dependencies & Triggers: Consumed by `query::revset`, `traverse::projection_diff`, and CLI views.
//! Responsibilities: Path matching, subtree pruning (`may_contain_dir`), glob matching, and
//!   lowering into canonical [`ProjectionScope`].
//!
//! Domain Governance Rules: FGT-ALG-001, FGT-COR-001, FGT-PRF-001.

#[path = "fileset_parser.rs"]
mod parser;
#[cfg(test)]
#[path = "fileset_tests.rs"]
mod tests;

use fg_core::error::FractalResult;
use fg_core::models::{path_matches_scope, ProjectionScope, ProjectionTier};

/// Parsed composable fileset expression AST.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FilesetExpr {
    /// Matches every non-empty repository path (`all()`).
    All,
    /// Matches no path (`none()`).
    None,
    /// Matches paths recursively under a directory prefix (`root:<prefix>`).
    Root(String),
    /// Matches immediate non-recursive children of a directory (`files:<dir>`).
    Files(String),
    /// Matches one exact repository path (`file:<path>`).
    File(String),
    /// Matches a wildcard pattern supporting `*`, `**`, and `?` (`glob:<pat>`).
    Glob(String),
    /// Matches files ending with `.ext` (`ext:<ext>`).
    Extension(String),
    /// Matches paths admitted by a single `ProjectionScope` pattern rule (`scope:<rule>`).
    ScopePattern(String),
    /// Logical complement (`~x`).
    Not(Box<FilesetExpr>),
    /// Logical intersection (`x & y`).
    And(Box<FilesetExpr>, Box<FilesetExpr>),
    /// Set difference (`x ~ y`, equivalent to `x & ~y`).
    Diff(Box<FilesetExpr>, Box<FilesetExpr>),
    /// Logical union (`x | y`).
    Union(Box<FilesetExpr>, Box<FilesetExpr>),
}

impl FilesetExpr {
    /// Parses a composable fileset query expression.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on empty input, unknown functions, or unbalanced
    /// parentheses/operators.
    pub fn parse(input: &str) -> FractalResult<Self> {
        parser::parse_fileset_expr(input)
    }

    /// Evaluates whether normalized repository-relative `path` belongs to this fileset.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let normalized = normalize_query_path(path);
        if normalized.is_empty() {
            return false;
        }
        match self {
            Self::All => true,
            Self::None => false,
            Self::Root(prefix) => prefix == "." || path_matches_scope(&normalized, prefix.as_str()),
            Self::Files(dir) => matches_immediate_dir_child(&normalized, dir),
            Self::File(exact) => normalized == *exact,
            Self::Glob(pattern) => evaluate_glob_match(pattern, &normalized),
            Self::Extension(ext) => normalized
                .rsplit_once('.')
                .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(ext)),
            Self::ScopePattern(pattern) => ProjectionScope::restricted(
                ProjectionTier::AgentCard,
                vec![pattern.clone()],
                Vec::new(),
            )
            .is_ok_and(|scope| scope.admits(&normalized)),
            Self::Not(inner) => !inner.matches(&normalized),
            Self::And(left, right) => left.matches(&normalized) && right.matches(&normalized),
            Self::Diff(left, right) => left.matches(&normalized) && !right.matches(&normalized),
            Self::Union(left, right) => left.matches(&normalized) || right.matches(&normalized),
        }
    }

    /// Conservative subtree pruning predicate: returns `false` only when NO path strictly beneath
    /// `dir` could possibly match this expression.
    #[must_use]
    pub fn may_contain_dir(&self, dir: &str) -> bool {
        let normalized_dir = normalize_query_path(dir);
        match self {
            Self::All => true,
            Self::None => false,
            Self::Root(prefix) => {
                prefix == "."
                    || path_matches_scope(&normalized_dir, prefix)
                    || path_matches_scope(prefix, &normalized_dir)
            }
            Self::Files(target_dir) => {
                (target_dir == "." && normalized_dir.is_empty())
                    || target_dir == &normalized_dir
                    || (!normalized_dir.is_empty()
                        && path_matches_scope(target_dir, &normalized_dir))
            }
            Self::File(exact) => {
                normalized_dir.is_empty() || path_matches_scope(exact, &normalized_dir)
            }
            Self::Glob(_) | Self::Extension(_) | Self::Not(_) => true,
            Self::ScopePattern(pattern) => ProjectionScope::restricted(
                ProjectionTier::AgentCard,
                vec![pattern.clone()],
                Vec::new(),
            )
            .is_ok_and(|scope| scope.may_contain(&normalized_dir)),
            Self::And(left, right) => {
                left.may_contain_dir(&normalized_dir) && right.may_contain_dir(&normalized_dir)
            }
            Self::Diff(left, _) => left.may_contain_dir(&normalized_dir),
            Self::Union(left, right) => {
                left.may_contain_dir(&normalized_dir) || right.may_contain_dir(&normalized_dir)
            }
        }
    }

    /// Attempts to lower a flat union/difference fileset expression into a canonical [`ProjectionScope`].
    #[must_use]
    pub fn to_projection_scope(&self, tier: ProjectionTier) -> Option<ProjectionScope> {
        let mut includes = Vec::new();
        let mut excludes = Vec::new();
        if !collect_scope_terms(self, false, &mut includes, &mut excludes) {
            return None;
        }
        if includes.is_empty() && excludes.is_empty() {
            return Some(ProjectionScope::whole(tier));
        }
        Some(
            ProjectionScope::restricted(tier, includes, excludes)
                .ok()?
                .canonicalize(),
        )
    }
}

fn collect_scope_terms(
    expr: &FilesetExpr,
    negated: bool,
    includes: &mut Vec<String>,
    excludes: &mut Vec<String>,
) -> bool {
    match expr {
        FilesetExpr::All if !negated => true,
        FilesetExpr::Root(prefix) => {
            let target = if negated { excludes } else { includes };
            target.push(if prefix == "." {
                "**".to_owned()
            } else {
                format!("{prefix}/**")
            });
            true
        }
        FilesetExpr::Files(dir) => {
            let target = if negated { excludes } else { includes };
            target.push(format!("files:{dir}"));
            true
        }
        FilesetExpr::File(exact) => {
            let target = if negated { excludes } else { includes };
            target.push(exact.clone());
            true
        }
        FilesetExpr::Extension(ext) => {
            let target = if negated { excludes } else { includes };
            target.push(format!("*.{ext}"));
            true
        }
        FilesetExpr::ScopePattern(pattern) => {
            let target = if negated { excludes } else { includes };
            target.push(pattern.clone());
            true
        }
        FilesetExpr::Union(left, right) if !negated => {
            collect_scope_terms(left, false, includes, excludes)
                && collect_scope_terms(right, false, includes, excludes)
        }
        FilesetExpr::Diff(left, right) if !negated => {
            collect_scope_terms(left, false, includes, excludes)
                && collect_scope_terms(right, true, includes, excludes)
        }
        _ => false,
    }
}

fn matches_immediate_dir_child(path: &str, dir: &str) -> bool {
    if dir == "." || dir.is_empty() {
        return !path.contains('/');
    }
    match path
        .strip_prefix(dir)
        .and_then(|rest| rest.strip_prefix('/'))
    {
        Some(child) => !child.is_empty() && !child.contains('/'),
        None => false,
    }
}

pub(super) fn normalize_query_path(raw: &str) -> String {
    let mut cleaned = raw.trim().replace('\\', "/");
    while let Some(stripped) = cleaned.strip_prefix("./") {
        cleaned = stripped.to_owned();
    }
    cleaned.trim_matches('/').to_owned()
}

/// Evaluates glob patterns supporting `*` (single component), `**` (multi-component), and `?`.
#[must_use]
pub fn evaluate_glob_match(pattern: &str, candidate: &str) -> bool {
    glob_match_bytes(pattern.as_bytes(), candidate.as_bytes())
}

fn glob_match_bytes(pattern: &[u8], text: &[u8]) -> bool {
    let mut pat_idx = 0usize;
    let mut txt_idx = 0usize;
    let mut star_pat: Option<usize> = None;
    let mut star_txt = 0usize;
    let mut star_is_double = false;

    while txt_idx < text.len() {
        if pat_idx + 1 < pattern.len() && pattern[pat_idx] == b'*' && pattern[pat_idx + 1] == b'*' {
            while pat_idx + 1 < pattern.len()
                && pattern[pat_idx] == b'*'
                && pattern[pat_idx + 1] == b'*'
            {
                pat_idx += 2;
                if pat_idx < pattern.len() && pattern[pat_idx] == b'/' {
                    pat_idx += 1;
                }
            }
            star_pat = Some(pat_idx);
            star_txt = txt_idx;
            star_is_double = true;
            continue;
        }
        if pat_idx < pattern.len() && pattern[pat_idx] == b'*' {
            star_pat = Some(pat_idx + 1);
            star_txt = txt_idx;
            star_is_double = false;
            pat_idx += 1;
            continue;
        }
        if pat_idx < pattern.len()
            && (pattern[pat_idx] == b'?' && text[txt_idx] != b'/'
                || pattern[pat_idx] == text[txt_idx])
        {
            pat_idx += 1;
            txt_idx += 1;
            continue;
        }
        if let Some(resume_pat) = star_pat {
            if !star_is_double && text[star_txt] == b'/' {
                return false;
            }
            star_txt += 1;
            txt_idx = star_txt;
            pat_idx = resume_pat;
            continue;
        }
        return false;
    }

    while pat_idx < pattern.len() && (pattern[pat_idx] == b'*' || pattern[pat_idx] == b'/') {
        if pattern[pat_idx] == b'/' && (pat_idx == 0 || pattern[pat_idx - 1] != b'*') {
            break;
        }
        pat_idx += 1;
    }
    pat_idx == pattern.len()
}
