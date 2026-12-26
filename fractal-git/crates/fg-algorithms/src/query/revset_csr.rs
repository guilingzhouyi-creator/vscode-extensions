//! Module: fg-algorithms::query::revset_csr — Dense u32 Flat CSR Construction
//! Architecture Role: Discovers reachable commits from `all_heads()`, `HEAD`, and explicit
//!   unresolved-by-reachability `Symbol` seeds, then builds flat forward-parent and deduplicated
//!   reverse-child CSR arrays in linear passes without per-node heap allocations.

use fg_core::models::{FastOidMap, Oid};

use super::{RevsetExpr, RevsetGraph};

/// Flat CSR storage backing [`super::GraphIndex`].
pub(super) struct CsrGraphData {
    pub(super) oids: Vec<Oid>,
    pub(super) oid_to_idx: Option<FastOidMap<u32>>,
    pub(super) parent_offsets: Vec<u32>,
    pub(super) parent_ids: Vec<u32>,
    pub(super) parent_counts: Vec<u16>,
    pub(super) child_offsets: Vec<u32>,
    pub(super) child_ids: Vec<u32>,
    pub(super) generations: Vec<u32>,
    pub(super) ccds: Vec<u64>,
    pub(super) poset_sound: bool,
    pub(super) reachable_len: u32,
    #[cfg(test)]
    pub(super) peak_scratch_bytes: usize,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, Default)]
pub(in super::super) struct CsrMemoryBreakdown {
    pub(in super::super) retained_bytes: usize,
    pub(in super::super) peak_scratch_bytes: usize,
    pub(in super::super) oids_bytes: usize,
    pub(in super::super) oid_to_idx_bytes: usize,
    pub(in super::super) forward_csr_bytes: usize,
    pub(in super::super) reverse_csr_bytes: usize,
    pub(in super::super) parent_counts_bytes: usize,
    pub(in super::super) poset_bytes: usize,
}

#[cfg(test)]
impl CsrGraphData {
    pub(in super::super) fn memory_breakdown(&self) -> CsrMemoryBreakdown {
        let oids_bytes = self.oids.capacity() * std::mem::size_of::<Oid>();
        let oid_to_idx_bytes = self.oid_to_idx.as_ref().map_or(0, |map| {
            map.capacity() * (std::mem::size_of::<Oid>() + std::mem::size_of::<u32>() + 1)
        });
        let forward_csr_bytes = self.parent_offsets.capacity() * std::mem::size_of::<u32>()
            + self.parent_ids.capacity() * std::mem::size_of::<u32>();
        let reverse_csr_bytes = self.child_offsets.capacity() * std::mem::size_of::<u32>()
            + self.child_ids.capacity() * std::mem::size_of::<u32>();
        let parent_counts_bytes = self.parent_counts.capacity() * std::mem::size_of::<u16>();
        let poset_bytes = self.generations.capacity() * std::mem::size_of::<u32>()
            + self.ccds.capacity() * std::mem::size_of::<u64>();
        let retained_bytes = oids_bytes
            + oid_to_idx_bytes
            + forward_csr_bytes
            + reverse_csr_bytes
            + parent_counts_bytes
            + poset_bytes;
        CsrMemoryBreakdown {
            retained_bytes,
            peak_scratch_bytes: self.peak_scratch_bytes,
            oids_bytes,
            oid_to_idx_bytes,
            forward_csr_bytes,
            reverse_csr_bytes,
            parent_counts_bytes,
            poset_bytes,
        }
    }
}

struct DiscoveryBuffers<'a> {
    oids: &'a mut Vec<Oid>,
    oid_to_idx: &'a mut FastOidMap<u32>,
    parent_offsets: Option<&'a mut Vec<u32>>,
    parent_counts: Option<&'a mut Vec<u16>>,
    raw_parent_oids: Option<&'a mut Vec<Oid>>,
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

/// Structural requirements extracted from a [`RevsetExpr`] AST in a single iterative scan
/// so [`collect_csr_data`] avoids allocating unused reverse CSR, `parent_counts`, poset arrays,
/// or retained `oid_to_idx` tables.
struct ExprCsrPlan {
    needs_forward_edges: bool,
    needs_reverse_edges: bool,
    needs_parent_counts: bool,
    has_dag_range: bool,
    symbol_count: usize,
}

