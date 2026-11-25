//! Module: taxis_cmd::view_cmd::revset_graph — ODB Revset Graph Adapter
//! File Path: src/bin/taxis_cmd/view_cmd/revset_graph.rs
//! Architecture Role: Adapts [`RepoView`] to `fg_algorithms::query::RevsetGraph` with
//!   $O(\Delta_{\text{scoped}})$ tree-OID and scope pruning for `taxis view commits`.

use fg_algorithms::query::{FilesetExpr, RevsetGraph};
use fg_algorithms::traverse::{tree_diff_touches_fileset, tree_diff_touches_scope};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{parse_commit_header, CommitHeader, ObjectKind, Oid, ProjectionScope};

use super::super::repo_view::RepoView;

/// Adapts native ODB commits/trees to [`RevsetGraph`].
pub(super) struct RepoRevsetGraph<'a> {
    view: &'a RepoView,
}

impl<'a> RepoRevsetGraph<'a> {
    pub(super) fn open(view: &'a RepoView) -> Self {
        Self { view }
    }

    pub(super) fn header_and_subject_of(
        &self,
        commit: &Oid,
    ) -> FractalResult<(CommitHeader, String)> {
        let commit_object = self.view.object(commit)?;
        if commit_object.kind != ObjectKind::Commit {
            return Err(FractalError::CorruptStore(format!(
                "expected commit object for {}",
                commit.to_hex()
            )));
        }
        let header = parse_commit_header(&commit_object.payload)?;
        let subject = extract_commit_subject(&commit_object.payload);
        Ok((header, subject))
    }

    pub(super) fn commit_touches_scope(
        &self,
        commit: &Oid,
        scope: &ProjectionScope,
    ) -> FractalResult<bool> {
        let (header, _) = self.header_and_subject_of(commit)?;
        let read_tree =
            |tree_oid: &Oid| -> FractalResult<Vec<u8>> { Ok(self.view.object(tree_oid)?.payload) };
        if header.parents.is_empty() {
            return tree_diff_touches_scope(None, &header.tree, scope, &read_tree);
        }
        for parent in &header.parents {
            let (parent_header, _) = self.header_and_subject_of(parent)?;
            let parent_tree = parent_header.tree;
            if header.parents.len() == 1 && parent_tree == header.tree {
                return Ok(false);
            }
            if tree_diff_touches_scope(Some(&parent_tree), &header.tree, scope, &read_tree)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl RevsetGraph for RepoRevsetGraph<'_> {
    fn resolve_symbol(&self, symbol: &str) -> FractalResult<Option<Oid>> {
        let target = if symbol == "@" { "HEAD" } else { symbol };
        match self.view.resolve(target) {
            Ok(oid) => Ok(Some(oid)),
            Err(_) => Ok(None),
        }
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.header_and_subject_of(commit)
            .map(|(header, _)| header.parents)
            .unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        let mut tips = Vec::new();
        if let Ok(Some(head_oid)) = self.view.head_commit() {
            tips.push(head_oid);
        }
        if let Ok(refs) = self.view.list_all_refs() {
            for (_, oid) in refs {
                if self.header_and_subject_of(&oid).is_ok() && !tips.contains(&oid) {
                    tips.push(oid);
                }
            }
        }
        tips
    }

    fn commit_touches_fileset(&self, commit: &Oid, fileset: &FilesetExpr) -> FractalResult<bool> {
        let (header, _) = self.header_and_subject_of(commit)?;
        let read_tree =
            |tree_oid: &Oid| -> FractalResult<Vec<u8>> { Ok(self.view.object(tree_oid)?.payload) };
        if header.parents.is_empty() {
            return tree_diff_touches_fileset(None, &header.tree, fileset, &read_tree);
        }
        for parent in &header.parents {
            let (parent_header, _) = self.header_and_subject_of(parent)?;
            let parent_tree = parent_header.tree;
            if header.parents.len() == 1 && parent_tree == header.tree {
                return Ok(false);
            }
            if tree_diff_touches_fileset(Some(&parent_tree), &header.tree, fileset, &read_tree)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn extract_commit_subject(payload: &[u8]) -> String {
    let text = String::from_utf8_lossy(payload);
    let body = text.split_once("\n\n").map(|(_, msg)| msg).unwrap_or("");
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_owned()
}
