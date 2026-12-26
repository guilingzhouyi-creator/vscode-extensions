//! Module: taxis_cmd::view_cmd::revset_graph — ODB Revset Graph Adapter
//! File Path: src/bin/taxis_cmd/view_cmd/revset_graph.rs
//! Architecture Role: Adapts [`RepoView`] to `fg_algorithms::query::RevsetGraph` with
//!   optional binary `commit-graph` priming, single-decode commit metadata caching, and
//!   $O(\Delta_{\text{scoped}})$ tree-OID and scope pruning for `taxis view commits`.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use fg_algorithms::query::{FilesetExpr, RevsetGraph};
use fg_algorithms::traverse::{tree_diff_touches_fileset, tree_diff_touches_scope};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{
    FastFxHasher, FastFxMap, FastOidMap, FastOidSet, ObjectKind, Oid, ProjectionScope,
};
use fg_object::SmallParentList;
use fg_storage::CommitGraphIndex;

use super::super::commit_walk::open_commit_graph;
use super::super::repo_view::RepoView;

const MAX_TREE_DIFF_CACHE_ENTRIES: usize = 8192;

type TreeDiffCacheKey = (Option<Oid>, Oid, u64);
type TreeDiffCache = RefCell<FastFxMap<TreeDiffCacheKey, bool>>;

#[derive(Clone)]
pub(crate) struct CachedCommitMeta {
    pub(crate) tree_oid: Oid,
    pub(crate) parents: SmallParentList,
    pub(crate) timestamp_sec: Option<u64>,
}

fn predicate_cache_key<T: Hash>(tag: u8, predicate: &T) -> u64 {
    let mut hasher = FastFxHasher::default();
    tag.hash(&mut hasher);
    predicate.hash(&mut hasher);
    hasher.finish()
}

/// Adapts native ODB commits/trees to [`RevsetGraph`].
pub(crate) struct RepoRevsetGraph<'a> {
    view: &'a RepoView,
    commit_graph: Option<Arc<CommitGraphIndex>>,
    meta_cache: RefCell<FastOidMap<CachedCommitMeta>>,
    tree_diff_cache: TreeDiffCache,
}

impl<'a> RepoRevsetGraph<'a> {
    pub(crate) fn open(view: &'a RepoView) -> Self {
        let commit_graph = open_commit_graph(view).map(Arc::new);
        Self::with_shared_commit_graph(view, commit_graph)
    }

    pub(crate) fn with_shared_commit_graph(
        view: &'a RepoView,
        commit_graph: Option<Arc<CommitGraphIndex>>,
    ) -> Self {
        Self {
            view,
            commit_graph,
            meta_cache: RefCell::new(FastOidMap::default()),
            tree_diff_cache: RefCell::new(FastFxMap::default()),
        }
    }

    pub(crate) fn commit_meta_of(&self, commit: &Oid) -> FractalResult<CachedCommitMeta> {
        self.commit_meta(commit)
    }

    fn read_shared_object(&self, oid: &Oid) -> FractalResult<(ObjectKind, Arc<[u8]>)> {
        let Some(entry) = self.view.object_shared(oid)? else {
            return Err(missing_object_err(oid));
        };
        Ok(entry)
    }