fn analyze_expr_csr_plan(expr: &RevsetExpr) -> ExprCsrPlan {
    let mut plan = ExprCsrPlan {
        needs_forward_edges: false,
        needs_reverse_edges: false,
        needs_parent_counts: false,
        has_dag_range: false,
        symbol_count: 0,
    };
    let mut stack = Vec::with_capacity(8);
    stack.push(expr);
    while let Some(node) = stack.pop() {
        match node {
            RevsetExpr::DagRange(left, right) => {
                plan.needs_forward_edges = true;
                plan.needs_reverse_edges = true;
                plan.needs_parent_counts = true;
                plan.has_dag_range = true;
                stack.push(left);
                stack.push(right);
            }
            RevsetExpr::Heads => {
                plan.needs_forward_edges = true;
                plan.needs_reverse_edges = true;
            }
            RevsetExpr::Roots | RevsetExpr::Merges => plan.needs_parent_counts = true,
            RevsetExpr::Symbol(_) => plan.symbol_count += 1,
            RevsetExpr::Children(inner) | RevsetExpr::Descendants(inner) => {
                plan.needs_forward_edges = true;
                plan.needs_reverse_edges = true;
                stack.push(inner);
            }
            RevsetExpr::Parents(inner) | RevsetExpr::Ancestors(inner) => {
                plan.needs_forward_edges = true;
                stack.push(inner);
            }
            RevsetExpr::HalfOpenRange(left, right) => {
                plan.needs_forward_edges = true;
                stack.push(left);
                stack.push(right);
            }
            RevsetExpr::Not(inner) => stack.push(inner),
            RevsetExpr::And(left, right)
            | RevsetExpr::Diff(left, right)
            | RevsetExpr::Union(left, right) => {
                stack.push(left);
                stack.push(right);
            }
            RevsetExpr::All | RevsetExpr::None | RevsetExpr::Files(_) => {}
        }
    }
    plan
}

/// Discovers commits and compiles forward/reverse flat CSR edge arrays.
pub(super) fn collect_csr_data<G: RevsetGraph>(graph: &G, expr: &RevsetExpr) -> CsrGraphData {
    let mut oids = Vec::new();
    let mut oid_to_idx: FastOidMap<u32> = FastOidMap::default();
    let mut parent_offsets = Vec::new();
    let mut parent_counts = Vec::new();
    let mut raw_parent_oids = Vec::new();

    let needs_full = needs_full_graph_and_reverse_edges(expr);
    let plan = analyze_expr_csr_plan(expr);
    let mut stack = if needs_full {
        let mut heads = graph.all_heads();
        if let Ok(Some(head_oid)) = graph.resolve_symbol("HEAD") {
            heads.push(head_oid);
        }
        heads
    } else {
        Vec::new()
    };

    let mut reachable_len = 0u32;
    #[cfg(test)]
    let mut peak_scratch_bytes = 0usize;
    {
        let mut bufs = DiscoveryBuffers {
            oids: &mut oids,
            oid_to_idx: &mut oid_to_idx,
            parent_offsets: plan.needs_forward_edges.then_some(&mut parent_offsets),
            parent_counts: plan.needs_parent_counts.then_some(&mut parent_counts),
            raw_parent_oids: plan.needs_forward_edges.then_some(&mut raw_parent_oids),
        };
        if !stack.is_empty() {
            discover_commits(graph, &mut stack, &mut bufs);
        }
        if needs_full {
            reachable_len = u32::try_from(bufs.oids.len()).unwrap_or(u32::MAX);
        }
        collect_missing_symbol_seeds(graph, expr, (bufs.oid_to_idx, &mut stack));
        if !stack.is_empty() {
            discover_commits(graph, &mut stack, &mut bufs);
        }
    }
    drop(stack);

    #[cfg(test)]
    {
        peak_scratch_bytes =
            peak_scratch_bytes.max(raw_parent_oids.capacity() * std::mem::size_of::<Oid>());
    }

    let parent_ids = if plan.needs_forward_edges {
        let sentinel = u32::try_from(raw_parent_oids.len()).unwrap_or(u32::MAX);
        parent_offsets.push(sentinel);
        build_forward_csr_edges(&oid_to_idx, &mut parent_offsets, raw_parent_oids)
    } else {
        Vec::new()
    };

    // Preserve O(1) OID lookup whenever at least one symbol is evaluated; drop only when symbol-free.
    let retained_oid_map = if plan.symbol_count > 0 {
        Some(oid_to_idx)
    } else {
        drop(oid_to_idx);
        None
    };

    let (child_offsets, child_ids) = if plan.needs_reverse_edges {
        build_reverse_csr_edges(oids.len(), &parent_offsets, &parent_ids)
    } else {
        (Vec::new(), Vec::new())
    };

    let (generations, ccds, poset_sound) = if plan.has_dag_range {
        compute_poset_metadata(graph, &oids, (&parent_offsets, &parent_ids, &parent_counts))
    } else {
        (Vec::new(), Vec::new(), false)
    };

    CsrGraphData {
        oids,
        oid_to_idx: retained_oid_map,
        parent_offsets,
        parent_ids,
        parent_counts,
        child_offsets,
        child_ids,
        generations,
        ccds,
        poset_sound,
        reachable_len,
        #[cfg(test)]
        peak_scratch_bytes,
    }
}

