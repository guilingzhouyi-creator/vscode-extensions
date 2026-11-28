//! Module: Native Acceleration Kernel — Dependency Graph Analysis
//! Crate: ops-graph
//! Architecture Role: Tarjan SCC cycle detection and Kahn topological sorting
//! for modular architecture rules and dependency graph traversal.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

pub mod dataflow;
pub use dataflow::*;

/// Maximum fixed-point iterations permitted for dataflow convergence.
pub const MAX_DATAFLOW_ITERATIONS: usize = 500;

/// Number of bits per 64-bit word utilized in bit-parallel operations.
pub const BITS_PER_U64_WORD: usize = 64;

#[derive(Default)]
pub(crate) struct FxHasher64(u64);

impl FxHasher64 {
    const SEED: u64 = 0x517cc1b727220a95;

    #[inline(always)]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::SEED);
    }
}

impl Hasher for FxHasher64 {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            self.mix(word);
            bytes = &bytes[8..];
        }
        let mut tail = 0u64;
        for (idx, &b) in bytes.iter().enumerate() {
            tail |= u64::from(b) << (idx * 8);
        }
        if !bytes.is_empty() {
            self.mix(tail);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
}

pub(crate) type FxHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher64>>;

/// Flat Compressed Sparse Row (CSR) adjacency storage for cache-local traversal.
pub(crate) struct CsrAdjacency {
    pub(crate) offsets: Vec<u32>,
    pub(crate) edges: Vec<u32>,
}

impl CsrAdjacency {
    pub(crate) fn from_directed_pairs(total: usize, pairs: &[(u32, u32)]) -> Self {
        let mut offsets = vec![0u32; total + 1];
        for &(u, _) in pairs {
            offsets[u as usize + 1] += 1;
        }
        for idx in 0..total {
            offsets[idx + 1] += offsets[idx];
        }
        let mut cursors = offsets[..total].to_vec();
        let mut edges = vec![0u32; pairs.len()];
        for &(u, v) in pairs {
            let pos = cursors[u as usize] as usize;
            edges[pos] = v;
            cursors[u as usize] += 1;
        }
        Self { offsets, edges }
    }

    #[inline]
    pub(crate) fn neighbors(&self, node: usize) -> &[u32] {
        &self.edges[self.offsets[node] as usize..self.offsets[node + 1] as usize]
    }

    #[inline]
    pub(crate) fn degree(&self, node: usize) -> usize {
        (self.offsets[node + 1] - self.offsets[node]) as usize
    }
}

/// Result of graph analysis containing detected cycles, topological order, and SCCs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphAnalysis {
    pub cycles: Vec<Vec<String>>,
    pub topological_order: Vec<String>,
    pub strongly_connected_components: Vec<Vec<String>>,
    pub is_acyclic: bool,
}

struct TarjanState<'a> {
    node_names: &'a [String],
    adj: &'a CsrAdjacency,
    index_counter: usize,
    indices: Vec<usize>,
    lowlinks: Vec<usize>,
    on_stack: Vec<bool>,
    scc_stack: Vec<usize>,
    sccs: Vec<Vec<String>>,
    cycles: Vec<Vec<String>>,
}

impl<'a> TarjanState<'a> {
    fn new(node_names: &'a [String], adj: &'a CsrAdjacency) -> Self {
        let total = node_names.len();
        Self {
            node_names,
            adj,
            index_counter: 0,
            indices: vec![usize::MAX; total],
            lowlinks: vec![usize::MAX; total],
            on_stack: vec![false; total],
            scc_stack: Vec::with_capacity(total),
            sccs: Vec::new(),
            cycles: Vec::new(),
        }
    }

    fn pop_scc_component(&mut self, node: usize) {
        let mut scc_ids = Vec::new();
        while let Some(w) = self.scc_stack.pop() {
            self.on_stack[w] = false;
            scc_ids.push(w);
            if w == node {
                break;
            }
        }
        let scc: Vec<String> = scc_ids
            .iter()
            .map(|&id| self.node_names[id].clone())
            .collect();
        self.sccs.push(scc.clone());

        if scc_ids.len() > 1 {
            self.cycles.push(scc);
        } else if let Some(&single_id) = scc_ids.first() {
            if self
                .adj
                .neighbors(single_id)
                .binary_search(&(single_id as u32))
                .is_ok()
            {
                let name = self.node_names[single_id].clone();
                self.cycles.push(vec![name.clone(), name]);
            }
        }
    }

