//! Module: taxis_cmd::audit_cmd::topology_parse — Workspace Manifest & Dependency Cycle Parser
//! File Path: src/bin/taxis_cmd/audit_cmd/topology_parse.rs
//! Architecture Role: Parses root `[workspace] members`, per-crate internal `fg-*` dependencies,
//!   and detects cycles in the internal workspace crate DAG.

use std::collections::{BTreeMap, BTreeSet};

pub(super) fn extract_workspace_members(content: &str) -> Vec<String> {
    let mut members = Vec::new();
    let mut in_members = false;

    for raw_line in content.lines() {
        let stripped = raw_line.split('#').next().unwrap_or("").trim();
        if !in_members {
            if let Some(rest) = stripped.strip_prefix("members") {
                if rest.trim_start().starts_with('=') && rest.contains('[') {
                    in_members = true;
                } else {
                    continue;
                }
            } else {
                continue;
            }
        }
        collect_quoted_members(stripped, &mut members);
        if stripped.contains(']') {
            break;
        }
    }
    members
}

fn collect_quoted_members(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('"') else {
            break;
        };
        let entry = &after_start[..end];
        if let Some(last) = entry.rsplit('/').find(|seg| !seg.is_empty()) {
            out.push(last.to_owned());
        }
        rest = &after_start[end + 1..];
    }
}

pub(super) fn extract_internal_deps(content: &str) -> Vec<String> {
    let mut deps = Vec::new();
    let mut in_deps_table = false;

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') {
            in_deps_table = matches!(
                trimmed,
                "[dependencies]" | "[dev-dependencies]" | "[build-dependencies]"
            );
            continue;
        }
        if !in_deps_table || trimmed.starts_with('#') {
            continue;
        }
        let Some((lhs, _)) = trimmed.split_once('=') else {
            continue;
        };
        let dep_name = lhs.trim();
        if dep_name.starts_with("fg-") && !deps.iter().any(|existing| existing == dep_name) {
            push_owned_dep(&mut deps, dep_name);
        }
    }
    deps
}

pub(super) fn detect_dependency_cycles(
    graph: &BTreeMap<String, Vec<String>>,
    violations: &mut Vec<String>,
) {
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut trail = Vec::new();

    for node in graph.keys() {
        if !visited.contains(node.as_str()) {
            dfs_cycle(
                node,
                graph,
                &mut visiting,
                &mut visited,
                &mut trail,
                violations,
            );
        }
    }
}

fn dfs_cycle<'a>(
    node: &'a str,
    graph: &'a BTreeMap<String, Vec<String>>,
    visiting: &mut BTreeSet<&'a str>,
    visited: &mut BTreeSet<&'a str>,
    trail: &mut Vec<&'a str>,
    violations: &mut Vec<String>,
) {
    visiting.insert(node);
    trail.push(node);
    if let Some(neighbors) = graph.get(node) {
        for next in neighbors {
            if visiting.contains(next.as_str()) {
                push_cycle_violation(violations, trail, next);
            } else if !visited.contains(next.as_str()) {
                dfs_cycle(next, graph, visiting, visited, trail, violations);
            }
        }
    }
    trail.pop();
    visiting.remove(node);
    visited.insert(node);
}

fn push_owned_dep(out: &mut Vec<String>, dep: &str) {
    out.push(dep.to_owned());
}

#[cold]
fn push_cycle_violation(violations: &mut Vec<String>, trail: &[&str], back_edge: &str) {
    let mut joined = trail.join(" -> ");
    joined.push_str(" -> ");
    joined.push_str(back_edge);
    violations.push(format!(
        "FGT-DEP-001: Cyclic crate dependency detected: {joined}"
    ));
}
