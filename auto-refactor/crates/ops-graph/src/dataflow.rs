//! Module: Native Acceleration Kernel — Intra-procedural Dataflow Analysis
//! Crate: ops-graph
//! Architecture Role: Bit-parallel intra-procedural forward and backward dataflow equations solver.

use crate::{CsrAdjacency, IndexedGraph, BITS_PER_U64_WORD, MAX_DATAFLOW_ITERATIONS};
use std::collections::{BTreeSet, HashMap};

/// Result of intra-procedural dataflow equation analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataflowResult {
    pub in_sets: HashMap<String, Vec<String>>,
    pub out_sets: HashMap<String, Vec<String>>,
    pub iterations: usize,
}

/// Configuration parameter object for dataflow equations solver.
#[derive(Debug, Clone)]
pub struct DataflowConfig<'a> {
    pub entry: &'a str,
    pub nodes: &'a [String],
    pub edges: &'a [Vec<String>],
    pub forward: bool,
    pub gen_map: &'a HashMap<String, Vec<String>>,
    pub kill_map: &'a HashMap<String, Vec<String>>,
}

/// Helper for executing a single forward dataflow node convergence step over 64-bit word bitsets.
/// Returns `true` iff `out_words` changed for `node_idx`.
fn step_forward_dataflow_bits(
    node_idx: usize,
    words_per_node: usize,
    preds: &[u32],
    gen_words: &[u64],
    kill_words: &[u64],
    in_words: &mut [u64],
    out_words: &mut [u64],
) -> bool {
    let base = node_idx * words_per_node;
    let mut out_changed = false;

    for w in 0..words_per_node {
        let mut new_in_word = 0u64;
        for &p in preds {
            new_in_word |= out_words[p as usize * words_per_node + w];
        }
        in_words[base + w] = new_in_word;
        let new_out_word = gen_words[base + w] | (new_in_word & !kill_words[base + w]);
        if out_words[base + w] != new_out_word {
            out_words[base + w] = new_out_word;
            out_changed = true;
        }
    }

    out_changed
}

/// Helper for executing a single backward dataflow node convergence step over 64-bit word bitsets.
/// Returns `true` iff `in_words` changed for `node_idx`.
fn step_backward_dataflow_bits(
    node_idx: usize,
    words_per_node: usize,
    succs: &[u32],
    gen_words: &[u64],
    kill_words: &[u64],
    in_words: &mut [u64],
    out_words: &mut [u64],
) -> bool {
    let base = node_idx * words_per_node;
    let mut in_changed = false;

    for w in 0..words_per_node {
        let mut new_out_word = 0u64;
        for &s in succs {
            new_out_word |= in_words[s as usize * words_per_node + w];
        }
        out_words[base + w] = new_out_word;
        let new_in_word = gen_words[base + w] | (new_out_word & !kill_words[base + w]);
        if in_words[base + w] != new_in_word {
            in_words[base + w] = new_in_word;
            in_changed = true;
        }
    }

    in_changed
}

/// Solves intra-procedural forward or backward dataflow equations using backward-compatible signature.
pub fn solve_dataflow(
    entry: &str,
    nodes: &[String],
    edges: &[Vec<String>],
    forward: bool,
    gen_map: &HashMap<String, Vec<String>>,
    kill_map: &HashMap<String, Vec<String>>,
) -> DataflowResult {
    let config = DataflowConfig {
        entry,
        nodes,
        edges,
        forward,
        gen_map,
        kill_map,
    };
    solve_dataflow_configured(&config)
}

fn decode_bitset_row(row_words: &[u64], fact_names: &[String]) -> Vec<String> {
    let mut facts = Vec::new();
    for (w_idx, &word) in row_words.iter().enumerate() {
        let mut bits = word;
        while bits != 0 {
            let bit_pos = bits.trailing_zeros() as usize;
            let fact_id = w_idx * BITS_PER_U64_WORD + bit_pos;
            if let Some(name) = fact_names.get(fact_id) {
                facts.push(name.clone());
            }
            bits &= bits - 1;
        }
    }
    facts
}