    fn push_visit(&mut self, node: usize, call_stack: &mut Vec<(u32, usize)>) {
        self.indices[node] = self.index_counter;
        self.lowlinks[node] = self.index_counter;
        self.index_counter += 1;
        self.scc_stack.push(node);
        self.on_stack[node] = true;
        call_stack.push((node as u32, self.adj.offsets[node] as usize));
    }

    fn strong_connect_iterative(&mut self, root: usize, call_stack: &mut Vec<(u32, usize)>) {
        self.push_visit(root, call_stack);

        while let Some((node_u32, cursor)) = call_stack.last_mut() {
            let node = *node_u32 as usize;
            let end = self.adj.offsets[node + 1] as usize;
            if *cursor < end {
                let neighbor = self.adj.edges[*cursor] as usize;
                *cursor += 1;
                if self.indices[neighbor] == usize::MAX {
                    self.push_visit(neighbor, call_stack);
                } else if self.on_stack[neighbor] {
                    self.lowlinks[node] = self.lowlinks[node].min(self.indices[neighbor]);
                }
                continue;
            }

            call_stack.pop();
            if let Some(&(parent_u32, _)) = call_stack.last() {
                let parent = parent_u32 as usize;
                self.lowlinks[parent] = self.lowlinks[parent].min(self.lowlinks[node]);
            }
            if self.lowlinks[node] == self.indices[node] {
                self.pop_scc_component(node);
            }
        }
    }
}

pub fn run_analyze_dependency_graph(edges: &[Vec<String>]) -> GraphAnalysis {
    let mut unique_names: BTreeSet<&str> = BTreeSet::new();
    for edge in edges {
        if edge.len() >= 2 {
            unique_names.insert(edge[0].as_str());
            unique_names.insert(edge[1].as_str());
        }
    }

    let node_names: Vec<String> = unique_names.iter().map(|&s| s.to_string()).collect();
    let mut name_to_id: FxHashMap<&str, u32> =
        FxHashMap::with_capacity_and_hasher(node_names.len(), BuildHasherDefault::default());
    for (id, &name) in unique_names.iter().enumerate() {
        name_to_id.insert(name, id as u32);
    }

    let total = node_names.len();
    let mut raw_edges: Vec<(u32, u32)> = Vec::with_capacity(edges.len());
    for edge in edges {
        if edge.len() >= 2 {
            if let (Some(&u), Some(&v)) = (
                name_to_id.get(edge[0].as_str()),
                name_to_id.get(edge[1].as_str()),
            ) {
                raw_edges.push((u, v));
            }
        }
    }
    raw_edges.sort_unstable();
    raw_edges.dedup();

    let adj = CsrAdjacency::from_directed_pairs(total, &raw_edges);
    let mut in_degree = vec![0u32; total];
    for &(_, v) in &raw_edges {
        in_degree[v as usize] += 1;
    }

    // 1. Iterative Tarjan's Strongly Connected Components (SCC) over flat CSR IDs
    let mut tarjan = TarjanState::new(&node_names, &adj);
    let mut call_stack = Vec::with_capacity(total.min(256));
    for node_id in 0..total {
        if tarjan.indices[node_id] == usize::MAX {
            tarjan.strong_connect_iterative(node_id, &mut call_stack);
        }
    }
    let cycles = tarjan.cycles;
    let sccs = tarjan.sccs;

    // 2. Kahn's Topological Sort over flat CSR IDs
    let topological_order = kahn_topological_sort(&node_names, &adj, &in_degree);

    let is_acyclic = cycles.is_empty();

    GraphAnalysis {
        cycles,
        topological_order,
        strongly_connected_components: sccs,
        is_acyclic,
    }
}

