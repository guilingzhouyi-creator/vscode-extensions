//! Module: taxis_cmd::audit_cmd::topology_parse — Workspace Manifest & Dependency Cycle Parser
//! File Path: src/bin/taxis_cmd/audit_cmd/topology_parse.rs
//! Architecture Role: Parses root `[workspace] members`, per-crate internal `fg-*` dependencies,
//!   and detects cycles in the internal workspace crate DAG.

use std::collections::{BTreeMap, BTreeSet};

/// Parsed optional `[workspace.metadata.taxis.topology]` layer & dependency matrix.
#[derive(Debug, Clone, Default)]
pub(super) struct TopologyMetadataConfig {
    pub(super) layers: BTreeMap<String, u8>,
    pub(super) allowed_deps: BTreeMap<String, Vec<String>>,
}

impl TopologyMetadataConfig {
    pub(super) fn is_configured(&self) -> bool {
        !self.layers.is_empty() || !self.allowed_deps.is_empty()
    }
}

/// Workspace member `(crate_name, relative_member_path)` extracted from `[workspace].members`.
pub(super) fn extract_workspace_members(content: &str) -> Vec<(String, String)> {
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

fn collect_quoted_members(line: &str, out: &mut Vec<(String, String)>) {
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('"') else {
            break;
        };
        let entry = &after_start[..end];
        if let Some(last) = entry.rsplit('/').find(|seg| !seg.is_empty()) {
            out.push((last.to_owned(), entry.trim_end_matches('/').to_owned()));
        }
        rest = &after_start[end + 1..];
    }
}

/// Parses optional `[workspace.metadata.taxis.topology]` layer and allowed-dependency matrices.
pub(super) fn extract_topology_metadata(content: &str) -> TopologyMetadataConfig {
    let mut cfg = TopologyMetadataConfig::default();
    let mut section = "";

    for raw_line in content.lines() {
        let trimmed = raw_line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(header) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = match header.trim() {
                "workspace.metadata.taxis.topology" => "root",
                "workspace.metadata.taxis.topology.layers" => "layers",
                "workspace.metadata.taxis.topology.allowed_deps" => "allowed_deps",
                _ => "",
            };
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let key = lhs.trim().trim_matches('"');
        let rhs = rhs.trim();
        match section {
            "root" if key == "layers" => {
                parse_inline_layer_map(rhs, &mut cfg.layers);
            }
            "layers" => {
                if let Ok(layer) = rhs.parse::<u8>() {
                    cfg.layers.insert(key.to_owned(), layer);
                }
            }
            "allowed_deps" => {
                cfg.allowed_deps
                    .insert(key.to_owned(), parse_string_list(rhs));
            }
            _ => {}
        }
    }
    cfg
}

fn parse_inline_layer_map(rhs: &str, out: &mut BTreeMap<String, u8>) {
    let inner = rhs.trim().trim_start_matches('{').trim_end_matches('}');
    for pair in inner.split(',') {
        let Some((lhs, val)) = pair.split_once('=') else {
            continue;
        };
        let name = lhs.trim().trim_matches('"');
        if let Ok(layer) = val.trim().parse::<u8>() {
            if !name.is_empty() {
                out.insert(name.to_owned(), layer);
            }
        }
    }
}

fn parse_string_list(rhs: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut rest = rhs;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        let quoted_value = &after[..end];
        if !quoted_value.is_empty() {
            values.push(quoted_value.to_owned());
        }
        rest = &after[end + 1..];
    }
    values
}

pub(super) fn extract_internal_deps(
    content: &str,
    workspace_crates: &BTreeSet<String>,
) -> Vec<String> {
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
        if workspace_crates.contains(dep_name) && !deps.iter().any(|existing| existing == dep_name)
        {
            push_owned_dep(&mut deps, dep_name);
        }
    }
    deps
}

pub(super) fn extract_escaping_path_deps(content: &str) -> Vec<(String, String)> {
    let mut escaping = Vec::new();
    let mut active_table_dep: Option<&str> = None;
    let mut in_deps_table = false;

    for raw_line in content.lines() {
        let trimmed = raw_line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(header) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let (is_deps, named_dep) = classify_dep_section(header.trim());
            in_deps_table = is_deps;
            active_table_dep = named_dep;
            continue;
        }
        if !in_deps_table {
            continue;
        }
        if let Some(table_dep) = active_table_dep {
            if let Some(path_val) = extract_assignment_quoted_value(trimmed, "path") {
                if is_escaping_kernel_path(path_val) {
                    push_escaping_dep(&mut escaping, table_dep, path_val);
                }
            }
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        if let Some(path_val) = extract_inline_path_value(rhs) {
            if is_escaping_kernel_path(path_val) {
                push_escaping_dep(&mut escaping, lhs.trim(), path_val);
            }
        }
    }
    escaping
}