fn build_fact_index<'a>(
    gen_map: &'a HashMap<String, Vec<String>>,
    kill_map: &'a HashMap<String, Vec<String>>,
) -> (Vec<String>, HashMap<&'a str, usize>) {
    let mut unique_facts: BTreeSet<&str> = BTreeSet::new();
    for facts in gen_map.values().chain(kill_map.values()) {
        for fact in facts {
            unique_facts.insert(fact.as_str());
        }
    }
    let fact_names: Vec<String> = unique_facts.iter().map(|&name| name.to_string()).collect();
    let fact_to_id: HashMap<&str, usize> = unique_facts
        .into_iter()
        .enumerate()
        .map(|(id, name)| (name, id))
        .collect();
    (fact_names, fact_to_id)
}

fn encode_fact_bits(
    fact_map: &HashMap<String, Vec<String>>,
    node_name: &str,
    fact_to_id: &HashMap<&str, usize>,
    dest_slice: &mut [u64],
) {
    let Some(facts) = fact_map.get(node_name) else {
        return;
    };
    for fact in facts {
        if let Some(&fid) = fact_to_id.get(fact.as_str()) {
            dest_slice[fid / BITS_PER_U64_WORD] |= 1u64 << (fid % BITS_PER_U64_WORD);
        }
    }
}

fn push_dfs_component(
    seed: usize,
    succs: &CsrAdjacency,
    visited: &mut [bool],
    stack: &mut Vec<(usize, usize)>,
    post_order: &mut Vec<usize>,
) {
    if visited[seed] {
        return;
    }
    visited[seed] = true;
    stack.push((seed, succs.offsets[seed] as usize));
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
}

fn compute_full_dfs_orders(entry_id: usize, graph: &IndexedGraph<'_>) -> (Vec<usize>, Vec<usize>) {
    let total = graph.all_node_names.len();
    let mut visited = vec![false; total];
    let mut post_order = Vec::with_capacity(total);
    let mut stack = Vec::with_capacity(total.min(256));

    if entry_id < total {
        push_dfs_component(
            entry_id,
            &graph.succs,
            &mut visited,
            &mut stack,
            &mut post_order,
        );
    }
    for seed in 0..total {
        push_dfs_component(
            seed,
            &graph.succs,
            &mut visited,
            &mut stack,
            &mut post_order,
        );
    }

    let mut rpo = post_order.clone();
    rpo.reverse();
    (rpo, post_order)
}

#[inline]
fn mark_dirty_neighbors(
    neighbors: &[u32],
    current_pos: usize,
    iterations: usize,
    order_pos: &[usize],
    dirty: &mut [u64],
    next_dirty: &mut [u64],
) -> bool {
    let mut queued_next = false;
    for &nbr in neighbors {
        let idx = nbr as usize;
        let word = idx / BITS_PER_U64_WORD;
        let bit = 1u64 << (idx % BITS_PER_U64_WORD);
        if order_pos[idx] > current_pos {
            dirty[word] |= bit;
            if iterations == 1 {
                next_dirty[word] |= bit;
                queued_next = true;
            }
        } else {
            next_dirty[word] |= bit;
            queued_next = true;
        }
    }
    queued_next
}

struct DataflowBuffers<'a> {
    words_per_node: usize,
    gen_words: &'a [u64],
    kill_words: &'a [u64],
    in_words: &'a mut [u64],
    out_words: &'a mut [u64],
}

