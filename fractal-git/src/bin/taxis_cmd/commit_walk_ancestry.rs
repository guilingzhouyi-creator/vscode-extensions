//! Module: taxis_cmd::commit_walk_ancestry — Native Commit-Graph Ancestry & Merge-Base Queries
//! File Path: src/bin/taxis_cmd/commit_walk_ancestry.rs
//! Architecture Role: O(1)-cutoff commit-graph ancestry, O(distance) stale-graph fallback, and
//!   O(V+E) merge-base resolution with shallow/partial-store degradation.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-ALG-001`: DAG traversal and generation pruning
//! - `FGT-PRF-001`: Zero transient heap allocation on hot paths

use std::path::Path;

use fg_algorithms::query::FilesetExpr;
use fg_algorithms::traverse::{DagWalker, SmallParentList};
use fg_core::models::{FastOidMap, FastOidSet, ObjectKind, Oid};
use fg_storage::commit_graph::MAX_COMMIT_GRAPH_GENERATION;
use fg_storage::{ChangedPathBloomRef, CommitGraphChain, CommitGraphIndex, CommitGraphReader};

use super::super::repo_view::RepoView;
use super::{build_ccd_index, MAX_WALK_COMMITS};

#[cfg(test)]
#[path = "commit_walk_ancestry_tests.rs"]
mod ancestry_tests;

/// Reports whether `ancestor` is reachable from `descendant` in `view`.
pub fn is_ancestor_commit(view: &RepoView, ancestor: &Oid, descendant: &Oid) -> bool {
    if ancestor == descendant {
        return true;
    }
    let reader = open_commit_graph(view);
    if let Some(ref graph) = reader {
        if let Some(verdict) = try_is_ancestor_via_commit_graph(graph, ancestor, descendant) {
            return verdict;
        }
    }
    let mut parents_of =
        |oid: &Oid| -> SmallParentList { read_commit_parents(view, reader.as_ref(), oid) };
    DagWalker::is_ancestor(ancestor, descendant, &mut parents_of)
}

/// Evaluates ancestry against a validated commit-graph index when generations are finite.
fn try_is_ancestor_via_commit_graph(
    reader: &CommitGraphIndex,
    ancestor: &Oid,
    descendant: &Oid,
) -> Option<bool> {
    let (anc_gen, _) = reader.get_generation_and_parents(reader.find_position(ancestor)?)?;
    let (desc_gen, _) = reader.get_generation_and_parents(reader.find_position(descendant)?)?;
    if !is_prunable_generation(anc_gen) || !is_prunable_generation(desc_gen) {
        return None;
    }
    if anc_gen >= desc_gen {
        return Some(false);
    }
    let mut incomplete = false;
    let mut get_node = |oid: &Oid| -> Option<(u64, SmallParentList)> {
        let Some((generation, parents)) = reader
            .find_position(oid)
            .and_then(|pos| reader.get_generation_and_parents(pos))
            .filter(|(g, _)| is_prunable_generation(*g))
        else {
            incomplete = true;
            return None;
        };
        Some((u64::from(generation), parents))
    };
    let found = DagWalker::is_ancestor_with_generation_small(
        ancestor,
        descendant,
        u64::from(anc_gen),
        u64::from(desc_gen),
        &mut get_node,
    );
    found
        .then_some(true)
        .or_else(|| (!incomplete).then_some(false))
}

/// Reports whether a commit-graph generation number is strictly valid and non-saturated.
#[inline]
fn is_prunable_generation(generation: u32) -> bool {
    generation > 0 && generation < MAX_COMMIT_GRAPH_GENERATION
}

/// Reads parents of `oid`, consulting `reader` first and falling back to header-only ODB parsing.
fn read_commit_parents(
    view: &RepoView,
    reader: Option<&CommitGraphIndex>,
    oid: &Oid,
) -> SmallParentList {
    if let Some(parents) = reader.and_then(|g| g.get_parents(g.find_position(oid)?)) {
        return parents;
    }
    match view.object(oid) {
        Ok(obj) if obj.kind == ObjectKind::Commit => parse_commit_parents_only(&obj.payload),
        _ => SmallParentList::new(),
    }
}

/// Extracts only `parent <hex>` headers from a raw commit payload without string allocations.
fn parse_commit_parents_only(payload: &[u8]) -> SmallParentList {
    let mut parents = SmallParentList::new();
    for raw_line in payload.split(|&byte| byte == b'\n') {
        if raw_line.is_empty() {
            break;
        }
        let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if let Some(oid) = line
            .strip_prefix(b"parent ")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|hex| Oid::from_hex(hex.trim()).ok())
        {
            parents.push(oid);
        }
    }
    parents
}

/// Computes all minimal common ancestors (merge bases) of `left` and `right` in O(V+E) using
/// [`fg_algorithms::traverse::CcdIndex::merge_bases`], degrading cleanly on shallow/partial stores.
pub fn find_best_common_ancestors(view: &RepoView, left: &Oid, right: &Oid) -> Vec<Oid> {
    if left == right {
        return vec![*left];
    }
    match build_ccd_index(view, &[*left, *right]) {
        Ok(index) => index.merge_bases(left, right),
        Err(_) => find_merge_bases_partial(view, left, right),
    }
}

