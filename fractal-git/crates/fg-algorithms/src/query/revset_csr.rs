//! Module: fg-algorithms::query::revset_csr — Dense u32 Flat CSR Construction
//! Architecture Role: Discovers reachable commits from `all_heads()`, `HEAD`, and explicit
//!   unresolved-by-reachability `Symbol` seeds, then builds flat forward-parent and deduplicated
//!   reverse-child CSR arrays in linear passes without per-node heap allocations.

use fg_core::models::{FastOidMap, Oid};

use super::{RevsetExpr, RevsetGraph};

/// Flat CSR storage backing [`super::GraphIndex`].
pub(super) struct CsrGraphData {
    pub(super) oids: Vec<Oid>,
    pub(super) oid_to_idx: FastOidMap<u32>,
    pub(super) parent_offsets: Vec<u32>,
    pub(super) parent_ids: Vec<u32>,
    pub(super) parent_counts: Vec<u16>,
    pub(super) child_offsets: Vec<u32>,
    pub(super) child_ids: Vec<u32>,
    pub(super) reachable_len: u32,
}

struct DiscoveryBuffers<'a> {
    oids: &'a mut Vec<Oid>,
    oid_to_idx: &'a mut FastOidMap<u32>,
    parent_offsets: &'a mut Vec<u32>,
    parent_counts: &'a mut Vec<u16>,
    raw_parent_oids: &'a mut Vec<Oid>,
}

/// Reports whether evaluating `expr` requires discovering all reachable heads and compiling
/// reverse-child CSR edges (as opposed to seeding only AST symbols with forward-parent edges).
pub(super) fn needs_full_graph_and_reverse_edges(expr: &RevsetExpr) -> bool {
    match expr {
        RevsetExpr::All
        | RevsetExpr::Heads
        | RevsetExpr::Roots
        | RevsetExpr::Merges
        | RevsetExpr::Children(_)
        | RevsetExpr::Descendants(_)
        | RevsetExpr::DagRange(_, _)
        | RevsetExpr::Files(_)
        | RevsetExpr::Not(_) => true,
        RevsetExpr::None | RevsetExpr::Symbol(_) => false,
        RevsetExpr::Parents(inner) | RevsetExpr::Ancestors(inner) => {
            needs_full_graph_and_reverse_edges(inner)
        }
        RevsetExpr::HalfOpenRange(left, right) | RevsetExpr::Union(left, right) => {
            needs_full_graph_and_reverse_edges(left) || needs_full_graph_and_reverse_edges(right)
        }
        RevsetExpr::And(left, right) => match (left.as_ref(), right.as_ref()) {
            (other, RevsetExpr::Files(_)) | (RevsetExpr::Files(_), other) => {
                needs_full_graph_and_reverse_edges(other)
            }
            (other, RevsetExpr::Not(inner)) | (RevsetExpr::Not(inner), other)
                if matches!(inner.as_ref(), RevsetExpr::Files(_)) =>
            {
                needs_full_graph_and_reverse_edges(other)
            }
            _ => {
                needs_full_graph_and_reverse_edges(left)
                    || needs_full_graph_and_reverse_edges(right)
            }
        },
        RevsetExpr::Diff(left, right) => match right.as_ref() {
            RevsetExpr::Files(_) => needs_full_graph_and_reverse_edges(left),
            _ => {
                needs_full_graph_and_reverse_edges(left)
                    || needs_full_graph_and_reverse_edges(right)
            }
        },
    }
}