fn run_dataflow_fixpoint(
    entry_id: usize,
    graph: &IndexedGraph<'_>,
    forward: bool,
    bufs: &mut DataflowBuffers<'_>,
) -> usize {
    let total = graph.all_node_names.len();
    if total == 0 {
        return 0;
    }

    let (rpo, post_order) = compute_full_dfs_orders(entry_id, graph);
    let order = if forward { &rpo } else { &post_order };
    let mut order_pos = vec![0usize; total];
    for (pos, &node_idx) in order.iter().enumerate() {
        order_pos[node_idx] = pos;
    }

    let num_node_words = total.div_ceil(BITS_PER_U64_WORD);
    let mut dirty = vec![!0u64; num_node_words];
    let rem_bits = total % BITS_PER_U64_WORD;
    if rem_bits != 0 {
        dirty[num_node_words - 1] = (1u64 << rem_bits) - 1;
    }
    let mut next_dirty = vec![0u64; num_node_words];

    let mut iterations = 0usize;
    let mut any_dirty = true;

    while any_dirty && iterations < MAX_DATAFLOW_ITERATIONS {
        any_dirty = false;
        next_dirty.fill(0);
        iterations += 1;

        for (pos, &node_idx) in order.iter().enumerate() {
            if (dirty[node_idx / BITS_PER_U64_WORD] & (1u64 << (node_idx % BITS_PER_U64_WORD))) == 0
            {
                continue;
            }
            if forward {
                if step_forward_dataflow_bits(
                    node_idx,
                    bufs.words_per_node,
                    graph.preds.neighbors(node_idx),
                    bufs.gen_words,
                    bufs.kill_words,
                    bufs.in_words,
                    bufs.out_words,
                ) {
                    any_dirty |= mark_dirty_neighbors(
                        graph.succs.neighbors(node_idx),
                        pos,
                        iterations,
                        &order_pos,
                        &mut dirty,
                        &mut next_dirty,
                    );
                }
            } else if step_backward_dataflow_bits(
                node_idx,
                bufs.words_per_node,
                graph.succs.neighbors(node_idx),
                bufs.gen_words,
                bufs.kill_words,
                bufs.in_words,
                bufs.out_words,
            ) {
                any_dirty |= mark_dirty_neighbors(
                    graph.preds.neighbors(node_idx),
                    pos,
                    iterations,
                    &order_pos,
                    &mut dirty,
                    &mut next_dirty,
                );
            }
        }
        std::mem::swap(&mut dirty, &mut next_dirty);
    }
    iterations
}

/// Solves intra-procedural forward or backward dataflow equations using structured config object.
pub fn solve_dataflow_configured(config: &DataflowConfig<'_>) -> DataflowResult {
    let graph = IndexedGraph::build(config.entry, config.nodes, config.edges);
    let entry_id = *graph.name_to_id.get(config.entry).unwrap_or(&0);
    let total = graph.all_node_names.len();
    let (fact_names, fact_to_id) = build_fact_index(config.gen_map, config.kill_map);

    let words_per_node = fact_names.len().div_ceil(BITS_PER_U64_WORD).max(1);
    let buf_len = total * words_per_node;
    let mut in_words = vec![0u64; buf_len];
    let mut out_words = vec![0u64; buf_len];
    let mut gen_words = vec![0u64; buf_len];
    let mut kill_words = vec![0u64; buf_len];

    for (node_idx, name) in graph.all_node_names.iter().enumerate() {
        let base = node_idx * words_per_node;
        encode_fact_bits(
            config.gen_map,
            name,
            &fact_to_id,
            &mut gen_words[base..base + words_per_node],
        );
        encode_fact_bits(
            config.kill_map,
            name,
            &fact_to_id,
            &mut kill_words[base..base + words_per_node],
        );
    }

    let mut bufs = DataflowBuffers {
        words_per_node,
        gen_words: &gen_words,
        kill_words: &kill_words,
        in_words: &mut in_words,
        out_words: &mut out_words,
    };
    let iterations = run_dataflow_fixpoint(entry_id, &graph, config.forward, &mut bufs);

    let mut in_map = HashMap::with_capacity(total);
    let mut out_map = HashMap::with_capacity(total);
    for (node_idx, name) in graph.all_node_names.iter().enumerate() {
        let base = node_idx * words_per_node;
        in_map.insert(
            name.clone(),
            decode_bitset_row(&in_words[base..base + words_per_node], &fact_names),
        );
        out_map.insert(
            name.clone(),
            decode_bitset_row(&out_words[base..base + words_per_node], &fact_names),
        );
    }

    DataflowResult {
        in_sets: in_map,
        out_sets: out_map,
        iterations,
    }
}