/// Computes deterministic topological order with cycle-node preservation via Kahn's algorithm.
fn kahn_topological_sort(
    node_names: &[String],
    adj: &CsrAdjacency,
    in_degree: &[u32],
) -> Vec<String> {
    let total = node_names.len();
    let mut in_degree_copy = in_degree.to_vec();
    let mut queue: BTreeSet<usize> = BTreeSet::new();
    for (node_id, &deg) in in_degree_copy.iter().enumerate() {
        if deg == 0 {
            queue.insert(node_id);
        }
    }

    let mut visited = vec![false; total];
    let mut topological_order = Vec::with_capacity(total);
    while let Some(current) = queue.pop_first() {
        visited[current] = true;
        topological_order.push(node_names[current].clone());

        for &next_u32 in adj.neighbors(current) {
            let next = next_u32 as usize;
            in_degree_copy[next] = in_degree_copy[next].saturating_sub(1);
            if in_degree_copy[next] == 0 {
                queue.insert(next);
            }
        }
    }

    // Append any unvisited nodes from cycles in lexicographical order
    for (node_id, &was_visited) in visited.iter().enumerate() {
        if !was_visited {
            topological_order.push(node_names[node_id].clone());
        }
    }

    topological_order
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DominatorTreeResult {
    pub entry: String,
    pub reachable_nodes: Vec<String>,
    pub idom: HashMap<String, String>,
    pub dominance_frontiers: HashMap<String, Vec<String>>,
    pub loop_headers: Vec<String>,
    pub back_edges: Vec<(String, String)>,
}

fn intersect_idom(mut b1: usize, mut b2: usize, doms: &[usize], rpo_index: &[usize]) -> usize {
    while b1 != b2 {
        while rpo_index[b1] > rpo_index[b2] {
            b1 = doms[b1];
        }
        while rpo_index[b2] > rpo_index[b1] {
            b2 = doms[b2];
        }
    }
    b1
}

fn node_dominates(doms: &[usize], mut u: usize, v: usize) -> bool {
    if u == v {
        return true;
    }
    while u != doms[u] && u != usize::MAX {
        u = doms[u];
        if u == v {
            return true;
        }
    }
    false
}

pub(crate) struct IndexedGraph<'a> {
    pub(crate) all_node_names: Vec<String>,
    pub(crate) name_to_id: FxHashMap<&'a str, usize>,
    pub(crate) succs: CsrAdjacency,
    pub(crate) preds: CsrAdjacency,
}

impl<'a> IndexedGraph<'a> {
    pub(crate) fn build(entry: &'a str, nodes: &'a [String], edges: &'a [Vec<String>]) -> Self {
        let mut node_set: BTreeSet<&'a str> = BTreeSet::new();
        node_set.insert(entry);
        for n in nodes {
            node_set.insert(n.as_str());
        }
        for edge in edges {
            if edge.len() >= 2 {
                node_set.insert(edge[0].as_str());
                node_set.insert(edge[1].as_str());
            }
        }

        let all_node_names: Vec<String> = node_set.iter().map(|&s| s.to_string()).collect();
        let mut name_to_id: FxHashMap<&'a str, usize> = FxHashMap::with_capacity_and_hasher(
            all_node_names.len(),
            BuildHasherDefault::default(),
        );
        for (idx, &name) in node_set.iter().enumerate() {
            name_to_id.insert(name, idx);
        }

        let total = all_node_names.len();
        let mut fwd_pairs: Vec<(u32, u32)> = Vec::with_capacity(edges.len());
        let mut rev_pairs: Vec<(u32, u32)> = Vec::with_capacity(edges.len());
        for edge in edges {
            if edge.len() >= 2 {
                if let (Some(&u), Some(&v)) = (
                    name_to_id.get(edge[0].as_str()),
                    name_to_id.get(edge[1].as_str()),
                ) {
                    fwd_pairs.push((u as u32, v as u32));
                    rev_pairs.push((v as u32, u as u32));
                }
            }
        }

        Self {
            all_node_names,
            name_to_id,
            succs: CsrAdjacency::from_directed_pairs(total, &fwd_pairs),
            preds: CsrAdjacency::from_directed_pairs(total, &rev_pairs),
        }
    }
}

fn compute_rpo(entry_id: usize, succs: &CsrAdjacency, total: usize) -> (Vec<usize>, Vec<usize>) {
    let mut visited = vec![false; total];
    let mut post_order = Vec::with_capacity(total);
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(total.min(256));

    if entry_id < total {
        visited[entry_id] = true;
        stack.push((entry_id, succs.offsets[entry_id] as usize));
    }

    while let Some((node, cursor)) = stack.last_mut() {
        let node_id = *node;
        let end = succs.offsets[node_id + 1] as usize;
        if *cursor < end {
            let nxt = succs.edges[*cursor] as usize;
            *cursor += 1;
            if !visited[nxt] {
                visited[nxt] = true;
                stack.push((nxt, succs.offsets[nxt] as usize));
            }
        } else {
            stack.pop();
            post_order.push(node_id);
        }
    }

    let mut rpo = post_order;
    rpo.reverse();

    let mut rpo_index = vec![usize::MAX; total];
    for (idx, &node) in rpo.iter().enumerate() {
        rpo_index[node] = idx;
    }
    (rpo, rpo_index)
}