/// Partial-store / shallow-clone fallback merge-base solver in O(V+E) over cached local parents.
fn find_merge_bases_partial(view: &RepoView, left: &Oid, right: &Oid) -> Vec<Oid> {
    let reader = open_commit_graph(view);
    let mut cache: FastOidMap<SmallParentList> = FastOidMap::default();
    let left_seen = collect_local_ancestors(view, reader.as_ref(), (*left, &mut cache));
    let right_seen = collect_local_ancestors(view, reader.as_ref(), (*right, &mut cache));
    let common: FastOidSet = left_seen
        .into_iter()
        .filter(|oid| right_seen.contains(oid))
        .collect();
    if common.len() <= 1 {
        return common.into_iter().collect();
    }
    let mut dominated: FastOidSet = FastOidSet::default();
    let mut stack: Vec<Oid> = Vec::new();
    for &start in &common {
        if !dominated.contains(&start) {
            push_unseen_parents(&cache, &start, (&mut dominated, &mut stack));
            while let Some(cur) = stack.pop() {
                push_unseen_parents(&cache, &cur, (&mut dominated, &mut stack));
            }
        }
    }
    common
        .into_iter()
        .filter(|oid| !dominated.contains(oid))
        .collect()
}

/// Pushes unseen cached parents of `oid` onto `stack`, marking each in `dominated`.
fn push_unseen_parents(
    cache: &FastOidMap<SmallParentList>,
    oid: &Oid,
    state: (&mut FastOidSet, &mut Vec<Oid>),
) {
    let (dominated, stack) = state;
    if let Some(parents) = cache.get(oid) {
        for &parent in parents.as_slice() {
            if dominated.insert(parent) {
                stack.push(parent);
            }
        }
    }
}

/// Collects every locally readable ancestor of `tip`, caching parents in `cache`.
fn collect_local_ancestors(
    view: &RepoView,
    reader: Option<&CommitGraphIndex>,
    target: (Oid, &mut FastOidMap<SmallParentList>),
) -> FastOidSet {
    let (tip, cache) = target;
    let mut seen: FastOidSet = FastOidSet::default();
    let mut stack: Vec<Oid> = vec![tip];
    while let Some(cur) = stack.pop() {
        if !seen.insert(cur) || seen.len() > MAX_WALK_COMMITS {
            continue;
        }
        let parents = cache
            .entry(cur)
            .or_insert_with(|| read_commit_parents(view, reader, &cur));
        for &parent in parents.as_slice() {
            if !seen.contains(&parent) {
                stack.push(parent);
            }
        }
    }
    seen
}

/// Opens a validated commit-graph index (`Single` monolithic first, then `Chain` split graph)
/// in `common_dir`, falling back to `git_dir` when different.
pub(crate) fn open_commit_graph(view: &RepoView) -> Option<CommitGraphIndex> {
    let common_info = view.common_dir().join("objects/info");
    if let Some(index) = try_open_graph_in_info_dir(&common_info) {
        return Some(index);
    }
    let local_info = view.git_dir().join("objects/info");
    (local_info != common_info)
        .then(|| try_open_graph_in_info_dir(&local_info))
        .flatten()
}

fn try_open_graph_in_info_dir(info_dir: &Path) -> Option<CommitGraphIndex> {
    let monolithic = info_dir.join("commit-graph");
    if let Some(reader) = try_open_self_contained_graph(&monolithic) {
        return Some(CommitGraphIndex::Single(reader));
    }
    let chain_manifest = info_dir.join("commit-graphs/commit-graph-chain");
    if !chain_manifest.is_file() {
        return None;
    }
    match CommitGraphChain::open(info_dir, false) {
        Ok(chain) => Some(CommitGraphIndex::Chain(chain)),
        Err(err) => {
            fg_core::diag_debug!(
                "commit_walk",
                "unreadable split commit-graph chain under {}: {err}",
                info_dir.display()
            );
            None
        }
    }
}

/// Attempts to open a commit-graph at `graph_path`, rejecting unreadable or split/chained files.
fn try_open_self_contained_graph(graph_path: &Path) -> Option<CommitGraphReader> {
    if !graph_path.is_file() {
        return None;
    }
    match CommitGraphReader::open_fast(graph_path) {
        Ok(reader) if reader.base_graph_count() == 0 => Some(reader),
        Ok(reader) => {
            fg_core::diag_debug!(
                "commit_walk",
                "chained commit-graph ({}): {}",
                reader.base_graph_count(),
                graph_path.display()
            );
            None
        }
        Err(_) => {
            fg_core::diag_debug!(
                "commit_walk",
                "unreadable commit-graph: {}",
                graph_path.display()
            );
            None
        }
    }
}

/// Conservatively tests whether `expr` can match any path in a single-parent commit's Bloom filter.
///
/// Callers MUST ensure `parents.len() <= 1` before pruning with a `false` return, because Git's
/// `BIDX`/`BDAT` changed-path filters only summarize the diff against `parent[0]`.
pub(crate) fn fileset_may_match_bloom(expr: &FilesetExpr, bloom: ChangedPathBloomRef<'_>) -> bool {
    if bloom.is_empty_sentinel() {
        return matches!(expr, FilesetExpr::Not(_));
    }
    if bloom.is_truncated_sentinel() {
        return true;
    }
    match expr {
        FilesetExpr::None => false,
        FilesetExpr::File(path) => bloom.may_contain_path(path),
        FilesetExpr::Root(prefix) | FilesetExpr::Files(prefix) => {
            if prefix == "." || prefix.is_empty() {
                true
            } else {
                bloom.may_contain_path(prefix)
            }
        }
        FilesetExpr::Union(left, right) => {
            fileset_may_match_bloom(left, bloom) || fileset_may_match_bloom(right, bloom)
        }
        FilesetExpr::And(left, right) => {
            fileset_may_match_bloom(left, bloom) && fileset_may_match_bloom(right, bloom)
        }
        FilesetExpr::Diff(left, _) => fileset_may_match_bloom(left, bloom),
        FilesetExpr::All
        | FilesetExpr::Glob(_)
        | FilesetExpr::Extension(_)
        | FilesetExpr::ScopePattern(_)
        | FilesetExpr::Not(_) => true,
    }
}
