//! Module: taxis_cmd::topology_cmd — Recursive Multi-Repo & Subproject State Tree Inspector
//! File Path: src/bin/taxis_cmd/topology_cmd.rs
//! Architecture Role: Walks workspace subtrees read-only to discover nested `.taxis`, `.git`,
//!   and standalone project marker roots, reporting unified branch/dirty/lease topology.
//! Dependencies & Triggers: Dispatched by `taxis topology tree`.
//! Responsibilities: Combine `DiskProjectStore` project sniffing and `SubmoduleController`
//!   repository discovery without cross-repo write locks or network dependencies.
//! Exit Semantics & Design Rationale: Exits 0 cleanly; bounds depth and skips noisy build directories.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation in hot loops

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fg_topology::{DiskBlackboardStore, DiskRefStore, HeadState, SubmoduleController};
use fractal_git::constants::cli::CliTag;
use serde::Serialize;

use super::common::{fail_fatal, find_arg_value, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::status::collect_status_with_untracked;

const SKIP_WALK_DIRS: &[&str] = &[
    ".git",
    ".taxis",
    "target",
    "node_modules",
    ".venv",
    "dist",
    "build",
    "__pycache__",
];

const PROJECT_MARKERS: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "project.godot",
    "pyproject.toml",
    "CMakeLists.txt",
];

#[derive(Debug, Clone, Serialize)]
struct RepoTopologyNode {
    path: String,
    depth: usize,
    engine: &'static str,
    branch: String,
    active_leases: usize,
    dirty_files: usize,
    has_gitmodules: bool,
}

fn current_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Dispatches `taxis topology <tree|status> [--root <path>] [--depth <n>] [--dirty-only] [--json]`.
pub fn handle_topology(ctx: &CliContext) {
    let subcmd = ctx
        .args
        .first()
        .filter(|a| !a.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("tree");
    if !matches!(subcmd, "tree" | "status") {
        reject(
            CliTag::ERROR,
            format!("unknown topology subcommand '{subcmd}'; supported: tree, status"),
        );
    }

    let root_path = find_arg_value(&ctx.args, &["--root"])
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| fail_fatal("cannot determine root directory for topology tree"));
    if !root_path.is_dir() {
        fail_fatal(format!(
            "topology root '{}' is not a directory",
            root_path.display()
        ));
    }
    let max_depth = find_arg_value(&ctx.args, &["--depth"])
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(4)
        .clamp(0, 8);
    let dirty_only = ctx.args.iter().any(|a| a == "--dirty-only");

    let mut visited_canon = BTreeSet::new();
    let mut nodes = Vec::new();
    walk_topology(
        &root_path,
        &root_path,
        0,
        max_depth,
        &mut visited_canon,
        &mut nodes,
    );

    if dirty_only {
        nodes.retain(|n| n.dirty_files > 0 || n.active_leases > 0);
    }

    let taxis_count = nodes.iter().filter(|n| n.engine == "taxis").count();
    let git_count = nodes.iter().filter(|n| n.engine == "git").count();

    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "topology_tree",
            "root": root_path.display().to_string(),
            "max_depth": max_depth,
            "total_nodes": nodes.len(),
            "taxis_repos": taxis_count,
            "git_repos": git_count,
            "nodes": nodes,
        }));
        return;
    }

    println!(
        "Topology tree root={} (total={}, taxis={}, git={})",
        root_path.display(),
        nodes.len(),
        taxis_count,
        git_count
    );
    for node in &nodes {
        let indent = "  ".repeat(node.depth);
        println!(
            "{indent}- [{}] {} branch={} dirty={} leases={}",
            node.engine, node.path, node.branch, node.dirty_files, node.active_leases
        );
    }
}

fn walk_topology(
    root_anchor: &Path,
    current: &Path,
    depth: usize,
    max_depth: usize,
    visited: &mut BTreeSet<PathBuf>,
    out: &mut Vec<RepoTopologyNode>,
) {
    let Ok(canon) = current.canonicalize() else {
        return;
    };
    if !visited.insert(canon) {
        return;
    }
    if let Some(node) = inspect_directory_node(root_anchor, current, depth) {
        out.push(node);
    }
    if depth >= max_depth {
        return;
    }
    let Ok(rd) = fs::read_dir(current) else {
        return;
    };
    let mut child_dirs: Vec<PathBuf> = rd
        .flatten()
        .filter(|entry| should_descend(&entry.path(), &entry.file_name()))
        .map(|entry| entry.path())
        .collect();
    child_dirs.sort();
    for child in child_dirs {
        walk_topology(root_anchor, &child, depth + 1, max_depth, visited, out);
    }
}

fn should_descend(path: &Path, name: &std::ffi::OsStr) -> bool {
    let Some(name_str) = name.to_str() else {
        return false;
    };
    if SKIP_WALK_DIRS.contains(&name_str) || name_str.starts_with('.') {
        return false;
    }
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir())
}

fn inspect_directory_node(
    root_anchor: &Path,
    dir: &Path,
    depth: usize,
) -> Option<RepoTopologyNode> {
    let rel = dir
        .strip_prefix(root_anchor)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ".".to_owned());

    let repo_dir = SubmoduleController::resolve_submodule_git_dir(dir);
    let has_gitmodules = dir.join(".gitmodules").is_file();

    if let Some(rdir) = repo_dir {
        let engine = if rdir.file_name().is_some_and(|n| n == ".taxis") {
            "taxis"
        } else {
            "git"
        };
        let branch = read_branch_label(&rdir);
        let active_leases = count_active_leases(&rdir);
        let dirty_files = count_dirty_files(&rdir);
        return Some(RepoTopologyNode {
            path: rel,
            depth,
            engine,
            branch,
            active_leases,
            dirty_files,
            has_gitmodules,
        });
    }

    let has_marker = PROJECT_MARKERS.iter().any(|m| dir.join(m).is_file());
    has_marker.then_some(RepoTopologyNode {
        path: rel,
        depth,
        engine: "project",
        branch: "-".to_owned(),
        active_leases: 0,
        dirty_files: 0,
        has_gitmodules,
    })
}

fn read_branch_label(repo_dir: &Path) -> String {
    match DiskRefStore::new(repo_dir).head() {
        Ok(HeadState::Symbolic { name, .. }) => name,
        Ok(HeadState::Detached(oid)) => oid.to_hex()[..8].to_owned(),
        _ => "unborn".to_owned(),
    }
}

fn count_active_leases(repo_dir: &Path) -> usize {
    let now_ms = current_now_ms();
    DiskBlackboardStore::new(repo_dir)
        .load_all()
        .unwrap_or_default()
        .iter()
        .map(|b| {
            b.active_leases
                .iter()
                .filter(|l| !l.is_expired(now_ms))
                .count()
        })
        .sum()
}

fn count_dirty_files(repo_dir: &Path) -> usize {
    let ctx = CliContext {
        git_dir: repo_dir.to_path_buf(),
        json_mode: false,
        args: Vec::new(),
    };
    RepoView::open(&ctx)
        .ok()
        .and_then(|v| collect_status_with_untracked(&v, true).ok())
        .map_or(0, |entries| entries.len())
}
