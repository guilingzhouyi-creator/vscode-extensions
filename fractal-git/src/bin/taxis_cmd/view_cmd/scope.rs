//! Module: taxis_cmd::view_cmd::scope — Active Scope, Base Tree & Overlay Loading
//! File Path: src/bin/taxis_cmd/view_cmd/scope.rs
//! Architecture Role: Resolves worktree/explicit `ProjectionScope` rules, flattens base trees, and
//!   opens read-only `.txo` ephemeral overlay sessions for `taxis view` subcommands.

use std::collections::BTreeMap;

use fg_core::models::{
    Oid, ProjectionScope, ProjectionTier, RepoMode, SparseRule, SparseRuleAction,
};
use fg_storage::{BaseTreeEntry, EphemeralOverlay, OverlayStore};

use super::super::repo_mode::resolve_repo_mode;
use super::super::repo_view::RepoView;
use super::super::tree_view::flatten_tree;

/// Computes the normalized worktree key used in `WKTR` relative to the primary repository root.
pub(super) fn relative_worktree_key(view: &RepoView) -> String {
    let common_parent = view
        .common_dir()
        .parent()
        .unwrap_or_else(|| view.work_root());
    match view.work_root().strip_prefix(common_parent) {
        Ok(rel) => rel
            .to_string_lossy()
            .replace('\\', "/")
            .trim_matches('/')
            .to_owned(),
        Err(_) => String::new(),
    }
}

/// Resolves active `WorktreeRecord`'s canonicalized `ProjectionScope`, if restricted.
pub(super) fn resolve_worktree_scope(
    view: &RepoView,
    worktree_rel: &str,
) -> Option<ProjectionScope> {
    let section = view.wktr_section().ok().flatten()?;
    let record = section
        .records()
        .iter()
        .find(|entry| entry.path.trim_matches('/') == worktree_rel)
        .or_else(|| {
            if worktree_rel.is_empty() {
                section.records().iter().find(|entry| entry.path.is_empty())
            } else {
                None
            }
        })?;
    let tier = record
        .projection_tier
        .unwrap_or(ProjectionTier::SystemTrunk);
    if record.is_full {
        return Some(ProjectionScope::whole(tier));
    }
    ProjectionScope::restricted(tier, record.scopes.clone(), record.exclude_patterns.clone())
        .ok()
        .map(|scope| scope.canonicalize())
}

/// Builds a canonical [`ProjectionScope`] from explicit `--scope` rules or falls back to the
/// active worktree scope when `explicit_rules` is empty.
pub(super) fn build_effective_scope(
    view: &RepoView,
    explicit_rules: &[String],
) -> Result<Option<ProjectionScope>, String> {
    if explicit_rules.is_empty() {
        let wt_rel = relative_worktree_key(view);
        return Ok(resolve_worktree_scope(view, &wt_rel));
    }

    let parsed_rules = explicit_rules
        .iter()
        .map(|raw| SparseRule::parse(raw))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| err.to_string())?;
    let mut includes = Vec::new();
    let mut excludes = Vec::new();
    for parsed in parsed_rules {
        let pattern = parsed.to_scope_pattern();
        match parsed.action {
            SparseRuleAction::Include => includes.push(pattern),
            SparseRuleAction::Exclude => excludes.push(pattern),
        }
    }
    if includes.is_empty() && !excludes.is_empty() {
        includes.push("**".to_owned());
    }
    if includes.is_empty() {
        return Ok(Some(ProjectionScope::whole(ProjectionTier::AgentCard)));
    }
    let scope = ProjectionScope::restricted(ProjectionTier::AgentCard, includes, excludes)
        .map_err(|err| err.to_string())?;
    Ok(Some(scope.canonicalize()))
}

/// Flattens a commit or root tree OID into overlay base map entries.
pub(super) fn load_base_tree_map(
    view: &RepoView,
    tree_oid: &Oid,
) -> Result<BTreeMap<String, BaseTreeEntry>, String> {
    if *tree_oid == Oid::ZERO {
        return Ok(BTreeMap::new());
    }
    let mut flat = BTreeMap::new();
    flatten_tree(view, tree_oid, "", &mut flat).map_err(|err| err.to_string())?;
    let mut base = BTreeMap::new();
    for (rel_path, entry) in flat {
        base.insert(
            rel_path,
            BaseTreeEntry {
                oid: entry.oid,
                mode: entry.mode,
            },
        );
    }
    Ok(base)
}

/// Loads a named ephemeral overlay session if `--session` is requested.
pub(super) fn load_optional_overlay(
    view: &RepoView,
    session: Option<&str>,
    base_commit: Oid,
) -> Result<Option<EphemeralOverlay>, String> {
    let Some(session_id) = session else {
        return Ok(None);
    };
    let mode = resolve_repo_mode(view.git_dir()).unwrap_or(RepoMode::Strict);
    if !mode.is_strict() {
        return Err(
            "ephemeral overlay '--session' inspection is available only in 'strict' repositories"
                .to_owned(),
        );
    }
    let store = OverlayStore::open_default(view.common_dir());
    let overlay = store
        .load_or_init(session_id, base_commit, 0)
        .map_err(|err| format!("load overlay session '{session_id}': {err}"))?;
    Ok(Some(overlay))
}
