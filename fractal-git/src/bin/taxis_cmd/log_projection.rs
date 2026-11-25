//! Module: taxis_cmd::log_projection — Slice Verdicts for `taxis log`
//! File Path: src/bin/taxis_cmd/log_projection.rs
//! Architecture Role: Bridges `fg-algorithms`' projection classifier to the CLI's already-parsed
//!   commit records, so `--scope` can label commits without re-reading the graph.
//! Dependencies & Triggers: Called by `log::handle_log` when the caller passed `--scope`.
//! Responsibilities: Answer "did this commit change anything in my slice" per record, and report
//!   how many commits are present but outside it.
//! Exit Semantics & Design Rationale:
//!   - The verdict is computed from the records the walk already produced. Re-walking to classify
//!     would double the object reads of the one command that most needs to stay fast.
//!   - A commit whose tree cannot be read is classified `Visible`, not `OutsideScope`. Reporting a
//!     corrupt commit as "nothing changed here" would hide damage behind a slice boundary.
//!   - The number of out-of-scope commits is printed even when the caller did not ask for it. A
//!     slice that silently drops 97 percent of the history looks exactly like a quiet repository,
//!     and those two situations call for opposite decisions.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-ALG-001`: DAG traversal and generation pruning
//! - `FGT-COR-001`: Core data model and error contract guard

use fg_algorithms::traverse::{commit_tree_oid, tree_diff_touches_scope};
use fg_core::models::{FastOidMap, Oid, ProjectionScope};

use super::commit_walk::CommitRecord;
use super::repo_view::RepoView;

/// One record's verdict against a slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SliceVerdict {
    /// The commit changed at least one path the scope admits.
    Visible,
    /// The commit is present and reachable but changed nothing the scope admits.
    OutsideScope,
}

/// Per-commit verdicts plus the totals a caller needs to report honestly.
pub(crate) struct SliceReport {
    /// Verdict for every record, in the order the records arrived.
    pub(crate) verdicts: Vec<SliceVerdict>,
    /// Commits that changed something inside the slice.
    pub(crate) visible: usize,
    /// Commits that exist but changed nothing inside it.
    pub(crate) outside: usize,
}

impl SliceReport {
    /// Renders the one-line summary printed below the history.
    ///
    /// Always printed, never conditional: the whole point is that a reader cannot mistake a slice
    /// for the complete history.
    pub(crate) fn summary(&self, scope: &ProjectionScope) -> String {
        let patterns = if scope.is_whole() {
            "the whole tree".to_string()
        } else {
            scope.include_patterns.join(", ")
        };
        format!(
            "slice {} ({}): {} visible, {} present but outside",
            scope.tier.as_str(),
            patterns,
            self.visible,
            self.outside
        )
    }
}

/// Classifies every record against `scope` using $O(\Delta_{\text{scoped}})$ tree-OID pruning.
///
/// Unchanged subtree OIDs and out-of-scope directories are skipped without reading tree payloads;
/// unreadable trees resolve conservatively to `Visible` so corrupt history is never hidden.
pub(crate) fn classify_records(
    view: &RepoView,
    records: &[CommitRecord],
    scope: &ProjectionScope,
) -> SliceReport {
    let mut parent_tree_cache: FastOidMap<Option<Oid>> = FastOidMap::default();
    let mut verdicts = Vec::with_capacity(records.len());
    let mut visible = 0usize;
    let read_tree = |tree_oid: &Oid| -> fg_core::error::FractalResult<Vec<u8>> {
        Ok(view.object(tree_oid)?.payload)
    };

    for record in records {
        let verdict =
            classify_record_scoped(view, record, scope, &mut parent_tree_cache, &read_tree);
        if verdict == SliceVerdict::Visible {
            visible += 1;
        }
        verdicts.push(verdict);
    }

    SliceReport {
        verdicts,
        visible,
        outside: records.len() - visible,
    }
}

fn classify_record_scoped<F>(
    view: &RepoView,
    record: &CommitRecord,
    scope: &ProjectionScope,
    parent_tree_cache: &mut FastOidMap<Option<Oid>>,
    read_tree: &F,
) -> SliceVerdict
where
    F: Fn(&Oid) -> fg_core::error::FractalResult<Vec<u8>>,
{
    if record.parents.is_empty() {
        return match tree_diff_touches_scope(None, &record.tree, scope, read_tree) {
            Ok(false) => SliceVerdict::OutsideScope,
            Ok(true) | Err(_) => SliceVerdict::Visible,
        };
    }

    if record.parents.len() == 1 {
        let single_parent_tree = cached_parent_tree(view, &record.parents[0], parent_tree_cache);
        if single_parent_tree == Some(record.tree) {
            return SliceVerdict::OutsideScope;
        }
        return match tree_diff_touches_scope(
            single_parent_tree.as_ref(),
            &record.tree,
            scope,
            read_tree,
        ) {
            Ok(false) => SliceVerdict::OutsideScope,
            Ok(true) | Err(_) => SliceVerdict::Visible,
        };
    }

    let mut compared_any = false;
    for parent in &record.parents {
        let Some(parent_tree) = cached_parent_tree(view, parent, parent_tree_cache) else {
            continue;
        };
        compared_any = true;
        match tree_diff_touches_scope(Some(&parent_tree), &record.tree, scope, read_tree) {
            Ok(true) | Err(_) => return SliceVerdict::Visible,
            Ok(false) => {}
        }
    }

    if !compared_any {
        return match tree_diff_touches_scope(None, &record.tree, scope, read_tree) {
            Ok(false) => SliceVerdict::OutsideScope,
            Ok(true) | Err(_) => SliceVerdict::Visible,
        };
    }

    SliceVerdict::OutsideScope
}

fn cached_parent_tree(
    view: &RepoView,
    parent: &Oid,
    cache: &mut FastOidMap<Option<Oid>>,
) -> Option<Oid> {
    if let Some(cached) = cache.get(parent) {
        return *cached;
    }
    let resolved = view.object(parent).ok().and_then(|object| {
        if object.kind == fg_core::models::ObjectKind::Commit {
            commit_tree_oid(&object.payload).ok()
        } else {
            None
        }
    });
    cache.insert(*parent, resolved);
    resolved
}