struct PosetBuildState<'a> {
    oids: &'a [Oid],
    parent_offsets: &'a [u32],
    parent_ids: &'a [u32],
    parent_counts: &'a [u16],
    state: Vec<u8>,
    generations: Vec<u32>,
    ccds: Vec<u64>,
    all_timestamps_ok: bool,
    stack: Vec<(u32, usize)>,
}

/// Computes topological `generations` (`roots = 1`) and `ccds` via iterative post-order DFS.
/// Sets `poset_sound = false` if a cycle or truncated parent discovery is encountered.
fn compute_poset_metadata<G: RevsetGraph>(
    graph: &G,
    oids: &[Oid],
    csr_parents: (&[u32], &[u32], &[u16]),
) -> (Vec<u32>, Vec<u64>, bool) {
    let node_count = oids.len();
    if node_count == 0 {
        return (Vec::new(), Vec::new(), true);
    }
    let (parent_offsets, parent_ids, parent_counts) = csr_parents;
    let mut ctx = PosetBuildState {
        oids,
        parent_offsets,
        parent_ids,
        parent_counts,
        state: vec![0u8; node_count],
        generations: vec![0u32; node_count],
        ccds: Vec::new(),
        all_timestamps_ok: true,
        stack: Vec::with_capacity(node_count.min(256)),
    };

    let mut poset_sound = true;
    for start in 0..node_count {
        if ctx.state[start] != 0 {
            continue;
        }
        ctx.state[start] = 1;
        ctx.stack.push((start as u32, 0));
        if !run_poset_dfs_component(graph, &mut ctx) {
            poset_sound = false;
            break;
        }
    }

    if !poset_sound {
        return (Vec::new(), Vec::new(), false);
    }
    if !ctx.all_timestamps_ok {
        ctx.ccds = Vec::new();
    }
    (ctx.generations, ctx.ccds, true)
}

fn run_poset_dfs_component<G: RevsetGraph>(graph: &G, ctx: &mut PosetBuildState<'_>) -> bool {
    while let Some((node, cursor)) = ctx.stack.last_mut() {
        let node_idx = *node;
        let parents = csr_slice(ctx.parent_offsets, ctx.parent_ids, node_idx);
        if *cursor < parents.len() {
            let parent_idx = parents[*cursor];
            *cursor += 1;
            match ctx.state[parent_idx as usize] {
                0 => {
                    ctx.state[parent_idx as usize] = 1;
                    ctx.stack.push((parent_idx, 0));
                }
                1 => return false,
                _ => {}
            }
            continue;
        }
        ctx.stack.pop();
        if !finalize_poset_node(graph, ctx, node_idx) {
            return false;
        }
    }
    true
}