/// Discovers commits and compiles forward/reverse flat CSR edge arrays.
pub(super) fn collect_csr_data<G: RevsetGraph>(graph: &G, expr: &RevsetExpr) -> CsrGraphData {
    let mut oids = Vec::new();
    let mut oid_to_idx: FastOidMap<u32> = FastOidMap::default();
    let mut parent_offsets = Vec::new();
    let mut parent_counts = Vec::new();
    let mut raw_parent_oids = Vec::new();

    let needs_full = needs_full_graph_and_reverse_edges(expr);
    let mut stack = if needs_full {
        let mut heads = graph.all_heads();
        if let Ok(Some(head_oid)) = graph.resolve_symbol("HEAD") {
            heads.push(head_oid);
        }
        heads
    } else {
        Vec::new()
    };

    let mut bufs = DiscoveryBuffers {
        oids: &mut oids,
        oid_to_idx: &mut oid_to_idx,
        parent_offsets: &mut parent_offsets,
        parent_counts: &mut parent_counts,
        raw_parent_oids: &mut raw_parent_oids,
    };
    if !stack.is_empty() {
        discover_commits(graph, &mut stack, &mut bufs);
    }
    let reachable_len = if needs_full {
        u32::try_from(bufs.oids.len()).unwrap_or(u32::MAX)
    } else {
        0
    };

    collect_missing_symbol_seeds(graph, expr, (bufs.oid_to_idx, &mut stack));
    if !stack.is_empty() {
        discover_commits(graph, &mut stack, &mut bufs);
    }

    let sentinel = u32::try_from(raw_parent_oids.len()).unwrap_or(u32::MAX);
    parent_offsets.push(sentinel);

    let (parent_ids, child_offsets, child_ids) = if needs_full {
        build_csr_edges(&oid_to_idx, &mut parent_offsets, &raw_parent_oids)
    } else {
        let forward_ids =
            build_forward_csr_edges(&oid_to_idx, &mut parent_offsets, &raw_parent_oids);
        (forward_ids, Vec::new(), Vec::new())
    };

    CsrGraphData {
        oids,
        oid_to_idx,
        parent_offsets,
        parent_ids,
        parent_counts,
        child_offsets,
        child_ids,
        reachable_len,
    }
}

fn build_forward_csr_edges(
    oid_to_idx: &FastOidMap<u32>,
    parent_offsets: &mut [u32],
    raw_parent_oids: &[Oid],
) -> Vec<u32> {
    let node_count = parent_offsets.len().saturating_sub(1);
    let mut parent_ids = Vec::with_capacity(raw_parent_oids.len());
    for node_idx in 0..node_count {
        let old_start = parent_offsets[node_idx] as usize;
        let old_end = parent_offsets[node_idx + 1] as usize;
        parent_offsets[node_idx] = u32::try_from(parent_ids.len()).unwrap_or(u32::MAX);
        if let Some(slice) = raw_parent_oids.get(old_start..old_end) {
            for parent_oid in slice {
                if let Some(&parent_idx) = oid_to_idx.get(parent_oid) {
                    parent_ids.push(parent_idx);
                }
            }
        }
    }
    parent_offsets[node_count] = u32::try_from(parent_ids.len()).unwrap_or(u32::MAX);
    parent_ids
}

/// Safe slice accessor into a flat CSR edge buffer.
#[inline]
pub(super) fn csr_slice<'a>(offsets: &[u32], edges: &'a [u32], idx: u32) -> &'a [u32] {
    let slot = idx as usize;
    let Some(&start) = offsets.get(slot) else {
        return &[];
    };
    let Some(&end) = offsets.get(slot + 1) else {
        return &[];
    };
    edges.get(start as usize..end as usize).unwrap_or(&[])
}

fn discover_commits<G: RevsetGraph>(
    graph: &G,
    stack: &mut Vec<Oid>,
    bufs: &mut DiscoveryBuffers<'_>,
) {
    while let Some(oid) = stack.pop() {
        if bufs.oid_to_idx.contains_key(&oid) {
            continue;
        }
        let Ok(idx) = u32::try_from(bufs.oids.len()) else {
            break;
        };
        let Ok(edge_start) = u32::try_from(bufs.raw_parent_oids.len()) else {
            break;
        };
        bufs.oid_to_idx.insert(oid, idx);
        bufs.oids.push(oid);
        bufs.parent_offsets.push(edge_start);

        let parents = graph.parents(&oid);
        let raw_count = u16::try_from(parents.len()).unwrap_or(u16::MAX);
        bufs.parent_counts.push(raw_count);
        for parent in parents {
            bufs.raw_parent_oids.push(parent);
            if !bufs.oid_to_idx.contains_key(&parent) {
                stack.push(parent);
            }
        }
    }
}