fn compute_immediate_dominators(
    entry_id: usize,
    rpo: &[usize],
    rpo_index: &[usize],
    preds: &CsrAdjacency,
    total: usize,
) -> Vec<usize> {
    let mut doms = vec![usize::MAX; total];
    doms[entry_id] = entry_id;

    let mut changed = true;
    while changed {
        changed = false;
        for &b in &rpo[1..] {
            let mut new_idom = usize::MAX;
            for &p_u32 in preds.neighbors(b) {
                let p = p_u32 as usize;
                if doms[p] != usize::MAX {
                    new_idom = p;
                    break;
                }
            }

            if new_idom != usize::MAX {
                for &p_u32 in preds.neighbors(b) {
                    let p = p_u32 as usize;
                    if p != new_idom && doms[p] != usize::MAX {
                        new_idom = intersect_idom(p, new_idom, &doms, rpo_index);
                    }
                }

                if doms[b] != new_idom {
                    doms[b] = new_idom;
                    changed = true;
                }
            }
        }
    }
    doms
}

fn compute_dominance_frontiers(
    rpo: &[usize],
    preds: &CsrAdjacency,
    doms: &[usize],
    total: usize,
) -> Vec<BTreeSet<usize>> {
    let mut df: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); total];
    for &b in rpo {
        if preds.degree(b) >= 2 {
            for &p_u32 in preds.neighbors(b) {
                let mut runner = p_u32 as usize;
                while runner != doms[b] && runner != usize::MAX {
                    df[runner].insert(b);
                    if runner == doms[runner] {
                        break;
                    }
                    runner = doms[runner];
                }
            }
        }
    }
    df
}

fn detect_back_edges(
    edges: &[Vec<String>],
    name_to_id: &FxHashMap<&str, usize>,
    doms: &[usize],
) -> (Vec<(String, String)>, Vec<String>) {
    let mut back_edges = Vec::new();
    let mut loop_headers_set = BTreeSet::new();

    for edge in edges {
        if edge.len() >= 2 {
            if let (Some(&u), Some(&v)) = (
                name_to_id.get(edge[0].as_str()),
                name_to_id.get(edge[1].as_str()),
            ) {
                if doms[u] != usize::MAX && doms[v] != usize::MAX && node_dominates(doms, u, v) {
                    back_edges.push((edge[0].clone(), edge[1].clone()));
                    loop_headers_set.insert(edge[1].clone());
                }
            }
        }
    }

    (back_edges, loop_headers_set.into_iter().collect())
}

pub fn compute_dominator_tree(
    entry: &str,
    nodes: &[String],
    edges: &[Vec<String>],
) -> DominatorTreeResult {
    let graph = IndexedGraph::build(entry, nodes, edges);
    let entry_id = *graph.name_to_id.get(entry).unwrap_or(&0);
    let total = graph.all_node_names.len();

    let (rpo, rpo_index) = compute_rpo(entry_id, &graph.succs, total);
    let doms = compute_immediate_dominators(entry_id, &rpo, &rpo_index, &graph.preds, total);
    let df = compute_dominance_frontiers(&rpo, &graph.preds, &doms, total);
    let (back_edges, loop_headers) = detect_back_edges(edges, &graph.name_to_id, &doms);

    let reachable_names: Vec<String> = rpo
        .iter()
        .map(|&idx| graph.all_node_names[idx].clone())
        .collect();
    let mut idom_map = HashMap::new();
    for &b in &rpo {
        if b != entry_id && doms[b] != usize::MAX {
            idom_map.insert(
                graph.all_node_names[b].clone(),
                graph.all_node_names[doms[b]].clone(),
            );
        }
    }

    let mut df_map = HashMap::new();
    for &b in &rpo {
        let targets: Vec<String> = df[b]
            .iter()
            .map(|&idx| graph.all_node_names[idx].clone())
            .collect();
        df_map.insert(graph.all_node_names[b].clone(), targets);
    }

    DominatorTreeResult {
        entry: entry.to_string(),
        reachable_nodes: reachable_names,
        idom: idom_map,
        dominance_frontiers: df_map,
        loop_headers,
        back_edges,
    }
}

