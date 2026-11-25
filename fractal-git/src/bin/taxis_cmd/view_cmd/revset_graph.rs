//! Module: taxis_cmd::view_cmd::revset_graph — ODB Revset Graph Adapter
//! File Path: src/bin/taxis_cmd/view_cmd/revset_graph.rs
//! Architecture Role: Adapts [`RepoView`] to `fg_algorithms::query::RevsetGraph` with
//!   optional binary `commit-graph` priming, single-decode commit metadata caching, and
//!   $O(\Delta_{\text{scoped}})$ tree-OID and scope pruning for `taxis view commits`.

use std::cell::RefCell;
use std::sync::Arc;

use fg_algorithms::query::{FilesetExpr, RevsetGraph};
use fg_algorithms::traverse::{tree_diff_touches_fileset, tree_diff_touches_scope};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FastOidMap, FastOidSet, ObjectKind, Oid, ProjectionScope};
use fg_object::SmallParentList;
use fg_storage::CommitGraphReader;

use super::super::commit_walk::open_commit_graph;
use super::super::repo_view::RepoView;

/// Adapts native ODB commits/trees to [`RevsetGraph`].
pub(super) struct RepoRevsetGraph<'a> {
    view: &'a RepoView,
    commit_graph: Option<CommitGraphReader>,
    meta_cache: RefCell<FastOidMap<(Oid, SmallParentList)>>,
}

impl<'a> RepoRevsetGraph<'a> {
    pub(super) fn open(view: &'a RepoView) -> Self {
        let commit_graph = open_commit_graph(view).filter(|reader| reader.base_graph_count() == 0);
        Self {
            view,
            commit_graph,
            meta_cache: RefCell::new(FastOidMap::default()),
        }
    }

    fn read_shared_object(&self, oid: &Oid) -> FractalResult<(ObjectKind, Arc<[u8]>)> {
        let Some(entry) = self.view.object_shared(oid)? else {
            return Err(missing_object_err(oid));
        };
        Ok(entry)
    }

    /// Resolves `(tree_oid, parents)` for `commit` via `meta_cache`, binary `commit-graph`,
    /// or at most one ODB commit read.
    fn commit_meta(&self, commit: &Oid) -> FractalResult<(Oid, SmallParentList)> {
        if let Some(cached) = self.meta_cache.borrow().get(commit).cloned() {
            return Ok(cached);
        }
        if let Some(reader) = &self.commit_graph {
            if let Some(entry) = reader
                .find_position(commit)
                .and_then(|pos| reader.get_entry(pos))
            {
                let meta = (entry.tree_oid, SmallParentList::from(entry.parent_oids));
                self.meta_cache.borrow_mut().insert(*commit, meta.clone());
                return Ok(meta);
            }
        }
        let (kind, payload) = self.read_shared_object(commit)?;
        if kind != ObjectKind::Commit {
            return Err(expected_commit_err(commit));
        }
        let meta = parse_commit_tree_and_parents(&payload)?;
        self.meta_cache.borrow_mut().insert(*commit, meta.clone());
        Ok(meta)
    }

    fn is_commit(&self, oid: &Oid) -> bool {
        if let Some(reader) = &self.commit_graph {
            if reader.find_position(oid).is_some() {
                return true;
            }
        }
        self.commit_meta(oid).is_ok()
    }

    /// Reads `(tree_oid, parents, subject)` for display of matched commits.
    pub(super) fn commit_summary_of(
        &self,
        commit: &Oid,
    ) -> FractalResult<(Oid, SmallParentList, String)> {
        let (kind, payload) = self.read_shared_object(commit)?;
        if kind != ObjectKind::Commit {
            return Err(expected_commit_err(commit));
        }
        let cached = self.meta_cache.borrow().get(commit).cloned();
        let (tree, parents) = match cached {
            Some(entry) => entry,
            None => {
                let parsed = parse_commit_tree_and_parents(&payload)?;
                self.meta_cache.borrow_mut().insert(*commit, parsed.clone());
                parsed
            }
        };
        let subject = extract_commit_subject(&payload);
        Ok((tree, parents, subject))
    }

