//! Module: fg-gate — Trampoline Intra-File Call-Graph & Finding Emitter
//! File Path: crates/fg-gate/src/audit_engine/trampoline_graph.rs
//! Architecture Role: Builds intra-file forwarding edges, computes longest chain depths, and
//!   emits SSOT-validated `HYG-WRAP-001`, `HYG-WRAP-002`, and `GOV-GAM-001` findings.

use std::collections::HashMap;

use fg_core::error::FractalResult;

use crate::audit_engine::rule_registry::{record_finding, AuditFinding, AuditSeverity};

use super::trampoline::{is_cross_module_or_field_delegate, TrampolineCandidate};

pub(super) fn build_intra_file_edges(candidates: &[TrampolineCandidate]) -> Vec<Vec<usize>> {
    let len = candidates.len();
    let mut edges = vec![Vec::new(); len];
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::with_capacity(len);
    for (idx, cand) in candidates.iter().enumerate() {
        by_name.entry(cand.fn_name.as_str()).or_default().push(idx);
    }
    let mut src = 0usize;
    while src < len {
        if let Some(target_leaf) = local_callee_leaf(&candidates[src].callee_name) {
            if let Some(targets) = by_name.get(target_leaf) {
                for &dst in targets {
                    if dst != src && !edges[src].contains(&dst) {
                        edges[src].push(dst);
                    }
                }
            }
        }
        src += 1;
    }
    edges
}

fn local_callee_leaf(callee: &str) -> Option<&str> {
    if is_cross_module_or_field_delegate(callee) {
        return None;
    }
    if let Some(method) = callee
        .strip_prefix("self.")
        .or_else(|| callee.strip_prefix("this."))
    {
        return (!method.is_empty() && !method.contains('.')).then_some(method);
    }
    if let Some(method) = callee.strip_prefix("Self::") {
        return (!method.is_empty() && !method.contains("::")).then_some(method);
    }
    if callee.contains("::") || callee.contains('.') {
        return None;
    }
    (!callee.is_empty()).then_some(callee)
}

struct DepthSearch<'a> {
    edges: &'a [Vec<usize>],
    visiting: Vec<bool>,
    memo: Vec<usize>,
}

impl<'a> DepthSearch<'a> {
    fn dfs(&mut self, node: usize) -> (usize, bool) {
        let cached = self.memo[node];
        if cached != 0 {
            return (cached, false);
        }
        self.visiting[node] = true;
        let mut best = 1usize;
        let mut hit_cycle = false;
        for &next in &self.edges[node] {
            if self.visiting[next] {
                hit_cycle = true;
                if best < 2 {
                    best = 2;
                }
                continue;
            }
            let (next_depth, child_cycle) = self.dfs(next);
            if child_cycle {
                hit_cycle = true;
            }
            let child_depth = 1 + next_depth;
            if child_depth > best {
                best = child_depth;
            }
        }
        self.visiting[node] = false;
        if !hit_cycle {
            self.memo[node] = best;
        }
        (best, hit_cycle)
    }
}

pub(super) fn compute_chain_depths(edges: &[Vec<usize>]) -> Vec<usize> {
    let len = edges.len();
    let mut depths = vec![1usize; len];
    let mut search = DepthSearch {
        edges,
        visiting: vec![false; len],
        memo: vec![0usize; len],
    };
    let mut idx = 0usize;
    while idx < len {
        depths[idx] = search.dfs(idx).0;
        idx += 1;
    }
    depths
}

pub(super) fn mark_deep_chain_nodes(edges: &[Vec<usize>], depths: &[usize]) -> Vec<bool> {
    let len = edges.len();
    let mut marked = vec![false; len];
    let mut queue = Vec::with_capacity(len);
    let mut idx = 0usize;
    while idx < len {
        if depths[idx] >= 2 {
            marked[idx] = true;
            queue.push(idx);
        }
        idx += 1;
    }
    let mut head = 0usize;
    while head < queue.len() {
        let cur = queue[head];
        head += 1;
        for &next in &edges[cur] {
            if !marked[next] {
                marked[next] = true;
                queue.push(next);
            }
        }
    }
    marked
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_trampoline_findings(
    rel_path: &str,
    candidates: &[TrampolineCandidate],
    active: &[bool],
    depths: &[usize],
    in_deep_chain: &[bool],
    isolated_severity: AuditSeverity,
    gaming_triggered: bool,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    let mut gaming_line: Option<usize> = None;
    let mut saw_deep = false;
    let mut idx = 0usize;
    while idx < candidates.len() {
        if !active[idx] {
            idx += 1;
            continue;
        }
        let cand = &candidates[idx];
        if depths[idx] >= 2 && !saw_deep {
            gaming_line = Some(cand.line);
            saw_deep = true;
        } else if gaming_line.is_none() {
            gaming_line = Some(cand.line);
        }
        emit_candidate_finding(
            rel_path,
            cand,
            depths[idx],
            in_deep_chain[idx],
            isolated_severity,
            findings,
        )?;
        idx += 1;
    }

    if gaming_triggered {
        if let Some(line) = gaming_line {
            record_finding(
                findings,
                "GOV-GAM-001",
                "governance",
                AuditSeverity::Error,
                rel_path,
                line,
                String::from("Trampoline jump-call wrapper padding detected (anti-gaming trigger)"),
            )?;
        }
    }
    Ok(())
}

fn emit_candidate_finding(
    rel_path: &str,
    cand: &TrampolineCandidate,
    depth: usize,
    is_in_deep_chain: bool,
    isolated_severity: AuditSeverity,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    if depth >= 2 {
        record_finding(
            findings,
            "HYG-WRAP-002",
            "architecture",
            AuditSeverity::Error,
            rel_path,
            cand.line,
            format!(
                "Multi-hop pass-through jump chain (depth {depth}) at `{}` -> `{}`",
                cand.fn_name, cand.callee_name
            ),
        )
    } else if !is_in_deep_chain {
        record_finding(
            findings,
            "HYG-WRAP-001",
            "architecture",
            isolated_severity,
            rel_path,
            cand.line,
            format!(
                "Single-call pass-through trampoline wrapper `{}` -> `{}`",
                cand.fn_name, cand.callee_name
            ),
        )
    } else {
        Ok(())
    }
}