fn finalize_poset_node<G: RevsetGraph>(
    graph: &G,
    ctx: &mut PosetBuildState<'_>,
    node_idx: u32,
) -> bool {
    let slot = node_idx as usize;
    let parents = csr_slice(ctx.parent_offsets, ctx.parent_ids, node_idx);
    let expected_parents = usize::from(ctx.parent_counts.get(slot).copied().unwrap_or(0));
    if parents.len() < expected_parents {
        return false;
    }

    let mut max_gen = 0u32;
    for &p in parents {
        max_gen = max_gen.max(ctx.generations[p as usize]);
    }
    if max_gen == u32::MAX {
        return false;
    }
    ctx.generations[slot] = max_gen + 1;

    if ctx.all_timestamps_ok {
        if let Some(ts) = graph.commit_timestamp(&ctx.oids[slot]) {
            let mut max_ccd = 0u64;
            for &p in parents {
                max_ccd = max_ccd.max(ctx.ccds.get(p as usize).copied().unwrap_or(0));
            }
            if !parents.is_empty() && max_ccd == u64::MAX {
                ctx.all_timestamps_ok = false;
                ctx.ccds = Vec::new();
            } else {
                if ctx.ccds.is_empty() {
                    ctx.ccds.resize(ctx.oids.len(), 0);
                }
                ctx.ccds[slot] = if parents.is_empty() {
                    ts
                } else {
                    ts.max(max_ccd + 1)
                };
            }
        } else {
            ctx.all_timestamps_ok = false;
            ctx.ccds = Vec::new();
        }
    }
    ctx.state[slot] = 2;
    true
}

fn build_forward_csr_edges(
    oid_to_idx: &FastOidMap<u32>,
    parent_offsets: &mut [u32],
    raw_parent_oids: Vec<Oid>,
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
        bufs.oid_to_idx.insert(oid, idx);
        bufs.oids.push(oid);
        if let (Some(offsets), Some(raw)) = (
            bufs.parent_offsets.as_deref_mut(),
            bufs.raw_parent_oids.as_deref(),
        ) {
            let Ok(edge_start) = u32::try_from(raw.len()) else {
                break;
            };
            offsets.push(edge_start);
        }

        let parents = graph.parents_small(&oid);
        if let Some(counts) = bufs.parent_counts.as_deref_mut() {
            let raw_count = u16::try_from(parents.len()).unwrap_or(u16::MAX);
            counts.push(raw_count);
        }
        for &parent in parents.as_slice() {
            if let Some(raw) = bufs.raw_parent_oids.as_deref_mut() {
                raw.push(parent);
            }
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

/// Constructs deduplicated reverse-child CSR edges in place using `child_offsets` as both
/// prefix-sum buffer and scatter write cursor (zero separate `child_counts` allocation).
fn build_reverse_csr_edges(
    node_count: usize,
    parent_offsets: &[u32],
    parent_ids: &[u32],
) -> (Vec<u32>, Vec<u32>) {
    if node_count == 0 {
        return (vec![0], Vec::new());
    }
    let mut child_offsets = vec![0u32; node_count + 1];
    for &parent_idx in parent_ids {
        if let Some(slot) = child_offsets.get_mut(parent_idx as usize + 1) {
            *slot = slot.saturating_add(1);
        }
    }
    for node_idx in 0..node_count {
        child_offsets[node_idx + 1] =
            child_offsets[node_idx + 1].saturating_add(child_offsets[node_idx]);
    }

    let mut child_ids = vec![0u32; child_offsets[node_count] as usize];
    for child_idx in 0..node_count {
        let start = parent_offsets[child_idx] as usize;
        let end = parent_offsets[child_idx + 1] as usize;
        let child_u32 = child_idx as u32;
        if let Some(parents) = parent_ids.get(start..end) {
            for &parent_idx in parents {
                if let Some(cursor) = child_offsets.get_mut(parent_idx as usize) {
                    let slot = *cursor as usize;
                    if let Some(entry) = child_ids.get_mut(slot) {
                        *entry = child_u32;
                    }
                    *cursor = cursor.saturating_add(1);
                }
            }
        }
    }
    child_offsets.copy_within(0..node_count, 1);
    child_offsets[0] = 0;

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

    (child_offsets, child_ids)
}
