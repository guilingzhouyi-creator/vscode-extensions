//! Module: taxis_cmd::worktree_projection::parent — WKTR Parent Subsumption & Exclude Inheritance
//! File Path: src/bin/taxis_cmd/worktree_projection/parent.rs
//! Architecture Role: Resolves parent fractal worktrees from shared `WKTR` sections,
//!   inherits `--exclude` patterns downward, and verifies strict scope subsumption.

use std::path::Path;

use fg_native::{RepoDocument, WktrSection, WorktreeRecord};
use fg_topology::{FractalRef, PolicyVaultStore, ScopeProjection, TopologyVerifier};

/// Loads `WKTR` registry from the shared common repository container if present.
#[must_use]
pub fn load_common_wktr(git_dir: &Path) -> Option<WktrSection> {
    let common_dir = PolicyVaultStore::resolve_common_repo_dir(git_dir);
    let container_path = fg_native::container_path(&common_dir);
    RepoDocument::load_wktr_section(&container_path)
        .ok()
        .or_else(|| RepoDocument::load_wktr_section(&fg_native::container_path(git_dir)).ok())
}

/// Finds a registered parent worktree in `WKTR`, inherits any parent exclusions, and enforces
/// strict parent-to-child scope subsumption before creating directories.
pub fn enforce_registered_parent_and_inherit_excludes(
    store: (&Path, Option<&WktrSection>),
    fractal_ref: Option<&FractalRef>,
    child_projection: &mut ScopeProjection,
) -> Result<(), String> {
    let Some(child_ref) = fractal_ref else {
        return Ok(());
    };
    let Some(parent_ref) = derive_parent_fractal_ref(child_ref) else {
        return Ok(());
    };
    let loaded_fallback;
    let wktr = match store.1 {
        Some(cached) => cached,
        None => {
            loaded_fallback = load_common_wktr(store.0);
            let Some(ref loaded) = loaded_fallback else {
                return Ok(());
            };
            loaded
        }
    };
    let Some(parent_record) = find_record_by_ref(wktr, &parent_ref) else {
        return Ok(());
    };

    for excl in &parent_record.exclude_patterns {
        if !child_projection
            .exclude_patterns
            .iter()
            .any(|existing| existing == excl)
        {
            child_projection.exclude_patterns.push(excl.clone());
        }
    }

    let parent_scope = if parent_record.is_full {
        ScopeProjection::full().with_excludes(parent_record.exclude_patterns.clone())
    } else {
        ScopeProjection::scoped(parent_record.scopes.clone())
            .with_excludes(parent_record.exclude_patterns.clone())
    };
    TopologyVerifier::assert_parent_worktree_subsumption(
        &parent_scope,
        child_projection,
        &parent_ref.to_git_ref(),
        &child_ref.to_git_ref(),
    )
    .map_err(|err| format!("Worktree scope rejected against parent worktree (FGT-TOP-001): {err}"))
}

fn derive_parent_fractal_ref(child: &FractalRef) -> Option<FractalRef> {
    match child {
        FractalRef::SubAgentWorktree {
            cell_id, card_id, ..
        } => Some(FractalRef::CardWorktree {
            cell_id: cell_id.clone(),
            card_id: card_id.clone(),
        }),
        FractalRef::CardWorktree { cell_id, .. } => Some(FractalRef::CellMain {
            cell_id: cell_id.clone(),
        }),
        FractalRef::CellMain { .. } => Some(FractalRef::Trunk),
        _ => None,
    }
}

fn find_record_by_ref<'a>(
    wktr: &'a WktrSection,
    fractal_ref: &FractalRef,
) -> Option<&'a WorktreeRecord> {
    let full = fractal_ref.to_git_ref();
    if let Some(found) = wktr.find_by_fractal_ref(&full) {
        return Some(found);
    }
    if let Some(short) = full.strip_prefix("refs/heads/") {
        return wktr.find_by_fractal_ref(short);
    }
    None
}
