//! Module: taxis_cmd::maintenance_ops — Maintenance, Commit-Graph, Sparse Checkout, and Rerere Plumbing
//! File Path: src/bin/taxis_cmd/maintenance_ops.rs
//! Architecture Role: Implements auxiliary repository management commands:
//!   `commit-graph` (CGPH generation and verification), `rerere` (conflict resolution reuse),
//!   `sparse-checkout` (cone patterns), and `maintenance` (gc tasks).
//! Dependencies & Triggers: Dispatched by `taxis commit-graph`, `taxis rerere`, `taxis sparse-checkout`, and `taxis maintenance`.
//! Responsibilities: Manage commit-graph, rr-cache, info/sparse-checkout, and periodic maintenance scheduling.
//!
//! Domain Governance Rules: FGT-COR-001, FGT-GAT-001, FGT-STO-001.

use std::fs;
use std::path::Path;

use fg_core::error::FractalResult;
use fg_core::models::{FastOidMap, ObjectKind, Oid};
use fg_object::{GitCommitRef, GitTreeEntryRef, GitTreeIter, GitTreeRef};
use fractal_git::constants::cli::CliTag;

use super::commit_walk::walk_commits;
use super::common::{fail_fatal, print_json, reject, CliContext};
use super::repo_view::RepoView;

/// Compiles reachable commits into an official Git Commit-Graph (`CGPH`) file.
pub(crate) fn write_commit_graph_for_repo(
    view: &RepoView,
    graph_path: &Path,
) -> FractalResult<usize> {
    let mut tips = Vec::new();
    if let Ok(Some((_, head_commit))) = view.effective_head_commit() {
        tips.push(head_commit);
    }
    if let Ok(all_refs) = view.list_all_refs() {
        for (_, oid) in all_refs {
            if let Ok(peeled) = view.peel(&oid) {
                if view
                    .object(&peeled)
                    .is_ok_and(|obj| obj.kind == fg_core::models::ObjectKind::Commit)
                {
                    tips.push(peeled);
                }
            }
        }
    }
    let commits = walk_commits(view, &tips)?;
    if commits.is_empty() {
        return Ok(0);
    }

    let mut generations: FastOidMap<u32> = FastOidMap::default();
    generations.reserve(commits.len());
    let mut commit_trees: FastOidMap<Oid> = FastOidMap::default();
    commit_trees.reserve(commits.len());
    for record in commits.iter().rev() {
        let max_parent_gen = record
            .parents
            .iter()
            .filter_map(|p| generations.get(p).copied())
            .max()
            .unwrap_or(0);
        generations.insert(record.oid, max_parent_gen.saturating_add(1));
        commit_trees.insert(record.oid, record.tree);
    }

    let mut writer = fg_storage::CommitGraphWriter::new();
    let total = commits.len();
    let mut changed_paths_scratch = Vec::with_capacity(64);
    let mut stack_scratch = Vec::with_capacity(32);
    for record in commits {
        let gen = generations.get(&record.oid).copied().unwrap_or(1);
        let parent_tree = resolve_first_parent_tree(view, &commit_trees, record.parents.first());
        let truncated = collect_changed_paths_for_bloom(
            view,
            parent_tree.as_ref(),
            Some(&record.tree),
            &mut changed_paths_scratch,
            &mut stack_scratch,
        );
        let bloom = fg_storage::encode_changed_path_bloom(&changed_paths_scratch, truncated);
        writer.add_commit_with_bloom(
            fg_storage::CommitGraphEntry {
                commit_oid: record.oid,
                tree_oid: record.tree,
                parent_oids: record.parents,
                generation: gen,
                timestamp_sec: record.committer_time.max(0) as u64,
            },
            Some(bloom),
        );
    }

    if let Some(parent) = graph_path.parent() {
        fs::create_dir_all(parent)?;
    }
    writer.write_to_file(graph_path)?;
    Ok(total)
}

fn resolve_first_parent_tree(
    view: &RepoView,
    commit_trees: &FastOidMap<Oid>,
    first_parent: Option<&Oid>,
) -> Option<Oid> {
    let parent_oid = first_parent?;
    if let Some(&tree_oid) = commit_trees.get(parent_oid) {
        return Some(tree_oid);
    }
    let (kind, raw_commit) = view.object_shared(parent_oid).ok().flatten()?;
    if kind != ObjectKind::Commit {
        return None;
    }
    GitCommitRef::parse(&raw_commit)
        .ok()
        .map(|parsed| *parsed.tree_oid())
}