fn collect_missing_symbol_seeds<G: RevsetGraph>(
    graph: &G,
    expr: &RevsetExpr,
    state: (&FastOidMap<u32>, &mut Vec<Oid>),
) {
    let (oid_to_idx, stack) = state;
    let mut ast_stack = Vec::with_capacity(8);
    ast_stack.push(expr);
    while let Some(node) = ast_stack.pop() {
        match node {
            RevsetExpr::Symbol(sym) => {
                if let Ok(Some(oid)) = graph.resolve_symbol(sym) {
                    if !oid_to_idx.contains_key(&oid) {
                        stack.push(oid);
                    }
                }
            }
            RevsetExpr::Parents(inner)
            | RevsetExpr::Children(inner)
            | RevsetExpr::Ancestors(inner)
            | RevsetExpr::Descendants(inner)
            | RevsetExpr::Not(inner) => ast_stack.push(inner),
            RevsetExpr::DagRange(left, right)
            | RevsetExpr::HalfOpenRange(left, right)
            | RevsetExpr::And(left, right)
            | RevsetExpr::Diff(left, right)
            | RevsetExpr::Union(left, right) => {
                ast_stack.push(left);
                ast_stack.push(right);
            }
            RevsetExpr::All
            | RevsetExpr::None
            | RevsetExpr::Heads
            | RevsetExpr::Roots
            | RevsetExpr::Merges
            | RevsetExpr::Files(_) => {}
        }
    }
}

/// Resolves forward parent CSR indices and constructs deduplicated reverse child CSR edges
/// in two linear counting passes plus one in-place linear compaction pass (zero per-node allocs).
fn build_csr_edges(
    oid_to_idx: &FastOidMap<u32>,
    parent_offsets: &mut [u32],
    raw_parent_oids: &[Oid],
) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    let node_count = parent_offsets.len().saturating_sub(1);
    let mut parent_ids = Vec::with_capacity(raw_parent_oids.len());
    let mut child_counts = vec![0u32; node_count];

    for node_idx in 0..node_count {
        let old_start = parent_offsets[node_idx] as usize;
        let old_end = parent_offsets[node_idx + 1] as usize;
        parent_offsets[node_idx] = u32::try_from(parent_ids.len()).unwrap_or(u32::MAX);
        if let Some(slice) = raw_parent_oids.get(old_start..old_end) {
            for parent_oid in slice {
                if let Some(&parent_idx) = oid_to_idx.get(parent_oid) {
                    parent_ids.push(parent_idx);
                    if let Some(count) = child_counts.get_mut(parent_idx as usize) {
                        *count = count.saturating_add(1);
                    }
                }
            }
        }
    }
    parent_offsets[node_count] = u32::try_from(parent_ids.len()).unwrap_or(u32::MAX);

    let mut child_offsets = Vec::with_capacity(node_count + 1);
    let mut running_offset = 0u32;
    for &count in &child_counts {
        child_offsets.push(running_offset);
        running_offset = running_offset.saturating_add(count);
    }
    child_offsets.push(running_offset);

    let mut child_ids = vec![0u32; running_offset as usize];
    child_counts.copy_from_slice(&child_offsets[..node_count]);
    for child_idx in 0..node_count {
        let start = parent_offsets[child_idx] as usize;
        let end = parent_offsets[child_idx + 1] as usize;
        let child_u32 = child_idx as u32;
        if let Some(parents) = parent_ids.get(start..end) {
            for &parent_idx in parents {
                if let Some(cursor) = child_counts.get_mut(parent_idx as usize) {
                    let slot = *cursor as usize;
                    if let Some(entry) = child_ids.get_mut(slot) {
                        *entry = child_u32;
                    }
                    *cursor = cursor.saturating_add(1);
                }
            }
        }
    }

    let mut write_pos = 0usize;
    for node_idx in 0..node_count {
        let old_start = child_offsets[node_idx] as usize;
        let old_end = child_offsets[node_idx + 1] as usize;
        child_offsets[node_idx] = u32::try_from(write_pos).unwrap_or(u32::MAX);
        let mut prev: Option<u32> = None;
        for read_pos in old_start..old_end {
            if let Some(&child) = child_ids.get(read_pos) {
                if prev != Some(child) {
                    if let Some(slot) = child_ids.get_mut(write_pos) {
                        *slot = child;
                    }
                    write_pos += 1;
                    prev = Some(child);
                }
            }
        }
    }
    child_offsets[node_count] = u32::try_from(write_pos).unwrap_or(u32::MAX);
    child_ids.truncate(write_pos);

    (parent_ids, child_offsets, child_ids)
}
