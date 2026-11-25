//! Module: fg-algorithms::query::revset_graph — Iterative Revset DAG Index & Set Operators
//! Architecture Role: Collects deterministic reachable commit topology and executes iterative
//!   ancestor, descendant, tip, root, merge, and set operations on `FastOidSet`.

use std::collections::{BTreeMap, BTreeSet};

use fg_core::error::FractalResult;
use fg_core::models::{FastOidSet, Oid};

use super::RevsetGraph;

pub(super) struct GraphIndex {
    pub(super) topo_order: Vec<Oid>,
    children: BTreeMap<Oid, Vec<Oid>>,
}

impl GraphIndex {
    pub(super) fn collect<G: RevsetGraph>(graph: &G) -> Self {
        let mut seen = FastOidSet::default();
        let mut stack = graph.all_heads();
        if let Ok(Some(head_oid)) = graph.resolve_symbol("HEAD") {
            stack.push(head_oid);
        }
        let mut topo_order = Vec::new();
        let mut children: BTreeMap<Oid, Vec<Oid>> = BTreeMap::new();

        while let Some(oid) = stack.pop() {
            if !seen.insert(oid) {
                continue;
            }
            topo_order.push(oid);
            for parent in graph.parents(&oid) {
                children.entry(parent).or_default().push(oid);
                if !seen.contains(&parent) {
                    stack.push(parent);
                }
            }
        }

        for child_list in children.values_mut() {
            let unique: BTreeSet<Oid> = child_list.iter().copied().collect();
            child_list.clear();
            child_list.extend(unique);
        }

        Self {
            topo_order,
            children,
        }
    }

    pub(super) fn all_set(&self) -> FastOidSet {
        let mut set = FastOidSet::default();
        for oid in &self.topo_order {
            set.insert(*oid);
        }
        set
    }

    pub(super) fn children_of(&self, oid: &Oid) -> &[Oid] {
        self.children.get(oid).map_or(&[], Vec::as_slice)
    }
}

pub(super) fn eval_tips(index: &GraphIndex) -> FastOidSet {
    let mut set = FastOidSet::default();
    for oid in &index.topo_order {
        if index.children_of(oid).is_empty() {
            set.insert(*oid);
        }
    }
    set
}

pub(super) fn eval_roots<G: RevsetGraph>(graph: &G, index: &GraphIndex) -> FastOidSet {
    let mut set = FastOidSet::default();
    for oid in &index.topo_order {
        if graph.parents(oid).is_empty() {
            set.insert(*oid);
        }
    }
    set
}

pub(super) fn eval_merges<G: RevsetGraph>(graph: &G, index: &GraphIndex) -> FastOidSet {
    let mut set = FastOidSet::default();
    for oid in &index.topo_order {
        if graph.parents(oid).len() >= 2 {
            set.insert(*oid);
        }
    }
    set
}

pub(super) fn resolve_symbol_set<G: RevsetGraph>(
    graph: &G,
    symbol: &str,
) -> FractalResult<FastOidSet> {
    let mut set = FastOidSet::default();
    let Some(oid) = graph.resolve_symbol(symbol)? else {
        return Err(fg_core::error::FractalError::PolicyViolation(format!(
            "revset symbol '{symbol}' could not be resolved"
        )));
    };
    set.insert(oid);
    Ok(set)
}

pub(super) fn expand_ancestors<G: RevsetGraph>(graph: &G, seeds: &FastOidSet) -> FastOidSet {
    let mut visited = FastOidSet::default();
    let mut stack: Vec<Oid> = seeds.iter().copied().collect();
    while let Some(oid) = stack.pop() {
        if !visited.insert(oid) {
            continue;
        }
        for parent in graph.parents(&oid) {
            if !visited.contains(&parent) {
                stack.push(parent);
            }
        }
    }
    visited
}

pub(super) fn expand_descendants(index: &GraphIndex, seeds: &FastOidSet) -> FastOidSet {
    let mut visited = FastOidSet::default();
    let mut stack: Vec<Oid> = seeds.iter().copied().collect();
    while let Some(oid) = stack.pop() {
        if !visited.insert(oid) {
            continue;
        }
        for child in index.children_of(&oid) {
            if !visited.contains(child) {
                stack.push(*child);
            }
        }
    }
    visited
}

pub(super) fn intersect_sets(universe: &[Oid], lhs: &FastOidSet, rhs: &FastOidSet) -> FastOidSet {
    let mut out = FastOidSet::default();
    for oid in universe {
        if lhs.contains(oid) && rhs.contains(oid) {
            out.insert(*oid);
        }
    }
    out
}

pub(super) fn difference_sets(universe: &[Oid], lhs: &FastOidSet, rhs: &FastOidSet) -> FastOidSet {
    let mut out = FastOidSet::default();
    for oid in universe {
        if lhs.contains(oid) && !rhs.contains(oid) {
            out.insert(*oid);
        }
    }
    out
}
