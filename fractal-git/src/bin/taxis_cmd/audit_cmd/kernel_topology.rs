//! Module: taxis_cmd::audit_cmd::kernel_topology — Pure-Rust Workspace DAG Topology Validator
//! File Path: src/bin/taxis_cmd/audit_cmd/kernel_topology.rs
//! Architecture Role: Enforces strict unidirectional L1 -> L2 -> L3 architectural layering and
//!   acyclic internal crate dependencies across all workspace subsystems (`FGT-DEP-001`) directly
//!   inside the pure-Rust Taxis binary.
//!
//! Domain Governance Rules: FGT-DEP-001, FGT-PRF-001.

#[path = "topology_parse.rs"]
mod topology_parse;

use std::collections::BTreeMap;
use std::path::Path;

use self::topology_parse::{
    detect_dependency_cycles, extract_escaping_path_deps, extract_internal_deps,
    extract_workspace_members,
};

/// Report produced by the pure-Rust workspace DAG topology audit.
#[derive(Debug, Clone)]
pub(super) struct TopologyAuditReport {
    /// True when zero layering or cycle violations exist.
    pub(super) passed: bool,
    /// Number of workspace member crates inspected.
    pub(super) crates_checked: usize,
    /// Detailed violation messages (`FGT-DEP-001`).
    pub(super) violations: Vec<String>,
}

const CRATE_LAYERS: &[(&str, u8)] = &[
    ("fg-core", 1),
    ("fg-object", 1),
    ("fg-index", 1),
    ("fg-algorithms", 1),
    ("fg-pools", 2),
    ("fg-native", 2),
    ("fg-storage", 2),
    ("fg-topology", 3),
    ("fg-gate", 3),
    ("fg-transport", 3),
];

const ALLOWED_INTERNAL_DEPS: &[(&str, &[&str])] = &[
    ("fg-core", &[]),
    ("fg-object", &["fg-core"]),
    ("fg-index", &["fg-core", "fg-object"]),
    ("fg-algorithms", &["fg-core", "fg-object"]),
    ("fg-pools", &["fg-core", "fg-object"]),
    ("fg-native", &["fg-core"]),
    (
        "fg-storage",
        &[
            "fg-core",
            "fg-object",
            "fg-index",
            "fg-algorithms",
            "fg-pools",
            "fg-native",
        ],
    ),
    ("fg-topology", &["fg-core", "fg-native"]),
    ("fg-gate", &["fg-core", "fg-object", "fg-topology"]),
    ("fg-transport", &["fg-core", "fg-object", "fg-topology"]),
];

/// Validates workspace member crates' internal dependency DAG against layer boundaries.
pub(super) fn audit_crate_topology(project_root: &Path) -> TopologyAuditReport {
    let mut violations = Vec::new();
    let root_manifest_path = project_root.join("Cargo.toml");
    let Ok(root_manifest) = std::fs::read_to_string(&root_manifest_path) else {
        violations.push(format!(
            "FGT-DEP-001: Root Cargo.toml unreadable at {}",
            root_manifest_path.display()
        ));
        return TopologyAuditReport {
            passed: false,
            crates_checked: 0,
            violations,
        };
    };

    let members = extract_workspace_members(&root_manifest);
    if members.is_empty() {
        violations.push(
            "FGT-DEP-001: Workspace manifest declares no members; topology cannot be verified"
                .to_owned(),
        );
        return TopologyAuditReport {
            passed: false,
            crates_checked: 0,
            violations,
        };
    }

    let crates_dir = project_root.join("crates");
    let mut graph: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for crate_name in &members {
        let manifest_path = crates_dir.join(crate_name).join("Cargo.toml");
        let Ok(content) = std::fs::read_to_string(&manifest_path) else {
            push_missing_manifest(&mut violations, crate_name);
            continue;
        };
        let deps = extract_internal_deps(&content);
        validate_crate_deps(crate_name, &deps, &mut violations);
        for (dep_name, dep_path) in &extract_escaping_path_deps(&content) {
            push_escaping_path_dep(&mut violations, crate_name, (dep_name, dep_path));
        }
        graph.insert(crate_name.clone(), deps);
    }

    detect_dependency_cycles(&graph, &mut violations);

    TopologyAuditReport {
        passed: violations.is_empty(),
        crates_checked: members.len(),
        violations,
    }
}

fn layer_of(crate_name: &str) -> Option<u8> {
    CRATE_LAYERS
        .iter()
        .find(|(name, _)| *name == crate_name)
        .map(|(_, layer)| *layer)
}

fn allowed_deps_of(crate_name: &str) -> Option<&'static [&'static str]> {
    ALLOWED_INTERNAL_DEPS
        .iter()
        .find(|(name, _)| *name == crate_name)
        .map(|(_, allowed)| *allowed)
}

fn validate_crate_deps(crate_name: &str, deps: &[String], violations: &mut Vec<String>) {
    let (Some(current_layer), Some(allowed)) = (layer_of(crate_name), allowed_deps_of(crate_name))
    else {
        push_unregistered_crate(violations, crate_name);
        return;
    };

    for dep in deps {
        let Some(dep_layer) = layer_of(dep) else {
            push_unknown_dep(violations, crate_name, dep);
            continue;
        };
        if dep_layer > current_layer {
            push_reverse_layer(
                violations,
                LayerEdge {
                    crate_name,
                    current_layer,
                    dep,
                    dep_layer,
                },
            );
            continue;
        }
        if !allowed.contains(&dep.as_str()) {
            push_forbidden_dep(violations, (crate_name, dep), allowed);
        }
    }
}

#[cold]
fn push_missing_manifest(violations: &mut Vec<String>, crate_name: &str) {
    violations.push(format!(
        "FGT-DEP-001: Missing manifest for registered subsystem at crates/{crate_name}/Cargo.toml"
    ));
}

#[cold]
fn push_unregistered_crate(violations: &mut Vec<String>, crate_name: &str) {
    violations.push(format!(
        "FGT-DEP-001: Unregistered kernel subsystem '{crate_name}' not mapped in architecture layer matrix"
    ));
}

#[cold]
fn push_unknown_dep(violations: &mut Vec<String>, crate_name: &str, dep: &str) {
    violations.push(format!(
        "FGT-DEP-001: Crate '{crate_name}' depends on unknown internal crate '{dep}'"
    ));
}

struct LayerEdge<'a> {
    crate_name: &'a str,
    current_layer: u8,
    dep: &'a str,
    dep_layer: u8,
}

#[cold]
fn push_reverse_layer(violations: &mut Vec<String>, edge: LayerEdge<'_>) {
    let LayerEdge {
        crate_name,
        current_layer,
        dep,
        dep_layer,
    } = edge;
    violations.push(format!(
        "FGT-DEP-001: Reverse layer dependency detected: '{crate_name}' (Layer {current_layer}) depends on '{dep}' (Layer {dep_layer})"
    ));
}

#[cold]
fn push_forbidden_dep(violations: &mut Vec<String>, pair: (&str, &str), allowed: &[&str]) {
    let (crate_name, dep) = pair;
    violations.push(format!(
        "FGT-DEP-001: Crate '{crate_name}' violates dependency boundary: '{dep}' is not in allowed whitelist [{}]",
        allowed.join(", ")
    ));
}

#[cold]
fn push_escaping_path_dep(violations: &mut Vec<String>, crate_name: &str, dep_info: (&str, &str)) {
    let (dep_name, dep_path) = dep_info;
    violations.push(format!(
        "FGT-DEP-001: Kernel crate '{crate_name}' must be self-contained; escaping path dependency '{dep_name}' -> '{dep_path}'"
    ));
}
