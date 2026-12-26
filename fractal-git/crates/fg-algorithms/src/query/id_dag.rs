//! Module: fg-algorithms::query::id_dag — Sapling-Style Persistent Segmented Commit DAG
//! File Path: crates/fg-algorithms/src/query/id_dag.rs
//! Architecture Role: Assigns topologically monotonic `u32` vertex IDs to commits (`parent < child`),
//!   groups linear commit chains into immutable `IdSegment([low..=high])` spans, and delegates
//!   interval algebra (`id_span_set`), queries (`id_dag_query`), and persistence (`id_dag_codec`).
//! Domain Governance Rules: FGT-ALG-001, FGT-PRF-001, FGT-COR-001.

use fg_core::models::{FastOidMap, Oid};

use super::RevsetGraph;

#[path = "id_dag_codec.rs"]
mod id_dag_codec;
#[path = "id_dag_query.rs"]
mod id_dag_query;
#[path = "id_span_set.rs"]
mod id_span_set;

pub use id_span_set::{IdSegment, IdSpanSet, VertexId};

/// Magic prefix for persistent serialized [`IdDag`] containers.
pub const ID_DAG_MAGIC: [u8; 4] = *b"TXDG";
/// Binary format version for [`IdDag`].
pub const ID_DAG_VERSION: u16 = 1;

/// Persistent segmented commit DAG assigning dense topological `u32` IDs to commit OIDs.
#[derive(Debug, Clone, Default)]
pub struct IdDag {
    pub(super) oids: Vec<Oid>,
    pub(super) oid_to_id: FastOidMap<u32>,
    pub(super) segments: Vec<IdSegment>,
}

impl IdDag {
    /// Creates an empty segmented DAG.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a fresh persistent [`IdDag`] by traversing all `heads` of `graph` in topological order.
    #[must_use]
    pub fn build_from_graph<G: RevsetGraph>(graph: &G, heads: &[Oid]) -> Self {
        let mut dag = Self::new();
        dag.append_tips_from_graph(graph, heads);
        dag
    }

    /// Returns the number of indexed commits in `O(1)`.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.oids.len()
    }

    /// Reports whether the DAG contains zero commits.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.oids.is_empty()
    }

    /// Returns the number of immutable linear segments stored.
    #[inline]
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Resolves a commit [`Oid`] to its dense topological vertex ID.
    #[inline]
    #[must_use]
    pub fn vertex_of(&self, oid: &Oid) -> Option<u32> {
        self.oid_to_id.get(oid).copied()
    }

    /// Resolves a dense vertex ID back to its [`Oid`].
    #[inline]
    #[must_use]
    pub fn oid_of(&self, id: u32) -> Option<&Oid> {
        self.oids.get(id as usize)
    }

    /// Returns the ordered slice of all vertex OIDs indexed by vertex ID.
    #[inline]
    #[must_use]
    pub fn all_oids(&self) -> &[Oid] {
        &self.oids
    }

    /// Incrementally assigns topological IDs and segments to any new commits reachable from `tips`.
    pub fn append_tips_from_graph<G: RevsetGraph>(&mut self, graph: &G, tips: &[Oid]) {
        let mut order = Vec::new();
        let mut visited: FastOidMap<()> = FastOidMap::default();
        let mut stack: Vec<(Oid, bool)> = tips
            .iter()
            .filter(|oid| !self.oid_to_id.contains_key(*oid))
            .map(|oid| (*oid, false))
            .collect();

        while let Some((oid, expanded)) = stack.pop() {
            if self.oid_to_id.contains_key(&oid) {
                continue;
            }
            if expanded {
                if visited.insert(oid, ()).is_none() {
                    order.push(oid);
                }
                continue;
            }
            if visited.contains_key(&oid) {
                continue;
            }
            stack.push((oid, true));
            let parents = graph.parents_small(&oid);
            for parent in parents.iter().rev() {
                if !self.oid_to_id.contains_key(parent) && !visited.contains_key(parent) {
                    stack.push((*parent, false));
                }
            }
        }

        if order.is_empty() {
            return;
        }

        self.oids.reserve(order.len());
        self.oid_to_id.reserve(order.len());
        let mut parent_ids = Vec::with_capacity(4);
        for commit_oid in order {
            let new_id = self.oids.len() as u32;
            self.collect_parent_ids_into(graph, &commit_oid, &mut parent_ids);
            self.push_vertex(commit_oid, new_id, &parent_ids);
        }
    }

    fn collect_parent_ids_into<G: RevsetGraph>(
        &self,
        graph: &G,
        commit_oid: &Oid,
        out: &mut Vec<u32>,
    ) {
        out.clear();
        let parent_oids = graph.parents_small(commit_oid);
        for p_oid in parent_oids.iter() {
            if let Some(&pid) = self.oid_to_id.get(p_oid) {
                out.push(pid);
            }
        }
    }

    fn push_vertex(&mut self, oid: Oid, new_id: u32, parent_ids: &[u32]) {
        self.oids.push(oid);
        self.oid_to_id.insert(oid, new_id);
        let extends_last = new_id > 0
            && parent_ids.len() == 1
            && parent_ids[0] == new_id - 1
            && self
                .segments
                .last()
                .is_some_and(|seg| seg.high == new_id - 1);
        if extends_last {
            if let Some(last) = self.segments.last_mut() {
                last.high = new_id;
                return;
            }
        }
        self.segments.push(IdSegment {
            low: new_id,
            high: new_id,
            base_parents: parent_ids.to_vec(),
        });
    }

    /// Finds the segment index containing `id` via binary search in `O(log segments)`.
    #[inline]
    pub(super) fn segment_index(&self, id: u32) -> Option<usize> {
        let idx = self.segments.partition_point(|seg| seg.high < id);
        self.segments
            .get(idx)
            .filter(|seg| seg.low <= id && id <= seg.high)
            .map(|_| idx)
    }

    /// Returns direct parent IDs for vertex `id` into `out`.
    pub fn parents_into(&self, id: u32, out: &mut Vec<u32>) {
        out.clear();
        let Some(seg_idx) = self.segment_index(id) else {
            return;
        };
        let seg = &self.segments[seg_idx];
        if id > seg.low {
            out.push(id - 1);
        } else {
            out.extend_from_slice(&seg.base_parents);
        }
    }
}

#[cfg(test)]
#[path = "id_dag_tests.rs"]
mod tests;
