//! Module: taxis_cmd::stage_worktree_ops — Worktree Removal & Rename Staging Commands
//! File Path: src/bin/taxis_cmd/stage_worktree_ops.rs
//! Architecture Role: Implements `taxis rm` and `taxis mv` over the native staging index
//!   (`INDX`/`index.txi`) and path-jailed working tree.
//! Dependencies & Triggers: Dispatched by `registry_early` for `rm` and `mv`.
//! Responsibilities: Parse `rm`/`mv` flags, verify blackboard lease scopes, mutate index and
//!   working-tree paths safely, and emit human or JSON command receipts.
//! Exit Semantics & Design Rationale:
//!   - Shares pathspec normalization, rebasing, and index persistence with `stage.rs` so
//!     `add`, `rm`, `mv`, and `restore` enforce identical path-jail and work-root semantics.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-IDX-001`: TAXC `INDX` / `index.txi` binary staging index framing and stage-0 ordering guard
//! - `FGT-STO-001`: Atomic index and working-tree mutation guard

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use fg_index::IndexEntry;

use super::blackboard::assert_blackboard_paths_permitted;
use super::checkout::{load_index_entries, plan_worktree_path, worktree_stat};
use super::common::{fail_fatal, fail_io, fail_usage, print_json, CliContext};
use super::repo_view::RepoView;
use super::stage::{
    fail_unknown_short_option, fail_unmatched_pathspec, normalize_rel_spec, path_matches_spec,
    persist_index_state, rebase_specs_to_root,
};

/// Parsed command-line options for `taxis rm`.
#[derive(Default)]
struct RmOptions {
    cached: bool,
    recursive: bool,
    quiet: bool,
    ignore_unmatch: bool,
    pathspecs: Vec<String>,
}

/// Dispatches `taxis rm`.
pub fn handle_rm(ctx: &CliContext) {
    let opts = parse_rm_args(&ctx.args);
    let view = RepoView::open_or_exit(ctx);
    super::workflow_state::assert_native_container_or_reject(view.git_dir(), "rm");
    // Same working-directory rule as `add`: a pathspec typed one level down names a root-relative
    // path only after the caller's prefix is applied, so rebase before matching.
    let pathspecs = match rebase_specs_to_root(&view, &opts.pathspecs) {
        Ok(rebased) => rebased,
        Err(reason) => fail_fatal(reason),
    };
    let mut index_map = load_index_entries(view.git_dir());
    let to_remove = resolve_rm_targets(
        &index_map,
        &pathspecs,
        (opts.recursive, opts.ignore_unmatch),
    );
    let rm_refs: Vec<&str> = to_remove.iter().map(String::as_str).collect();
    assert_blackboard_paths_permitted(view.git_dir(), &rm_refs);

    for path in &to_remove {
        index_map.remove(path);
        if !opts.cached {
            remove_worktree_file_and_empty_parents(view.work_root(), path);
        }
        if !opts.quiet && !ctx.json_mode {
            println!("rm '{path}'");
        }
    }

    persist_index_state(view.git_dir(), &index_map);
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "rm",
            "cached": opts.cached,
            "removed": to_remove,
        }));
    }
}

/// Parses command-line arguments for `taxis rm`.
fn parse_rm_args(args: &[String]) -> RmOptions {
    let mut opts = RmOptions::default();
    let mut after_double_dash = false;
    for arg in args {
        if after_double_dash {
            opts.pathspecs.push(normalize_rel_spec(arg));
            continue;
        }
        match arg.as_str() {
            "--" => after_double_dash = true,
            "--cached" => opts.cached = true,
            "--force" => {}
            "--quiet" => opts.quiet = true,
            "--ignore-unmatch" => opts.ignore_unmatch = true,
            other if other.starts_with('-') && !other.starts_with("--") && other.len() > 1 => {
                for ch in other[1..].chars() {
                    match ch {
                        'r' => opts.recursive = true,
                        'f' => {}
                        'q' => opts.quiet = true,
                        _ => fail_unknown_short_option("rm", ch),
                    }
                }
            }
            other if other.starts_with('-') => fail_usage(format!("rm: unknown option '{other}'")),
            other => opts.pathspecs.push(normalize_rel_spec(other)),
        }
    }
    if opts.pathspecs.is_empty() {
        fail_usage("usage: git rm [<options>] [--] <file>...");
    }
    opts
}

/// Resolves index paths matched by `taxis rm` pathspecs.
fn resolve_rm_targets(
    index_map: &BTreeMap<String, IndexEntry>,
    pathspecs: &[String],
    flags: (bool, bool),
) -> Vec<String> {
    let (recursive, ignore_unmatch) = flags;
    let mut matched = BTreeSet::new();
    for spec in pathspecs {
        let mut found_for_spec = false;
        for tracked in index_map.keys() {
            if tracked == spec {
                matched.insert(tracked.clone());
                found_for_spec = true;
            } else if path_matches_spec(tracked, spec) {
                if !recursive {
                    fail_rm_non_recursive(spec);
                }
                matched.insert(tracked.clone());
                found_for_spec = true;
            }
        }
        if !found_for_spec && !ignore_unmatch {
            fail_unmatched_pathspec(spec);
        }
    }
    matched.into_iter().collect()
}

