//! Module: fg-gate — Cross-Language Import Graph & Tarjan Cycle Expert
//! File Path: crates/fg-gate/src/audit_engine/oxc_ts_experts/cycles.rs
//! Architecture Role: Resolves relative/crate/package import paths across TS/JS, Rust, Python,
//!   and Go snapshot files and runs native Tarjan SCC analysis to emit `import-cycle` findings.
//! Dependencies & Triggers: Self-contained within `fg-gate` (`fg_core::error` only).
//! Responsibilities: Group internal imports cleanly and detect circular dependency SCCs.
//! Exit Semantics & Design Rationale: Operates strictly over immutable snapshot maps in memory.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use fg_core::error::FractalResult;
use fg_core::{FastFxBuildHasher, FastFxMap};

use super::cycles_resolve::{resolve_go_import, resolve_python_import, resolve_rust_import};
use crate::audit_engine::rule_registry::{
    build_registered_finding, AuditFinding, AuditSeverity, FileAuditOutcome, SourceLanguage,
};

struct GraphIndex<'a> {
    nodes: Vec<&'a str>,
    node_ids: FastFxMap<&'a str, usize>,
}

struct CsrGraph {
    offsets: Vec<usize>,
    edges: Vec<usize>,
}

impl CsrGraph {
    fn from_raw_edges(node_count: usize, mut raw_edges: Vec<(usize, usize)>) -> Self {
        raw_edges.sort_unstable();
        raw_edges.dedup();

        let mut offsets = vec![0usize; node_count + 1];
        for &(src, _) in &raw_edges {
            offsets[src + 1] += 1;
        }
        for idx in 0..node_count {
            offsets[idx + 1] += offsets[idx];
        }
        let edges = raw_edges.into_iter().map(|(_, dst)| dst).collect();
        Self { offsets, edges }
    }

