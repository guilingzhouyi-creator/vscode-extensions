//! Module: taxis_cmd::changed_graph — Workspace Dependency Graph & NPM Impact Closure
//! File Path: src/bin/taxis_cmd/changed_graph.rs
//! Architecture Role: Computes transitive downstream Cargo crate closures and affected npm
//!   packages for `taxis changed` without duplicating workspace manifest scanning.
//! Dependencies & Triggers: Invoked exclusively by `super::changed`.
//! Responsibilities: Reverse dependency BFS over `WorkspaceCrate` descriptors and package detection.
//! Exit Semantics & Design Rationale: Pure impact computation helper keeping `changed.rs` under ELOC budget.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation in hot loops

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

use super::changed::WorkspaceCrate;

pub(super) fn compute_affected_crates(
    crates: &[WorkspaceCrate],
    changed_paths: &[String],
    include_deps: bool,
) -> (Vec<String>, Vec<String>) {
    let direct: BTreeSet<String> = crates
        .iter()
        .filter(|c| crate_owns_any_path(c, changed_paths))
        .map(|c| c.name.clone())
        .collect();
    if !include_deps {
        let list: Vec<String> = direct.into_iter().collect();
        return (list.clone(), list);
    }

    let known_names: BTreeSet<&str> = crates.iter().map(|c| c.name.as_str()).collect();
    let mut rev_edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for krate in crates {
        for dep in &krate.deps {
            if known_names.contains(dep.as_str()) {
                rev_edges
                    .entry(dep.as_str())
                    .or_default()
                    .push(krate.name.as_str());
            }
        }
    }

    let mut visited: BTreeSet<String> = direct.clone();
    let mut queue: VecDeque<String> = direct.iter().cloned().collect();
    while let Some(cur) = queue.pop_front() {
        if let Some(dependents) = rev_edges.get(cur.as_str()) {
            enqueue_unvisited(&mut visited, &mut queue, dependents);
        }
    }
    (direct.into_iter().collect(), visited.into_iter().collect())
}

fn enqueue_unvisited(visited: &mut BTreeSet<String>, queue: &mut VecDeque<String>, items: &[&str]) {
    let newly: Vec<String> = items
        .iter()
        .filter(|n| !visited.contains(**n))
        .map(|n| (*n).to_owned())
        .collect();
    for item in newly {
        visited.insert(item.clone());
        queue.push_back(item);
    }
}

fn crate_owns_any_path(krate: &WorkspaceCrate, changed_paths: &[String]) -> bool {
    if krate.rel_dir.is_empty() {
        return changed_paths
            .iter()
            .any(|p| p.starts_with("src/") || p == "Cargo.toml");
    }
    let prefix = format!("{}/", krate.rel_dir.trim_end_matches('/'));
    changed_paths.iter().any(|p| {
        p == &krate.rel_dir
            || p.starts_with(&prefix)
            || (p.ends_with('/') && prefix.starts_with(p.as_str()))
    })
}

pub(super) fn discover_affected_npm_packages(
    work_root: &Path,
    changed_paths: &[String],
) -> Vec<String> {
    let mut touched = BTreeSet::new();
    let Ok(rd) = fs::read_dir(work_root) else {
        return Vec::new();
    };
    let pkg_dirs: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir() && e.path().join("package.json").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let mut prefix = String::with_capacity(32);
    for dir_name in pkg_dirs {
        prefix.clear();
        prefix.push_str(&dir_name);
        prefix.push('/');
        if changed_paths.iter().any(|p| p.starts_with(&prefix)) {
            if let Some(pkg_name) =
                read_npm_pkg_name(&work_root.join(&dir_name).join("package.json"))
            {
                touched.insert(pkg_name);
            }
        }
    }
    touched.into_iter().collect()
}

fn read_npm_pkg_name(pkg_json: &Path) -> Option<String> {
    let bytes = fs::read(pkg_json).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    val.get("name")?.as_str().map(str::to_owned)
}
