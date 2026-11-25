//! Module: fg-algorithms::query::revset_graph — Dense u32 CSR & RoaringBitmap Revset Index
//! Architecture Role: Wraps dense `u32` flat-CSR topology built by `revset_csr` and executes
//!   iterative ancestor, descendant, tip, root, merge, and fileset-pushdown operators over
//!   `RoaringBitmap`.

#[path = "revset_csr.rs"]
mod csr;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use roaring::RoaringBitmap;

use self::csr::{collect_csr_data, csr_slice, CsrGraphData};
use super::super::fileset::FilesetExpr;
use super::{RevsetExpr, RevsetGraph};

/// Dense `u32` flat-CSR index of reachable commits preserving exact discovery order `0..n`.
///
/// Indices `0..reachable_len` are reachable from `all_heads()` and `HEAD`. Indices
/// `reachable_len..oids.len()` (when present) hold commits seeded exclusively from unreachable
/// `RevsetExpr::Symbol` literals so explicit symbol/range queries work without polluting
/// `all()`, `heads()`, `roots()`, `merges()`, or `~x`.
pub(super) struct GraphIndex {
    csr_graph: CsrGraphData,
    pub(super) all_bitmap: RoaringBitmap,
}

impl GraphIndex {
    /// Collects reachable commits from `all_heads()`, `HEAD`, and any resolvable `Symbol`
    /// literals in `expr` not already reachable, calling `graph.parents()` at most once per node.
    pub(super) fn collect_for_expr<G: RevsetGraph>(graph: &G, expr: &RevsetExpr) -> Self {
        let csr_graph = collect_csr_data(graph, expr);
        let mut all_bitmap = RoaringBitmap::new();
        all_bitmap.insert_range(0..csr_graph.reachable_len);
        Self {
            csr_graph,
            all_bitmap,
        }
    }

    #[inline]
    pub(super) fn reachable_len(&self) -> u32 {
        self.csr_graph.reachable_len
    }

    #[inline]
    pub(super) fn oid_of(&self, idx: u32) -> Option<&Oid> {
        self.csr_graph.oids.get(idx as usize)
    }

    #[inline]
    pub(super) fn index_of(&self, oid: &Oid) -> Option<u32> {
        self.csr_graph.oid_to_idx.get(oid).copied()
    }

    #[inline]
    pub(super) fn raw_parent_count(&self, idx: u32) -> u16 {
        self.csr_graph
            .parent_counts
            .get(idx as usize)
            .copied()
            .unwrap_or(0)
    }

    #[inline]
    pub(super) fn parents_of(&self, idx: u32) -> &[u32] {
        csr_slice(
            &self.csr_graph.parent_offsets,
            &self.csr_graph.parent_ids,
            idx,
        )
    }

    #[inline]
    pub(super) fn children_of(&self, idx: u32) -> &[u32] {
        csr_slice(
            &self.csr_graph.child_offsets,
            &self.csr_graph.child_ids,
            idx,
        )
    }
}

/// Evaluates `heads()` over the reachable slice `0..reachable_len`.
pub(super) fn eval_tips(index: &GraphIndex) -> RoaringBitmap {
    let mut bitmap = RoaringBitmap::new();
    let reachable = index.reachable_len();
    for idx in 0..reachable {
        if index
            .children_of(idx)
            .iter()
            .all(|&child| child >= reachable)
        {
            bitmap.insert(idx);
        }
    }
    bitmap
}

pub(super) fn eval_roots(index: &GraphIndex) -> RoaringBitmap {
    let mut bitmap = RoaringBitmap::new();
    for idx in 0..index.reachable_len() {
        if index.raw_parent_count(idx) == 0 {
            bitmap.insert(idx);
        }
    }
    bitmap
}

pub(super) fn eval_merges(index: &GraphIndex) -> RoaringBitmap {
    let mut bitmap = RoaringBitmap::new();
    for idx in 0..index.reachable_len() {
        if index.raw_parent_count(idx) >= 2 {
            bitmap.insert(idx);
        }
    }
    bitmap
}

pub(super) fn resolve_symbol_bitmap<G: RevsetGraph>(
    graph: &G,
    index: &GraphIndex,
    symbol: &str,
) -> FractalResult<RoaringBitmap> {
    let Some(oid) = graph.resolve_symbol(symbol)? else {
        return Err(unresolved_symbol_err(symbol));
    };
    let mut bitmap = RoaringBitmap::new();
    if let Some(idx) = index.index_of(&oid) {
        bitmap.insert(idx);
    }
    Ok(bitmap)
}

#[cold]
fn unresolved_symbol_err(symbol: &str) -> FractalError {
    FractalError::PolicyViolation(format!("revset symbol '{symbol}' could not be resolved"))
}

pub(super) fn expand_direct_parents(index: &GraphIndex, seeds: &RoaringBitmap) -> RoaringBitmap {
    let mut out = RoaringBitmap::new();
    for idx in seeds.iter() {
        for &parent_idx in index.parents_of(idx) {
            out.insert(parent_idx);
        }
    }
    out
}

pub(super) fn expand_direct_children(index: &GraphIndex, seeds: &RoaringBitmap) -> RoaringBitmap {
    let mut out = RoaringBitmap::new();
    for idx in seeds.iter() {
        for &child_idx in index.children_of(idx) {
            out.insert(child_idx);
        }
    }
    out
}

pub(super) fn expand_ancestors(index: &GraphIndex, seeds: &RoaringBitmap) -> RoaringBitmap {
    let mut visited = RoaringBitmap::new();
    let mut stack = Vec::with_capacity(seeds.len() as usize);
    for idx in seeds.iter() {
        if visited.insert(idx) {
            stack.push(idx);
        }
    }
    while let Some(idx) = stack.pop() {
        for &parent_idx in index.parents_of(idx) {
            if visited.insert(parent_idx) {
                stack.push(parent_idx);
            }
        }
    }
    visited
}

pub(super) fn expand_descendants(index: &GraphIndex, seeds: &RoaringBitmap) -> RoaringBitmap {
    let mut visited = RoaringBitmap::new();
    let mut stack = Vec::with_capacity(seeds.len() as usize);
    for idx in seeds.iter() {
        if visited.insert(idx) {
            stack.push(idx);
        }
    }
    while let Some(idx) = stack.pop() {
        for &child_idx in index.children_of(idx) {
            if visited.insert(child_idx) {
                stack.push(child_idx);
            }
        }
    }
    visited
}

/// Filters `candidates` by whether each commit's touched paths match `fileset` (`want_match`).
pub(super) fn filter_bitmap_by_fileset<G: RevsetGraph>(
    graph: &G,
    index: &GraphIndex,
    query: (&RoaringBitmap, &FilesetExpr, bool),
) -> FractalResult<RoaringBitmap> {
    let (candidates, fileset, want_match) = query;
    let mut out = RoaringBitmap::new();
    for idx in candidates.iter() {
        if let Some(oid) = index.oid_of(idx) {
            if graph.commit_touches_fileset(oid, fileset)? == want_match {
                out.insert(idx);
            }
        }
    }
    Ok(out)
}