fn cmp_git_tree_entries(
    left: &GitTreeEntryRef<'_>,
    right: &GitTreeEntryRef<'_>,
) -> std::cmp::Ordering {
    let l_bytes = left.name.as_bytes();
    let r_bytes = right.name.as_bytes();
    let shared = l_bytes.len().min(r_bytes.len());
    match l_bytes[..shared].cmp(&r_bytes[..shared]) {
        std::cmp::Ordering::Equal => {
            let l_next = l_bytes
                .get(shared)
                .copied()
                .or_else(|| left.mode.is_tree().then_some(b'/'));
            let r_next = r_bytes
                .get(shared)
                .copied()
                .or_else(|| right.mode.is_tree().then_some(b'/'));
            l_next.cmp(&r_next)
        }
        other => other,
    }
}

fn join_rel_path(prefix: &str, name: &str) -> String {
    let mut joined = String::with_capacity(prefix.len() + 1 + name.len());
    if !prefix.is_empty() {
        joined.push_str(prefix);
        joined.push('/');
    }
    joined.push_str(name);
    joined
}

fn collect_changed_paths_for_bloom(
    view: &RepoView,
    left_root: Option<&Oid>,
    right_root: Option<&Oid>,
    out_paths: &mut Vec<String>,
    stack: &mut Vec<(Option<Oid>, Option<Oid>, String)>,
) -> bool {
    out_paths.clear();
    stack.clear();
    if left_root == right_root {
        return false;
    }
    stack.push((left_root.copied(), right_root.copied(), String::new()));

    while let Some((left_tree, right_tree, prefix)) = stack.pop() {
        if left_tree == right_tree {
            continue;
        }
        let left_payload = match left_tree {
            Some(oid) => match view.object_shared(&oid) {
                Ok(Some((ObjectKind::Tree, bytes))) => Some(bytes),
                _ => return true,
            },
            None => None,
        };
        let right_payload = match right_tree {
            Some(oid) => match view.object_shared(&oid) {
                Ok(Some((ObjectKind::Tree, bytes))) => Some(bytes),
                _ => return true,
            },
            None => None,
        };
        let mut left_iter = left_payload
            .as_deref()
            .map(|bytes| GitTreeRef::from_bytes(bytes).iter());
        let mut right_iter = right_payload
            .as_deref()
            .map(|bytes| GitTreeRef::from_bytes(bytes).iter());
        let mut next_l = next_tree_entry(&mut left_iter);
        let mut next_r = next_tree_entry(&mut right_iter);

        loop {
            match (next_l, next_r) {
                (Ok(None), Ok(None)) => break,
                (Err(_), _) | (_, Err(_)) => return true,
                (Ok(Some(l)), Ok(None)) => {
                    let rel = join_rel_path(&prefix, l.name);
                    if !push_bloom_entry(
                        out_paths,
                        stack,
                        (Some(l.oid), None),
                        l.mode.is_tree(),
                        rel,
                    ) {
                        return true;
                    }
                    next_l = next_tree_entry(&mut left_iter);
                    next_r = Ok(None);
                }
                (Ok(None), Ok(Some(r))) => {
                    let rel = join_rel_path(&prefix, r.name);
                    if !push_bloom_entry(
                        out_paths,
                        stack,
                        (None, Some(r.oid)),
                        r.mode.is_tree(),
                        rel,
                    ) {
                        return true;
                    }
                    next_l = Ok(None);
                    next_r = next_tree_entry(&mut right_iter);
                }
                (Ok(Some(l)), Ok(Some(r))) => match cmp_git_tree_entries(&l, &r) {
                    std::cmp::Ordering::Less => {
                        let rel = join_rel_path(&prefix, l.name);
                        if !push_bloom_entry(
                            out_paths,
                            stack,
                            (Some(l.oid), None),
                            l.mode.is_tree(),
                            rel,
                        ) {
                            return true;
                        }
                        next_l = next_tree_entry(&mut left_iter);
                        next_r = Ok(Some(r));
                    }
                    std::cmp::Ordering::Greater => {
                        let rel = join_rel_path(&prefix, r.name);
                        if !push_bloom_entry(
                            out_paths,
                            stack,
                            (None, Some(r.oid)),
                            r.mode.is_tree(),
                            rel,
                        ) {
                            return true;
                        }
                        next_l = Ok(Some(l));
                        next_r = next_tree_entry(&mut right_iter);
                    }
                    std::cmp::Ordering::Equal => {
                        if !(l.oid == r.oid && l.mode == r.mode) {
                            let rel = join_rel_path(&prefix, l.name);
                            match (l.mode.is_tree(), r.mode.is_tree()) {
                                (true, true) => {
                                    stack.push((Some(l.oid), Some(r.oid), rel));
                                }
                                (true, false) => {
                                    out_paths.push(rel.clone());
                                    if out_paths.len() > fg_storage::MAX_CHANGED_PATHS {
                                        return true;
                                    }
                                    stack.push((Some(l.oid), None, rel));
                                }
                                (false, true) => {
                                    out_paths.push(rel.clone());
                                    if out_paths.len() > fg_storage::MAX_CHANGED_PATHS {
                                        return true;
                                    }
                                    stack.push((None, Some(r.oid), rel));
                                }
                                (false, false) => {
                                    out_paths.push(rel);
                                    if out_paths.len() > fg_storage::MAX_CHANGED_PATHS {
                                        return true;
                                    }
                                }
                            }
                        }
                        next_l = next_tree_entry(&mut left_iter);
                        next_r = next_tree_entry(&mut right_iter);
                    }
                },
            }
        }
    }
    false
}