    /// Resolves `(tree_oid, parents, timestamp_sec)` for `commit` via `meta_cache`, binary
    /// `commit-graph`, or at most one ODB commit read.
    fn commit_meta(&self, commit: &Oid) -> FractalResult<CachedCommitMeta> {
        if let Some(cached) = self.meta_cache.borrow().get(commit).cloned() {
            return Ok(cached);
        }
        if let Some(reader) = &self.commit_graph {
            if let Some(meta_entry) = reader
                .find_position(commit)
                .and_then(|pos| reader.get_meta(pos))
            {
                let meta = CachedCommitMeta {
                    tree_oid: meta_entry.tree_oid,
                    parents: meta_entry.parents,
                    timestamp_sec: Some(meta_entry.timestamp_sec),
                };
                self.meta_cache.borrow_mut().insert(*commit, meta.clone());
                return Ok(meta);
            }
        }
        let (kind, payload) = self.read_shared_object(commit)?;
        if kind != ObjectKind::Commit {
            return Err(expected_commit_err(commit));
        }
        let meta = parse_commit_meta(&payload)?;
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
    pub(crate) fn commit_summary_of(
        &self,
        commit: &Oid,
    ) -> FractalResult<(Oid, SmallParentList, String)> {
        let meta = self.commit_meta(commit)?;
        let (kind, payload) = self.read_shared_object(commit)?;
        if kind != ObjectKind::Commit {
            return Err(expected_commit_err(commit));
        }
        let subject = extract_commit_subject(&payload);
        Ok((meta.tree_oid, meta.parents, subject))
    }

    fn eval_cached_tree_diff<F>(
        &self,
        parent_tree: Option<Oid>,
        tree: Oid,
        pred_key: u64,
        mut matches_diff: F,
    ) -> FractalResult<bool>
    where
        F: FnMut(Option<&Oid>, &Oid) -> FractalResult<bool>,
    {
        let cache_key = (parent_tree, tree, pred_key);
        if let Some(&hit) = self.tree_diff_cache.borrow().get(&cache_key) {
            return Ok(hit);
        }
        let matched = matches_diff(parent_tree.as_ref(), &tree)?;
        let mut cache = self.tree_diff_cache.borrow_mut();
        if cache.len() < MAX_TREE_DIFF_CACHE_ENTRIES {
            cache.insert(cache_key, matched);
        }
        Ok(matched)
    }

    fn commit_tree_diff_any<F>(
        &self,
        commit: &Oid,
        pred_key: u64,
        mut matches_diff: F,
    ) -> FractalResult<bool>
    where
        F: FnMut(Option<&Oid>, &Oid) -> FractalResult<bool>,
    {
        let meta = self.commit_meta(commit)?;
        if meta.parents.is_empty() {
            return self.eval_cached_tree_diff(None, meta.tree_oid, pred_key, &mut matches_diff);
        }
        for &parent in meta.parents.as_slice() {
            let parent_meta = self.commit_meta(&parent)?;
            if meta.parents.len() == 1 && parent_meta.tree_oid == meta.tree_oid {
                return Ok(false);
            }
            if self.eval_cached_tree_diff(
                Some(parent_meta.tree_oid),
                meta.tree_oid,
                pred_key,
                &mut matches_diff,
            )? {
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
        let pred_key = predicate_cache_key(b'S', scope);
        let read_tree = |tree_oid: &Oid| -> FractalResult<Arc<[u8]>> {
            Ok(self.read_shared_object(tree_oid)?.1)
        };
        self.commit_tree_diff_any(commit, pred_key, |parent_tree, tree| {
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

    fn parents_small(&self, commit: &Oid) -> SmallParentList {
        if let Some(reader) = &self.commit_graph {
            if let Some(parents) = reader
                .find_position(commit)
                .and_then(|pos| reader.get_parents(pos))
            {
                return parents;
            }
        }
        if let Some(parents) = self
            .meta_cache
            .borrow()
            .get(commit)
            .map(|meta| meta.parents.clone())
        {
            return parents;
        }
        self.commit_meta(commit)
            .map(|meta| meta.parents)
            .unwrap_or_default()
    }

    fn parents(&self, commit: &Oid) -> Vec<Oid> {
        self.parents_small(commit).into_vec()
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
        if let Some(ref reader) = self.commit_graph {
            if let Some(pos) = reader.find_position(commit) {
                let meta = self.commit_meta(commit)?;
                if meta.parents.len() <= 1 {
                    if let Some(bloom) = reader.changed_paths_bloom(pos) {
                        if !super::super::commit_walk::fileset_may_match_bloom(fileset, bloom) {
                            return Ok(false);
                        }
                    }
                }
            }
        }
        let pred_key = predicate_cache_key(b'F', fileset);
        let read_tree = |tree_oid: &Oid| -> FractalResult<Arc<[u8]>> {
            Ok(self.read_shared_object(tree_oid)?.1)
        };
        self.commit_tree_diff_any(commit, pred_key, |parent_tree, tree| {
            tree_diff_touches_fileset(parent_tree, tree, fileset, &read_tree)
        })
    }

    fn commit_timestamp(&self, commit: &Oid) -> Option<u64> {
        if let Some(ts) = self
            .meta_cache
            .borrow()
            .get(commit)
            .and_then(|meta| meta.timestamp_sec)
        {
            return Some(ts);
        }
        self.commit_meta(commit).ok()?.timestamp_sec
    }
}

/// Parses `tree`, `parent`, and optional `committer` timestamp headers of a raw Git commit payload.
fn parse_commit_meta(payload: &[u8]) -> FractalResult<CachedCommitMeta> {
    let mut tree: Option<Oid> = None;
    let mut parents = SmallParentList::new();
    let mut timestamp_sec: Option<u64> = None;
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
        } else if let Some(rest) = line_str.strip_prefix("committer ") {
            timestamp_sec = parse_committer_timestamp_sec(rest);
        }
    }

    let tree_oid = tree.ok_or_else(|| commit_codec_err("commit payload has no 'tree' header"))?;
    if !saw_separator {
        return Err(commit_codec_err(
            "commit payload has no blank line after its header",
        ));
    }
    Ok(CachedCommitMeta {
        tree_oid,
        parents,
        timestamp_sec,
    })
}

fn parse_committer_timestamp_sec(rest: &str) -> Option<u64> {
    let ts_str = rest.split_whitespace().rev().nth(1)?;
    let ts_i64 = ts_str.parse::<i64>().ok()?;
    Some(ts_i64.max(0) as u64)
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
