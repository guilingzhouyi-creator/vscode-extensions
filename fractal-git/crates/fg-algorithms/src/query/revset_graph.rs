//! Module: fg-algorithms::query::revset_graph — Dense u32 CSR & RoaringBitmap Revset Index
//! Architecture Role: Wraps dense `u32` flat-CSR topology built by `revset_csr` and executes
//!   iterative ancestor, descendant, tip, root, merge, and fileset-pushdown operators over
//!   `RoaringBitmap`.

#[path = "revset_csr.rs"]
mod csr;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use roaring::RoaringBitmap;

#[cfg(test)]
use self::csr::CsrMemoryBreakdown;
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
    pub(super) fn node_count(&self) -> usize {
        self.csr_graph.oids.len()
    }

    #[inline]
    pub(super) fn index_of(&self, oid: &Oid) -> Option<u32> {
        self.csr_graph.oid_to_idx.as_ref()?.get(oid).copied()
    }

    #[cfg(test)]
    pub(super) fn memory_breakdown(&self) -> CsrMemoryBreakdown {
        self.csr_graph.memory_breakdown()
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

    #[inline]
    pub(super) fn is_poset_sound(&self) -> bool {
        self.csr_graph.poset_sound
    }

    #[inline]
    pub(super) fn generation_of(&self, idx: u32) -> Option<u32> {
        self.csr_graph.generations.get(idx as usize).copied()
    }

    #[inline]
    pub(super) fn ccd_of(&self, idx: u32) -> Option<u64> {
        self.csr_graph.ccds.get(idx as usize).copied()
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

#[inline]
fn test_and_set_bit(bitset: &mut [u64], idx: u32) -> bool {
    let slot = (idx as usize) >> 6;
    let mask = 1u64 << (idx & 63);
    let Some(word) = bitset.get_mut(slot) else {
        return false;
    };
    let was_unset = (*word & mask) == 0;
    *word |= mask;
    was_unset
}

/// Evaluates `from_seeds..to_seeds` (`ancestors(to) \ ancestors(from)`), marking `ancestors(from)`
/// in a dense bitset so the `to` walk stops immediately on shared history and pays only $O(1)$
/// bit checks on disjoint history.
pub(super) fn eval_half_open_range(
    index: &GraphIndex,
    from_seeds: &RoaringBitmap,
    to_seeds: &RoaringBitmap,
) -> RoaringBitmap {
    if to_seeds.is_empty() {
        return RoaringBitmap::new();
    }
    if from_seeds.is_empty() {
        return expand_ancestors(index, to_seeds);
    }
    let node_count = index.node_count();
    let mut seen = vec![0u64; node_count.div_ceil(64)];
    let mut stack = Vec::with_capacity(from_seeds.len().max(to_seeds.len()) as usize);

    for idx in from_seeds.iter() {
        if test_and_set_bit(&mut seen, idx) {
            stack.push(idx);
        }
    }
    while let Some(idx) = stack.pop() {
        for &parent_idx in index.parents_of(idx) {
            if test_and_set_bit(&mut seen, parent_idx) {
                stack.push(parent_idx);
            }
        }
    }

    let mut out_ids = Vec::with_capacity(to_seeds.len() as usize);
    for idx in to_seeds.iter() {
        if test_and_set_bit(&mut seen, idx) {
            out_ids.push(idx);
            stack.push(idx);
        }
    }
    while let Some(idx) = stack.pop() {
        for &parent_idx in index.parents_of(idx) {
            if test_and_set_bit(&mut seen, parent_idx) {
                out_ids.push(parent_idx);
                stack.push(parent_idx);
            }
        }
    }
    out_ids.sort_unstable();
    RoaringBitmap::from_sorted_iter(out_ids).unwrap_or_default()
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

/// Evaluates `from_seeds::to_seeds` (`descendants(from) & ancestors(to)`) using Kudla
/// dual-cone poset cutoffs (`gen` and optional `CCD`) when the graph is acyclic (`poset_sound`).
pub(super) fn eval_dag_range(
    index: &GraphIndex,
    from_seeds: &RoaringBitmap,
    to_seeds: &RoaringBitmap,
) -> RoaringBitmap {
    if from_seeds.is_empty() || to_seeds.is_empty() {
        return RoaringBitmap::new();
    }
    if !index.is_poset_sound() {
        return expand_descendants(index, from_seeds) & expand_ancestors(index, to_seeds);
    }

    let (Some(min_from_gen), Some(max_to_gen)) = (
        from_seeds
            .iter()
            .filter_map(|id| index.generation_of(id))
            .min(),
        to_seeds
            .iter()
            .filter_map(|id| index.generation_of(id))
            .max(),
    ) else {
        return expand_descendants(index, from_seeds) & expand_ancestors(index, to_seeds);
    };
    if min_from_gen > max_to_gen {
        return RoaringBitmap::new();
    }

    let min_from_ccd = if let (Some(min_ccd), Some(max_ccd)) = (
        from_seeds.iter().filter_map(|id| index.ccd_of(id)).min(),
        to_seeds.iter().filter_map(|id| index.ccd_of(id)).max(),
    ) {
        if min_ccd > max_ccd {
            return RoaringBitmap::new();
        }
        Some(min_ccd)
    } else {
        None
    };

    let anc = expand_ancestors_bounded(index, to_seeds, (min_from_gen, min_from_ccd));
    let active_from = from_seeds & &anc;
    if active_from.is_empty() {
        return RoaringBitmap::new();
    }
    expand_descendants_within(index, &active_from, &anc)
}

pub(super) fn expand_ancestors_bounded(
    index: &GraphIndex,
    seeds: &RoaringBitmap,
    bounds: (u32, Option<u64>),
) -> RoaringBitmap {
    let (min_gen, min_ccd) = bounds;
    let within_bounds = |node_idx: u32| -> bool {
        let Some(gen_val) = index.generation_of(node_idx) else {
            return false;
        };
        if gen_val < min_gen {
            return false;
        }
        if let Some(ccd_floor) = min_ccd {
            if index.ccd_of(node_idx).is_none_or(|ccd| ccd < ccd_floor) {
                return false;
            }
        }
        true
    };

    let mut visited = RoaringBitmap::new();
    let mut stack = Vec::with_capacity(seeds.len() as usize);
    for idx in seeds.iter() {
        if within_bounds(idx) && visited.insert(idx) {
            stack.push(idx);
        }
    }
    while let Some(idx) = stack.pop() {
        for &parent_idx in index.parents_of(idx) {
            if within_bounds(parent_idx) && visited.insert(parent_idx) {
                stack.push(parent_idx);
            }
        }
    }
    visited
}

pub(super) fn expand_descendants_within(
    index: &GraphIndex,
    seeds: &RoaringBitmap,
    allowed: &RoaringBitmap,
) -> RoaringBitmap {
    let mut visited = RoaringBitmap::new();
    let mut stack = Vec::with_capacity(seeds.len() as usize);
    for idx in seeds.iter() {
        if allowed.contains(idx) && visited.insert(idx) {
            stack.push(idx);
        }
    }
    while let Some(idx) = stack.pop() {
        for &child_idx in index.children_of(idx) {
            if allowed.contains(child_idx) && visited.insert(child_idx) {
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