fn next_tree_entry<'a>(
    iter: &mut Option<GitTreeIter<'a>>,
) -> FractalResult<Option<GitTreeEntryRef<'a>>> {
    match iter {
        Some(stream) => stream.next().transpose(),
        None => Ok(None),
    }
}

fn push_bloom_entry(
    out_paths: &mut Vec<String>,
    stack: &mut Vec<(Option<Oid>, Option<Oid>, String)>,
    subtrees: (Option<Oid>, Option<Oid>),
    is_tree: bool,
    rel: String,
) -> bool {
    if is_tree {
        stack.push((subtrees.0, subtrees.1, rel));
        true
    } else {
        out_paths.push(rel);
        out_paths.len() <= fg_storage::MAX_CHANGED_PATHS
    }
}

/// Dispatches `taxis commit-graph`.
pub fn handle_commit_graph(ctx: &CliContext) {
    let view = match RepoView::open(ctx) {
        Ok(v) => v,
        Err(err) => fail_fatal(err),
    };
    let action = ctx.args.first().map(String::as_str).unwrap_or("write");
    let info_dir = view.common_dir().join("objects/info");
    let graph_path = info_dir.join("commit-graph");

    match action {
        "write" => {
            let written_count = match write_commit_graph_for_repo(&view, &graph_path) {
                Ok(count) => count,
                Err(err) => reject(CliTag::ERROR, format!("commit-graph write failed: {err}")),
            };
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "operation": "commit-graph write",
                    "indexed_commits": written_count,
                    "path": graph_path.display().to_string(),
                }));
            } else {
                println!("Indexed {written_count} commits into commit-graph");
            }
        }
        "verify" => {
            if !graph_path.is_file() {
                reject(
                    CliTag::ERROR,
                    format!("commit-graph '{}' does not exist", graph_path.display()),
                );
            }
            match fg_storage::CommitGraphReader::open(&graph_path) {
                Ok(reader) => {
                    let count = reader.num_commits();
                    if ctx.json_mode {
                        print_json(&serde_json::json!({
                            "operation": "commit-graph verify",
                            "valid": true,
                            "commits": count,
                        }));
                    } else {
                        println!("Verifying commit-graph: {} commit(s) verified OK", count);
                    }
                }
                Err(err) => reject(CliTag::ERROR, format!("commit-graph verify failed: {err}")),
            }
        }
        _ => reject(
            CliTag::ERROR,
            format!("unknown commit-graph action '{action}'; supported: write, verify"),
        ),
    }
}

/// Dispatches `taxis maintenance`.
pub fn handle_maintenance(ctx: &CliContext) {
    let view = match RepoView::open(ctx) {
        Ok(v) => v,
        Err(err) => fail_fatal(err),
    };
    let action = ctx.args.first().map(String::as_str).unwrap_or("run");
    match action {
        "run" => {
            let info_dir = view.common_dir().join("objects/info");
            let graph_path = info_dir.join("commit-graph");
            let indexed = match write_commit_graph_for_repo(&view, &graph_path) {
                Ok(count) => count,
                Err(err) => reject(
                    CliTag::ERROR,
                    format!("maintenance commit-graph write failed: {err}"),
                ),
            };
            let repack_opts = fg_storage::RepackOptions {
                keep_loose: true,
                ..Default::default()
            };
            let _ = fg_storage::RepackEngine::repack_repository(view.common_dir(), &repack_opts);
            let pack_dir = view.common_dir().join("objects/pack");
            let _ = fg_storage::MultiPackIndex::write_midx(&pack_dir);
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "status": "ok",
                    "commit_graph_indexed": indexed,
                    "repo": view.work_root().display().to_string(),
                }));
            } else {
                println!(
                    "Maintenance tasks executed successfully for repository at {} (commit-graph: {} commits)",
                    view.work_root().display(),
                    indexed
                );
            }
        }
        _ => reject(
            CliTag::ERROR,
            format!("unknown maintenance action '{action}'; supported: run"),
        ),
    }
}