/// Computes transitive closure over a dense boolean adjacency matrix using Warshall's algorithm.
/// Operates on a flat row-major slice of size * size in-place with zero intermediate heap allocations.
pub fn compute_warshall_transitive_closure(matrix: &mut [u8], size: usize) {
    if size == 0 || matrix.len() < size * size {
        return;
    }

    for k in 0..size {
        let k_row = k * size;
        for i in 0..size {
            let i_row = i * size;
            if matrix[i_row + k] == 1 {
                for j in 0..size {
                    if matrix[i_row + j] == 0 && matrix[k_row + j] == 1 {
                        matrix[i_row + j] = 1;
                    }
                }
            }
        }
    }
}

/// Bit-parallel SWAR Warshall transitive closure utilizing 64-bit words for 64x parallel bit operations.
pub fn compute_bit_parallel_warshall(matrix: &mut [u64], words_per_row: usize, size: usize) {
    if size == 0 || words_per_row == 0 || matrix.len() < size * words_per_row {
        return;
    }

    for k in 0..size {
        let k_word_idx = k / BITS_PER_U64_WORD;
        let k_bit_mask = 1u64 << (k % BITS_PER_U64_WORD);
        let k_row = k * words_per_row;

        for i in 0..size {
            let i_row = i * words_per_row;
            if (matrix[i_row + k_word_idx] & k_bit_mask) != 0 {
                for w in 0..words_per_row {
                    matrix[i_row + w] |= matrix[k_row + w];
                }
            }
        }
    }
}

