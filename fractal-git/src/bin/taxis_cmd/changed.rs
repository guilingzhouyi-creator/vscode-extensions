//! Module: taxis_cmd::changed — Workspace Impact & Downstream Crate Analyzer
//! File Path: src/bin/taxis_cmd/changed.rs
//! Architecture Role: Computes changed files against working tree or base revision and resolves
//!   downstream Cargo workspace crates and npm packages via static dependency-graph closure.
//! Dependencies & Triggers: Dispatched by `taxis changed`.
//! Responsibilities: Enable exact incremental builds (`cargo test -p ...`) on `.taxis` repos without `.git`.
//! Exit Semantics & Design Rationale: Exits 0 cleanly on empty diff; rejects unknown format flags.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-PRF-001`: Zero transient heap allocation in hot loops

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use fractal_git::constants::cli::CliTag;
use serde::Serialize;

use super::changed_graph::{compute_affected_crates, discover_affected_npm_packages};
use super::common::{fail_fatal, find_arg_value, print_json, reject, CliContext};
use super::diff::{collect_comparisons, DiffRequest, DiffScope};
use super::repo_view::RepoView;
use super::status::collect_status_with_untracked;

#[derive(Debug, Clone)]
pub(super) struct WorkspaceCrate {
    pub(super) name: String,
    pub(super) rel_dir: String,
    pub(super) deps: Vec<String>,
}

#[derive(Serialize)]
struct ChangedReport<'a> {
    engine: &'static str,
    ok: bool,
    operation: &'static str,
    since: Option<&'a str>,
    changed_count: usize,
    changed_paths: &'a [String],
    directly_touched_crates: &'a [String],
    affected_crates: &'a [String],
    affected_packages: &'a [String],
}

/// Dispatches `taxis changed [--since <rev>] [--deps] [--format paths|crates|packages|json]`.
pub fn handle_changed(ctx: &CliContext) {
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(open_err) => fail_fatal(open_err),
    };
    let since_rev = find_arg_value(&ctx.args, &["--since", "--base"]);
    let include_deps = ctx.args.iter().any(|a| a == "--deps");
    let format = find_arg_value(&ctx.args, &["--format"]).unwrap_or("paths");
    if !matches!(format, "paths" | "crates" | "packages" | "json") {
        reject(
            CliTag::ERROR,
            format!("unknown changed --format '{format}'; use paths, crates, packages, or json"),
        );
    }

    let changed_paths = collect_changed_paths(&view, since_rev);
    let crates = discover_cargo_crates(view.work_root());
    let (direct_crates, affected_crates) =
        compute_affected_crates(&crates, &changed_paths, include_deps);
    let affected_packages = discover_affected_npm_packages(view.work_root(), &changed_paths);

    if ctx.json_mode || format == "json" {
        print_json(&ChangedReport {
            engine: "taxis",
            ok: true,
            operation: "changed",
            since: since_rev,
            changed_count: changed_paths.len(),
            changed_paths: &changed_paths,
            directly_touched_crates: &direct_crates,
            affected_crates: &affected_crates,
            affected_packages: &affected_packages,
        });
        return;
    }

    let lines: &[String] = match format {
        "crates" => &affected_crates,
        "packages" => &affected_packages,
        _ => &changed_paths,
    };
    for line in lines {
        println!("{line}");
    }
}

fn collect_changed_paths(view: &RepoView, since_rev: Option<&str>) -> Vec<String> {
    let paths: BTreeSet<String> = match since_rev {
        Some(rev) => {
            let req = DiffRequest {
                scope: DiffScope::CommitToWorktree,
                revisions: vec![rev.to_owned()],
                ..DiffRequest::default()
            };
            let comparisons = collect_comparisons(view, &req).unwrap_or_else(|err| {
                reject(CliTag::ERROR, format!("changed --since '{rev}': {err}"))
            });
            comparisons
                .into_iter()
                .map(|c| c.path().to_owned())
                .collect()
        }
        None => collect_status_with_untracked(view, true)
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.path)
            .collect(),
    };
    paths.into_iter().collect()
}

fn discover_cargo_crates(work_root: &Path) -> Vec<WorkspaceCrate> {
    let mut candidate_dirs: BTreeSet<String> = BTreeSet::new();
    if work_root.join("Cargo.toml").is_file() {
        candidate_dirs.insert(String::new());
    }
    collect_crate_dirs_under(work_root, "crates", &mut candidate_dirs);
    collect_root_toml_members(work_root, &mut candidate_dirs);

    candidate_dirs
        .into_iter()
        .filter_map(|rel| parse_cargo_crate(work_root, &rel))
        .collect()
}

fn collect_crate_dirs_under(work_root: &Path, sub: &str, out: &mut BTreeSet<String>) {
    let dir = work_root.join(sub);
    let Ok(rd) = fs::read_dir(&dir) else {
        return;
    };
    let names: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().join("Cargo.toml").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    out.extend(names.into_iter().map(|n| format!("{sub}/{n}")));
}

fn collect_root_toml_members(work_root: &Path, out: &mut BTreeSet<String>) {
    let Ok(text) = fs::read_to_string(work_root.join("Cargo.toml")) else {
        return;
    };
    let Ok(rd) = fs::read_dir(work_root) else {
        return;
    };
    let sub_toml_dirs: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir() && e.path().join("Cargo.toml").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| text.contains(name.as_str()))
        .collect();
    out.extend(sub_toml_dirs);
}

fn parse_cargo_crate(work_root: &Path, rel_dir: &str) -> Option<WorkspaceCrate> {
    let toml_path = if rel_dir.is_empty() {
        work_root.join("Cargo.toml")
    } else {
        work_root.join(rel_dir).join("Cargo.toml")
    };
    let content = fs::read_to_string(toml_path).ok()?;
    let name = extract_toml_package_name(&content)?;
    let deps = extract_toml_dep_names(&content);
    Some(WorkspaceCrate {
        name,
        rel_dir: rel_dir.to_owned(),
        deps,
    })
}

fn extract_toml_package_name(content: &str) -> Option<String> {
    let pkg_idx = content.find("[package]")?;
    let section = &content[pkg_idx..];
    section
        .lines()
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .find_map(|line| {
            let trimmed = line.trim();
            let rest = trimmed.strip_prefix("name")?.trim();
            let rhs = rest.strip_prefix('=')?.trim();
            Some(rhs.trim_matches(['"', '\'']).to_owned())
        })
}

fn extract_toml_dep_names(content: &str) -> Vec<String> {
    let mut in_deps = false;
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_deps = matches!(
                trimmed,
                "[dependencies]" | "[dev-dependencies]" | "[build-dependencies]"
            );
            continue;
        }
        if !in_deps || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((lhs, _)) = trimmed.split_once('=') {
            push_clean_ident(&mut out, lhs);
        }
    }
    out
}

fn push_clean_ident(out: &mut Vec<String>, raw: &str) {
    let clean = raw.trim().trim_matches(['"', '\'']);
    if !clean.is_empty() {
        out.push(clean.to_owned());
    }
}