    fn commit_tree_diff_any<F>(&self, commit: &Oid, mut matches_diff: F) -> FractalResult<bool>
    where
        F: FnMut(Option<&Oid>, &Oid) -> FractalResult<bool>,
    {
        let (tree, parents) = self.commit_meta(commit)?;
        if parents.is_empty() {
            return matches_diff(None, &tree);
        }
        for parent in &parents {
            let (parent_tree, _) = self.commit_meta(&parent)?;
            if parents.len() == 1 && parent_tree == tree {
                return Ok(false);
            }
            if matches_diff(Some(&parent_tree), &tree)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn commit_touches_scope(
        &self,
        commit: &Oid,
        scope: &ProjectionScope,
    ) -> FractalResult<bool> {
        let read_tree = |tree_oid: &Oid| -> FractalResult<Arc<[u8]>> {
            Ok(self.read_shared_object(tree_oid)?.1)
        };
        self.commit_tree_diff_any(commit, |parent_tree, tree| {
            tree_diff_touches_scope(parent_tree, tree, scope, &read_tree)
        })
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
        if let Some(reader) = &self.commit_graph {
            if let Some(parents) = reader
                .find_position(commit)
                .and_then(|pos| reader.get_parents(pos))
            {
                return parents.as_slice().to_vec();
            }
        }
        if let Some(parents) = self
            .meta_cache
            .borrow()
            .get(commit)
            .map(|(_, parents)| parents.as_slice().to_vec())
        {
            return parents;
        }
        self.commit_meta(commit)
            .map(|(_, parents)| parents.as_slice().to_vec())
            .unwrap_or_default()
    }

    fn all_heads(&self) -> Vec<Oid> {
        let mut tips = Vec::new();
        let mut seen = FastOidSet::default();
        if let Ok(Some(head_oid)) = self.view.head_commit() {
            if seen.insert(head_oid) {
                tips.push(head_oid);
            }
        }
        if let Ok(refs) = self.view.list_all_refs() {
            for (_, oid) in refs {
                if !seen.contains(&oid) && self.is_commit(&oid) {
                    seen.insert(oid);
                    tips.push(oid);
                }
            }
        }
        tips
    }

    fn commit_touches_fileset(&self, commit: &Oid, fileset: &FilesetExpr) -> FractalResult<bool> {
        let read_tree = |tree_oid: &Oid| -> FractalResult<Arc<[u8]>> {
            Ok(self.read_shared_object(tree_oid)?.1)
        };
        self.commit_tree_diff_any(commit, |parent_tree, tree| {
            tree_diff_touches_fileset(parent_tree, tree, fileset, &read_tree)
        })
    }
}

/// Parses only the `tree` and `parent` headers of a raw Git commit payload.
fn parse_commit_tree_and_parents(payload: &[u8]) -> FractalResult<(Oid, SmallParentList)> {
    let mut tree: Option<Oid> = None;
    let mut parents = SmallParentList::new();
    let mut saw_separator = false;

    for line in payload.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            saw_separator = true;
            break;
        }
        let line_str = std::str::from_utf8(line)
            .map_err(|_| commit_codec_err("commit header contains non-UTF-8 bytes"))?;
        if let Some(rest) = line_str.strip_prefix("tree ") {
            tree = Some(Oid::from_hex(rest.trim())?);
        } else if let Some(rest) = line_str.strip_prefix("parent ") {
            parents.push(Oid::from_hex(rest.trim())?);
        }
    }

    let tree_oid = tree.ok_or_else(|| commit_codec_err("commit payload has no 'tree' header"))?;
    if !saw_separator {
        return Err(commit_codec_err(
            "commit payload has no blank line after its header",
        ));
    }
    Ok((tree_oid, parents))
}

#[cold]
fn missing_object_err(oid: &Oid) -> FractalError {
    FractalError::ObjectCodec(format!("missing object {}", oid.to_hex()))
}

#[cold]
fn expected_commit_err(commit: &Oid) -> FractalError {
    FractalError::CorruptStore(format!("expected commit object for {}", commit.to_hex()))
}

#[cold]
fn commit_codec_err(msg: &'static str) -> FractalError {
    FractalError::ObjectCodec(msg.into())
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

#[cfg(test)]
#[path = "revset_graph_tests.rs"]
mod tests;