/// Computes forward reachable transitive closure from seeds using an allocation-thin pointer BFS queue.
pub fn compute_bfs_transitive_closure(
    seeds: &[String],
    adjacency: &HashMap<String, Vec<String>>,
    max_depth: usize,
) -> Vec<String> {
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue_nodes: Vec<String> = Vec::new();
    let mut queue_depths: Vec<usize> = Vec::new();

    for seed in seeds {
        if !visited.contains(seed) {
            visited.insert(seed.clone());
            queue_nodes.push(seed.clone());
            queue_depths.push(0);
        }
    }

    let mut head = 0usize;
    while head < queue_nodes.len() {
        let current_node = queue_nodes[head].clone();
        let current_depth = queue_depths[head];
        head += 1;

        if current_depth >= max_depth {
            continue;
        }

        if let Some(neighbors) = adjacency.get(&current_node) {
            for neighbor in neighbors {
                if !visited.contains(neighbor) {
                    visited.insert(neighbor.clone());
                    queue_nodes.push(neighbor.clone());
                    queue_depths.push(current_depth + 1);
                }
            }
        }
    }

    queue_nodes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_acyclic_graph() {
        let edges = vec![
            vec!["a".to_string(), "b".to_string()],
            vec!["b".to_string(), "c".to_string()],
        ];
        let analysis = run_analyze_dependency_graph(&edges);
        assert!(analysis.is_acyclic);
        assert_eq!(analysis.topological_order, vec!["a", "b", "c"]);
    }

    #[test]
    fn test_cyclic_graph() {
        let edges = vec![
            vec!["a".to_string(), "b".to_string()],
            vec!["b".to_string(), "a".to_string()],
        ];
        let analysis = run_analyze_dependency_graph(&edges);
        assert!(!analysis.is_acyclic);
        assert_eq!(analysis.cycles.len(), 1);
    }

    #[test]
    fn test_dominator_diamond() {
        let edges = vec![
            vec!["A".to_string(), "B".to_string()],
            vec!["A".to_string(), "C".to_string()],
            vec!["B".to_string(), "D".to_string()],
            vec!["C".to_string(), "D".to_string()],
        ];
        let res = compute_dominator_tree("A", &[], &edges);
        assert_eq!(res.entry, "A");
        assert_eq!(res.idom.get("B").unwrap(), "A");
        assert_eq!(res.idom.get("C").unwrap(), "A");
        assert_eq!(res.idom.get("D").unwrap(), "A");

        let df_b = res.dominance_frontiers.get("B").unwrap();
        assert_eq!(df_b, &vec!["D".to_string()]);
        let df_c = res.dominance_frontiers.get("C").unwrap();
        assert_eq!(df_c, &vec!["D".to_string()]);
    }

    #[test]
    fn test_dominator_loop() {
        let edges = vec![
            vec!["A".to_string(), "B".to_string()],
            vec!["B".to_string(), "C".to_string()],
            vec!["C".to_string(), "B".to_string()],
            vec!["C".to_string(), "D".to_string()],
        ];
        let res = compute_dominator_tree("A", &[], &edges);
        assert_eq!(res.idom.get("B").unwrap(), "A");
        assert_eq!(res.idom.get("C").unwrap(), "B");
        assert_eq!(res.idom.get("D").unwrap(), "C");

        assert_eq!(res.loop_headers, vec!["B".to_string()]);
        assert_eq!(res.back_edges, vec![("C".to_string(), "B".to_string())]);
    }

    #[test]
    fn test_dataflow_fixed_point() {
        let edges = vec![
            vec!["n1".to_string(), "n2".to_string()],
            vec!["n2".to_string(), "n3".to_string()],
        ];
        let mut gen = HashMap::new();
        gen.insert("n1".to_string(), vec!["x".to_string()]);
        gen.insert("n2".to_string(), vec!["y".to_string()]);

        let mut kill = HashMap::new();
        kill.insert("n2".to_string(), vec!["x".to_string()]);

        let res = solve_dataflow("n1", &[], &edges, true, &gen, &kill);
        assert!(res.iterations >= 2);
        let out_n3 = res.out_sets.get("n3").unwrap();
        assert!(out_n3.contains(&"y".to_string()));
        assert!(!out_n3.contains(&"x".to_string()));
    }

    #[test]
    fn test_backward_dataflow() {
        let edges = vec![
            vec!["entry".to_string(), "middle".to_string()],
            vec!["middle".to_string(), "exit".to_string()],
        ];
        let mut gen = HashMap::new();
        gen.insert("exit".to_string(), vec!["live_var".to_string()]);

        let res = solve_dataflow("entry", &[], &edges, false, &gen, &HashMap::new());
        assert!(res.iterations >= 2);
        let in_middle = res.in_sets.get("middle").unwrap();
        assert!(in_middle.contains(&"live_var".to_string()));
    }

    #[test]
    fn test_dataflow_multi_predecessor_union() {
        let edges = vec![
            vec!["P1".to_string(), "Merge".to_string()],
            vec!["P2".to_string(), "Merge".to_string()],
        ];
        let mut gen = HashMap::new();
        gen.insert("P1".to_string(), vec!["fact_from_p1".to_string()]);
        gen.insert("P2".to_string(), vec!["fact_from_p2".to_string()]);

        let res = solve_dataflow("P1", &[], &edges, true, &gen, &HashMap::new());
        let in_merge = res.in_sets.get("Merge").unwrap();
        assert!(in_merge.contains(&"fact_from_p1".to_string()));
        assert!(in_merge.contains(&"fact_from_p2".to_string()));
    }

    #[test]
    fn test_empty_graph() {
        let empty_analysis = run_analyze_dependency_graph(&[]);
        assert!(empty_analysis.is_acyclic);
        assert!(empty_analysis.cycles.is_empty());
        assert!(empty_analysis.topological_order.is_empty());
    }

    #[test]
    fn test_self_loop() {
        let edges = vec![vec!["A".to_string(), "A".to_string()]];
        let analysis = run_analyze_dependency_graph(&edges);
        assert!(!analysis.is_acyclic);
        assert_eq!(analysis.cycles.len(), 1);
        assert_eq!(analysis.cycles[0], vec!["A".to_string(), "A".to_string()]);
    }

    #[test]
    fn test_disconnected_components() {
        let edges = vec![
            vec!["A".to_string(), "B".to_string()],
            vec!["C".to_string(), "D".to_string()],
            vec!["E".to_string(), "F".to_string()],
            vec!["F".to_string(), "E".to_string()],
        ];
        let analysis = run_analyze_dependency_graph(&edges);
        assert!(!analysis.is_acyclic);
        assert_eq!(analysis.cycles.len(), 1);
        assert!(analysis.strongly_connected_components.len() >= 3);
    }

    #[test]
    fn test_topological_sort_kahn() {
        let edges = vec![
            vec!["A".to_string(), "B".to_string()],
            vec!["B".to_string(), "C".to_string()],
            vec!["C".to_string(), "D".to_string()],
        ];
        let analysis = run_analyze_dependency_graph(&edges);
        assert!(analysis.is_acyclic);
        assert_eq!(analysis.topological_order, vec!["A", "B", "C", "D"]);
    }

    #[test]
    fn test_dominator_tree_deep_chain() {
        let edges = vec![
            vec!["N0".to_string(), "N1".to_string()],
            vec!["N1".to_string(), "N2".to_string()],
            vec!["N2".to_string(), "N3".to_string()],
            vec!["N3".to_string(), "N4".to_string()],
        ];
        let res = compute_dominator_tree("N0", &[], &edges);
        assert_eq!(res.idom.get("N1").unwrap(), "N0");
        assert_eq!(res.idom.get("N2").unwrap(), "N1");
        assert_eq!(res.idom.get("N3").unwrap(), "N2");
        assert_eq!(res.idom.get("N4").unwrap(), "N3");
        assert!(res.loop_headers.is_empty());
    }

    #[test]
    fn test_warshall_transitive_closure() {
        // 3 nodes: 0 -> 1, 1 -> 2
        let mut matrix = vec![
            1, 1, 0, // row 0
            0, 1, 1, // row 1
            0, 0, 1, // row 2
        ];
        compute_warshall_transitive_closure(&mut matrix, 3);
        // Indexed as `row * 3 + column` for readability against the row layout above. Clippy
        // rejects the literal multiplication (`erasing_op`/`identity_op`) because it folds to a
        // constant, so the stride is named here instead: the expression stays `row + column`
        // shaped while no longer tripping the fold.
        const STRIDE: usize = 3;
        let at = |row: usize, column: usize| matrix[row * STRIDE + column];
        // After closure: 0 should reach 2
        assert_eq!(at(0, 2), 1);
        assert_eq!(at(1, 2), 1);
        assert_eq!(at(2, 0), 0);
    }

    #[test]
    fn test_bit_parallel_warshall() {
        // 3 nodes packed into 1 u64 word per row
        let mut matrix = vec![
            (1 << 0) | (1 << 1), // 0 -> 0, 1
            (1 << 1) | (1 << 2), // 1 -> 1, 2
            (1 << 2),            // 2 -> 2
        ];
        compute_bit_parallel_warshall(&mut matrix, 1, 3);
        // 0 should reach 2
        assert_eq!(matrix[0] & (1 << 2), 1 << 2);
    }

    #[test]
    fn test_bfs_transitive_closure() {
        let mut adj = HashMap::new();
        adj.insert("A".to_string(), vec!["B".to_string()]);
        adj.insert("B".to_string(), vec!["C".to_string()]);
        adj.insert("C".to_string(), vec!["D".to_string()]);

        let reachable_all = compute_bfs_transitive_closure(&["A".to_string()], &adj, 10);
        assert_eq!(reachable_all, vec!["A", "B", "C", "D"]);

        let reachable_depth_1 = compute_bfs_transitive_closure(&["A".to_string()], &adj, 1);
        assert_eq!(reachable_depth_1, vec!["A", "B"]);
    }

    #[test]
    fn test_deep_chain_iterative_tarjan_and_dataflow_parity() {
        let count = 2_000usize;
        let mut edges = Vec::with_capacity(count);
        for i in 0..count {
            edges.push(vec![format!("N{i:04}"), format!("N{:04}", i + 1)]);
        }
        edges.push(vec![format!("N{count:04}"), "N0000".to_string()]);

        let analysis = run_analyze_dependency_graph(&edges);
        assert!(!analysis.is_acyclic);
        assert_eq!(analysis.cycles.len(), 1);
        assert_eq!(analysis.cycles[0].len(), count + 1);

        let dom = compute_dominator_tree("N0000", &[], &edges);
        assert_eq!(dom.reachable_nodes.len(), count + 1);
        assert_eq!(dom.idom.get("N2000").map(String::as_str), Some("N1999"));

        let mut gen = HashMap::new();
        gen.insert("N0000".to_string(), vec!["taint".to_string()]);
        let mut kill = HashMap::new();
        kill.insert("N1000".to_string(), vec!["taint".to_string()]);
        let fwd = solve_dataflow("N0000", &[], &edges, true, &gen, &kill);
        assert!(fwd.iterations <= 4);
        assert!(fwd.out_sets["N0999"].contains(&"taint".to_string()));
        assert!(!fwd.out_sets["N1000"].contains(&"taint".to_string()));

        let bwd = solve_dataflow("N0000", &[], &edges, false, &gen, &HashMap::new());
        assert!(bwd.iterations <= 4);
        assert!(bwd.in_sets["N0500"].contains(&"taint".to_string()));
    }
}