    #[inline]
    fn node_count(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[inline]
    fn neighbors(&self, v: usize) -> &[usize] {
        &self.edges[self.offsets[v]..self.offsets[v + 1]]
    }
}

impl<'a> GraphIndex<'a> {
    fn from_imports(file_imports: &[(&'a str, &[String])]) -> Self {
        let mut node_set = BTreeSet::new();
        for &(path, _) in file_imports {
            node_set.insert(path);
        }
        let nodes: Vec<&'a str> = node_set.into_iter().collect();
        let mut node_ids: FastFxMap<&'a str, usize> =
            FastFxMap::with_capacity_and_hasher(nodes.len(), FastFxBuildHasher::default());
        for (id, &path) in nodes.iter().enumerate() {
            node_ids.insert(path, id);
        }
        Self { nodes, node_ids }
    }

    fn collect_edges_for_source(
        &self,
        source_file: &str,
        imports: &[String],
        legacy_known: &mut Option<HashSet<&'a str>>,
        raw_edges: &mut Vec<(usize, usize)>,
    ) {
        let Some(&src_id) = self.node_ids.get(source_file) else {
            return;
        };
        let mut scratch = String::with_capacity(128);
        for specifier in imports {
            let Some(target_file) = self.resolve_cross_language_import(
                source_file,
                specifier,
                legacy_known,
                &mut scratch,
            ) else {
                continue;
            };
            if let Some(&dst_id) = self.node_ids.get(target_file) {
                raw_edges.push((src_id, dst_id));
            }
        }
    }

    fn resolve_cross_language_import(
        &self,
        from_file: &str,
        specifier: &str,
        legacy_known: &mut Option<HashSet<&'a str>>,
        scratch: &mut String,
    ) -> Option<&'a str> {
        let lang = SourceLanguage::detect(from_file);
        match lang {
            SourceLanguage::TypeScript => {
                resolve_relative_ts_import(from_file, specifier, &self.node_ids, scratch)
            }
            SourceLanguage::Rust | SourceLanguage::Python | SourceLanguage::Go => {
                let known =
                    legacy_known.get_or_insert_with(|| self.nodes.iter().copied().collect());
                match lang {
                    SourceLanguage::Rust => resolve_rust_import(from_file, specifier, known),
                    SourceLanguage::Python => resolve_python_import(from_file, specifier, known),
                    SourceLanguage::Go => resolve_go_import(from_file, specifier, known),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

struct TarjanRunner {
    indices: Vec<Option<usize>>,
    lowlink: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    next_index: usize,
    cycles: Vec<Vec<usize>>,
}

impl TarjanRunner {
    fn with_node_count(node_count: usize) -> Self {
        Self {
            indices: vec![None; node_count],
            lowlink: vec![0; node_count],
            on_stack: vec![false; node_count],
            stack: Vec::with_capacity(node_count),
            next_index: 0,
            cycles: Vec::new(),
        }
    }

    fn find_cycles(mut self, graph: &CsrGraph) -> Vec<Vec<usize>> {
        for v in 0..graph.node_count() {
            if self.indices[v].is_none() {
                self.strong_connect(v, graph);
            }
        }
        self.cycles
    }

    fn strong_connect(&mut self, v: usize, graph: &CsrGraph) {
        let current = self.next_index;
        self.indices[v] = Some(current);
        self.lowlink[v] = current;
        self.next_index += 1;
        self.stack.push(v);
        self.on_stack[v] = true;

        for &w in graph.neighbors(v) {
            if self.indices[w].is_none() {
                self.strong_connect(w, graph);
                self.lowlink[v] = self.lowlink[v].min(self.lowlink[w]);
            } else if self.on_stack[w] {
                if let Some(w_idx) = self.indices[w] {
                    self.lowlink[v] = self.lowlink[v].min(w_idx);
                }
            }
        }

        if self.lowlink[v] == current {
            self.pop_component(v, graph);
        }
    }

    fn pop_component(&mut self, root: usize, graph: &CsrGraph) {
        let mut component = Vec::new();
        while let Some(w) = self.stack.pop() {
            self.on_stack[w] = false;
            component.push(w);
            if w == root {
                break;
            }
        }
        let is_cycle = component.len() > 1 || graph.neighbors(root).binary_search(&root).is_ok();
        if is_cycle {
            component.reverse();
            self.cycles.push(component);
        }
    }
}

/// Evaluates cross-file TypeScript/JS circular imports using native Tarjan SCC analysis.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if rule closure fails.
pub fn analyze_ts_dependency_cycles(
    file_imports: &[(&str, &[String])],
) -> FractalResult<Vec<AuditFinding>> {
    let index = GraphIndex::from_imports(file_imports);
    if index.nodes.is_empty() {
        return Ok(Vec::new());
    }

    let mut raw_edges = Vec::with_capacity(file_imports.len());
    let mut legacy_known = None;
    for &(source_file, imports) in file_imports {
        index.collect_edges_for_source(source_file, imports, &mut legacy_known, &mut raw_edges);
    }
    let graph = CsrGraph::from_raw_edges(index.nodes.len(), raw_edges);

    let cycles = TarjanRunner::with_node_count(index.nodes.len()).find_cycles(&graph);
    if cycles.is_empty() {
        return Ok(Vec::new());
    }

    let mut findings = Vec::with_capacity(cycles.len());
    for cycle in &cycles {
        append_cycle_finding(cycle, &index.nodes, &mut findings)?;
    }
    Ok(findings)
}

fn append_cycle_finding(
    cycle: &[usize],
    nodes: &[&str],
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    let Some(&root_idx) = cycle.first() else {
        return Ok(());
    };
    let mut chain = String::new();
    for (pos, &node_idx) in cycle.iter().enumerate() {
        if pos > 0 {
            chain.push_str(" -> ");
        }
        chain.push_str(nodes[node_idx]);
    }
    findings.push(build_registered_finding(
        "import-cycle",
        "dependency-graph",
        AuditSeverity::Warning,
        nodes[root_idx],
        1,
        format!("Circular module dependency cycle detected: {chain}"),
    )?);
    Ok(())
}

fn resolve_relative_ts_import<'a>(
    from_file: &str,
    specifier: &str,
    node_ids: &FastFxMap<&'a str, usize>,
    scratch: &mut String,
) -> Option<&'a str> {
    if !specifier.starts_with('.') {
        return None;
    }
    let parent_dir = from_file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut parts: Vec<&str> = Vec::with_capacity(8);
    if !parent_dir.is_empty() {
        parts.extend(parent_dir.split('/'));
    }
    for segment in specifier.split('/') {
        if segment == ".." {
            parts.pop();
        } else if segment != "." && !segment.is_empty() {
            parts.push(segment);
        }
    }
    scratch.clear();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            scratch.push('/');
        }
        scratch.push_str(part);
    }
    let base_len = scratch.len();
    if let Some((&hit, _)) = node_ids.get_key_value(scratch.as_str()) {
        return Some(hit);
    }
    const SUFFIXES: [&str; 12] = [
        ".ts",
        ".tsx",
        ".mts",
        ".cts",
        ".js",
        ".jsx",
        ".mjs",
        ".cjs",
        "/index.ts",
        "/index.tsx",
        "/index.js",
        "/index.jsx",
    ];
    for suffix in SUFFIXES {
        scratch.truncate(base_len);
        scratch.push_str(suffix);
        if let Some((&hit, _)) = node_ids.get_key_value(scratch.as_str()) {
            return Some(hit);
        }
    }
    scratch.truncate(base_len);
    let stem_len = scratch
        .strip_suffix(".js")
        .or_else(|| scratch.strip_suffix(".mjs"))
        .or_else(|| scratch.strip_suffix(".cjs"))
        .map(str::len)?;
    const ESM_SUFFIXES: [&str; 4] = [".ts", ".tsx", ".mts", ".cts"];
    for suffix in ESM_SUFFIXES {
        scratch.truncate(stem_len);
        scratch.push_str(suffix);
        if let Some((&hit, _)) = node_ids.get_key_value(scratch.as_str()) {
            return Some(hit);
        }
    }
    None
}

/// Builds a deterministic per-file import map entry slice for cross-language cycle checking.
#[must_use]
pub fn group_ts_imports(outcomes: &[FileAuditOutcome]) -> BTreeMap<&str, &[String]> {
    let mut map = BTreeMap::new();
    for entry in outcomes {
        if matches!(
            entry.language,
            SourceLanguage::TypeScript
                | SourceLanguage::Rust
                | SourceLanguage::Python
                | SourceLanguage::Go
        ) {
            map.insert(entry.file.as_str(), entry.internal_imports.as_slice());
        }
    }
    map
}

/// Alias for [`group_ts_imports`] covering all supported cross-file import languages.
#[must_use]
pub fn group_cross_language_imports(outcomes: &[FileAuditOutcome]) -> BTreeMap<&str, &[String]> {
    group_ts_imports(outcomes)
}

/// Alias for [`analyze_ts_dependency_cycles`] covering TS/JS, Rust, Python, and Go cycles.
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if rule closure fails.
pub fn analyze_dependency_cycles(
    file_imports: &[(&str, &[String])],
) -> FractalResult<Vec<AuditFinding>> {
    analyze_ts_dependency_cycles(file_imports)
}

/// Scans TS/JS source text for tautological assertion padding (`GOV-GAM-001`).
///
/// # Errors
///
/// Propagates [`fg_core::error::FractalError::PolicyViolation`] if rule closure fails.
pub fn scan_ts_tautological_calls(
    rel_path: &str,
    source: &str,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    for (line_num, raw_line) in (1usize..).zip(source.split('\n')) {
        let trimmed = raw_line.trim();
        if trimmed.contains("expect(true).toBe(true)")
            || trimmed.contains("expect(1).toBe(1)")
            || trimmed.contains("assert(true)")
        {
            push_tautology_finding(rel_path, line_num, findings)?;
        }
    }
    Ok(())
}

fn push_tautology_finding(
    rel_path: &str,
    line_num: usize,
    findings: &mut Vec<AuditFinding>,
) -> FractalResult<()> {
    findings.push(build_registered_finding(
        "GOV-GAM-001",
        "governance",
        AuditSeverity::Warning,
        rel_path,
        line_num,
        String::from("Tautological assertion padding detected"),
    )?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csr_dedups_parallel_imports_and_detects_scc_cycles() {
        let a_imports = vec!["./b".to_string(), "./b.ts".to_string(), "./c".to_string()];
        let b_imports = vec!["./a".to_string(), "./a.ts".to_string()];
        let c_imports = Vec::new();
        let findings = analyze_ts_dependency_cycles(&[
            ("src/a.ts", &a_imports),
            ("src/b.ts", &b_imports),
            ("src/c.ts", &c_imports),
        ])
        .expect("cycle analysis");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "import-cycle");
        assert!(findings[0].message.contains("src/a.ts"));
        assert!(findings[0].message.contains("src/b.ts"));
    }
}