const DEP_SECTION_PATTERNS: [(&str, &str, &str, &str); 3] = [
    (
        "dependencies",
        ".dependencies",
        "dependencies.",
        ".dependencies.",
    ),
    (
        "dev-dependencies",
        ".dev-dependencies",
        "dev-dependencies.",
        ".dev-dependencies.",
    ),
    (
        "build-dependencies",
        ".build-dependencies",
        "build-dependencies.",
        ".build-dependencies.",
    ),
];

fn classify_dep_section(header: &str) -> (bool, Option<&str>) {
    for &(exact, dot_suffix, prefix, nested_prefix) in &DEP_SECTION_PATTERNS {
        if header == exact || header.ends_with(dot_suffix) {
            return (true, None);
        }
        if let Some(rest) = header.strip_prefix(prefix) {
            return (true, Some(rest.trim_matches('"')));
        }
        if let Some((_, rest)) = header.split_once(nested_prefix) {
            return (true, Some(rest.trim_matches('"')));
        }
    }
    (false, None)
}

fn extract_assignment_quoted_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (lhs, rhs) = line.split_once('=')?;
    if lhs.trim() != key {
        return None;
    }
    extract_first_quoted(rhs.trim())
}

fn extract_inline_path_value(rhs: &str) -> Option<&str> {
    for (idx, _) in rhs.match_indices("path") {
        if idx > 0 {
            let prev = rhs.as_bytes()[idx - 1];
            if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-' {
                continue;
            }
        }
        let after_key = rhs[idx + 4..].trim_start();
        let Some(after_eq) = after_key.strip_prefix('=') else {
            continue;
        };
        if let Some(val) = extract_first_quoted(after_eq.trim_start()) {
            return Some(val);
        }
    }
    None
}

fn extract_first_quoted(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn is_escaping_kernel_path(path: &str) -> bool {
    let normalized = path.trim();
    if normalized.starts_with('/') || normalized.starts_with('\\') {
        return true;
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    normalized.contains("../..") || normalized.contains("..\\..")
}

fn push_escaping_dep(out: &mut Vec<(String, String)>, dep: &str, path: &str) {
    out.push((dep.to_owned(), path.to_owned()));
}

pub(super) fn detect_dependency_cycles(
    graph: &BTreeMap<String, Vec<String>>,
    violations: &mut Vec<String>,
) {
    let mut state = DfsCycleState {
        visiting: BTreeSet::new(),
        visited: BTreeSet::new(),
        trail: Vec::new(),
        graph,
        violations,
    };
    for node in graph.keys() {
        if !state.visited.contains(node.as_str()) {
            state.explore(node);
        }
    }
}

struct DfsCycleState<'a> {
    visiting: BTreeSet<&'a str>,
    visited: BTreeSet<&'a str>,
    trail: Vec<&'a str>,
    graph: &'a BTreeMap<String, Vec<String>>,
    violations: &'a mut Vec<String>,
}

impl<'a> DfsCycleState<'a> {
    fn explore(&mut self, node: &'a str) {
        self.visiting.insert(node);
        self.trail.push(node);
        if let Some(neighbors) = self.graph.get(node) {
            for next in neighbors {
                if self.visiting.contains(next.as_str()) {
                    push_cycle_violation(self.violations, &self.trail, next);
                } else if !self.visited.contains(next.as_str()) {
                    self.explore(next);
                }
            }
        }
        self.trail.pop();
        self.visiting.remove(node);
        self.visited.insert(node);
    }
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

#[cfg(test)]
mod tests {
    use super::extract_escaping_path_deps;

    #[test]
    fn escaping_path_dep_detector_allows_internal_crates_and_rejects_sibling_repos() {
        let manifest = r#"
[dependencies]
fg-core = { path = "../fg-core" }
local-sub = { path = "subcrate" }
ops-graph = { path = "../../../external-repo/crates/ops-graph" }
renamed-dep = { package = "filepath", path = "../../outside" }

[dev-dependencies.ops-math]
path = "C:\\vendor\\ops-math"
"#;
        let found = extract_escaping_path_deps(manifest);
        assert_eq!(
            found,
            vec![
                (
                    "ops-graph".to_string(),
                    "../../../external-repo/crates/ops-graph".to_string()
                ),
                ("renamed-dep".to_string(), "../../outside".to_string()),
                ("ops-math".to_string(), r"C:\\vendor\\ops-math".to_string()),
            ]
        );
    }
}