/// Dispatches `taxis mv`.
pub fn handle_mv(ctx: &CliContext) {
    let (force, source, raw_dest) = parse_mv_args(&ctx.args);
    let view = RepoView::open_or_exit(ctx);
    super::workflow_state::assert_native_container_or_reject(view.git_dir(), "mv");
    // Source and destination are both typed relative to the caller's directory.
    let (source, dest) = match rebase_specs_to_root(&view, &[source, raw_dest]) {
        Ok(rebased) if rebased.len() == 2 => (rebased[0].clone(), rebased[1].clone()),
        Ok(_) => fail_fatal("mv: expected exactly two paths"),
        Err(reason) => fail_fatal(reason),
    };
    let mut index_map = load_index_entries(view.git_dir());
    let dest = resolve_mv_destination(view.work_root(), &source, &dest);
    assert_blackboard_paths_permitted(view.git_dir(), &[source.as_str(), dest.as_str()]);

    let Some(mut entry) = index_map.remove(&source) else {
        fail_fatal(format!("bad source, source={source}, destination={dest}"));
    };
    let dst_full = execute_mv_rename(view.work_root(), (&source, &dest), force);
    let stat = worktree_stat(&dst_full, entry.size);
    entry.path = dest.clone();
    entry.size = stat.size;
    entry.mtime_seconds = stat.mtime_seconds;
    entry.mtime_nanos = stat.mtime_nanos;
    entry.ctime_seconds = stat.ctime_seconds;
    entry.ctime_nanos = stat.ctime_nanos;
    entry.dev = stat.dev;
    entry.ino = stat.ino;
    index_map.insert(dest.clone(), entry);
    persist_index_state(view.git_dir(), &index_map);
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "mv",
            "source": source,
            "destination": dest,
        }));
    }
}

/// Parses command-line arguments for `taxis mv`.
fn parse_mv_args(args: &[String]) -> (bool, String, String) {
    let (mut force, mut positional, mut after_double_dash) = (false, Vec::new(), false);
    for arg in args {
        if after_double_dash {
            positional.push(normalize_rel_spec(arg));
            continue;
        }
        match arg.as_str() {
            "--" => after_double_dash = true,
            "--force" => force = true,
            "--verbose" => {}
            other if other.starts_with('-') && !other.starts_with("--") && other.len() > 1 => {
                for ch in other[1..].chars() {
                    match ch {
                        'f' => force = true,
                        'k' | 'v' => {}
                        _ => fail_unknown_short_option("mv", ch),
                    }
                }
            }
            other if other.starts_with('-') => fail_usage(format!("mv: unknown option '{other}'")),
            other => positional.push(normalize_rel_spec(other)),
        }
    }
    if positional.len() != 2 {
        fail_usage("usage: git mv [<options>] <source>... <destination>");
    }
    (force, positional.remove(0), positional.remove(0))
}

/// Validates and renames a working-tree file for `taxis mv`.
fn execute_mv_rename(work_root: &Path, paths: (&str, &str), force: bool) -> PathBuf {
    let (source, dest) = paths;
    let src_full = plan_worktree_path(work_root, source).unwrap_or_else(|d| fail_fatal(d));
    let dst_full = plan_worktree_path(work_root, dest).unwrap_or_else(|d| fail_fatal(d));
    if dst_full.exists() && !force {
        fail_fatal(format!(
            "destination exists, source={source}, destination={dest}"
        ));
    }
    if let Some(parent) = dst_full.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            fail_io("create destination directory", err);
        }
    }
    if let Err(err) = fs::rename(&src_full, &dst_full) {
        fail_io("rename working-tree file", err);
    }
    dst_full
}

/// Resolves the destination relative path when `<destination>` names an existing directory.
fn resolve_mv_destination(work_root: &Path, source: &str, raw_dest: &str) -> String {
    let candidate = work_root.join(raw_dest);
    if candidate.is_dir() {
        let base = Path::new(source)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.to_string());
        if raw_dest.is_empty() {
            base
        } else {
            format!("{raw_dest}/{base}")
        }
    } else {
        raw_dest.to_string()
    }
}

/// Deletes one working-tree file and prunes any empty parent directories up to `work_root`.
fn remove_worktree_file_and_empty_parents(work_root: &Path, rel_path: &str) {
    let full_path = match plan_worktree_path(work_root, rel_path) {
        Ok(planned) => planned,
        Err(detail) => fail_fatal(detail),
    };
    if full_path.is_file() || full_path.is_symlink() {
        let _ = fs::remove_file(&full_path);
    }
    let mut cursor = full_path.parent();
    while let Some(parent) = cursor {
        if parent == work_root || !parent.starts_with(work_root) {
            break;
        }
        if fs::remove_dir(parent).is_err() {
            break;
        }
        cursor = parent.parent();
    }
}

fn fail_rm_non_recursive(spec: &str) -> ! {
    fail_fatal(format!("not removing '{spec}' recursively without -r"))
}
