//! Module: taxis_cmd::stage_restore — Native `restore` Command Implementation
//! File Path: src/bin/taxis_cmd/stage_restore.rs
//! Architecture Role: Implements `taxis restore` (`--staged`, `--worktree`, `--source=<rev>`)
//!   directly over the native staging index (`INDX`/`index.txi`) and object store.
//! Dependencies & Triggers: Re-exported by `taxis_cmd::stage` and dispatched by `registry_early`.
//! Responsibilities: Parse restore flags, restore index entries from revision trees, and
//!   materialize restored blobs into the working tree with path-jail validation.
//! Exit Semantics & Design Rationale:
//!   - Exits 128 on fatal pathspec or revision resolution errors; exits 129 on malformed flags.
//!   - Shares `rebase_specs_to_root`, `persist_index_state`, and pathspec helpers with `stage.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use fg_core::models::{FileMode, IndexStage, Oid};
use fg_index::IndexEntry;

use super::checkout::{load_index_entries, plan_worktree_path, worktree_stat};
use super::common::{fail_fatal, fail_io, fail_usage, print_json, CliContext};
use super::repo_view::RepoView;
use super::stage::{
    matches_any_pathspec, normalize_rel_spec, path_matches_spec, persist_index_state,
    rebase_specs_to_root,
};
use super::tree_view::{flatten_tree, TreeEntry};

/// Parsed options for `taxis restore`.
struct RestoreOptions {
    source_rev: Option<String>,
    staged: bool,
    worktree: bool,
    pathspecs: Vec<String>,
}

/// Dispatches `taxis restore`.
pub fn handle_restore(ctx: &CliContext) {
    let opts = parse_restore_args(&ctx.args);
    let view = RepoView::open_or_exit(ctx);
    super::workflow_state::assert_native_container_or_reject(view.git_dir(), "restore");
    let pathspecs = match rebase_specs_to_root(&view, &opts.pathspecs) {
        Ok(rebased) => rebased,
        Err(reason) => fail_fatal(reason),
    };
    let mut index_map = load_index_entries(view.git_dir());
    assert_restore_blackboard_permitted(&view, &opts, &pathspecs, &index_map);

    if opts.staged {
        let rev = opts.source_rev.as_deref().unwrap_or("HEAD");
        restore_index_from_tree(&view, (rev, &pathspecs), &mut index_map);
        persist_index_state(view.git_dir(), &index_map);
    }

    if opts.worktree {
        if let Some(ref rev) = opts.source_rev {
            restore_worktree_from_tree(&view, (rev, &pathspecs, opts.staged), &mut index_map);
        } else {
            restore_worktree_from_index(&view, &pathspecs, &index_map);
        }
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "operation": "restore",
            "staged": opts.staged,
            "worktree": opts.worktree,
            "source": opts.source_rev,
            "pathspecs": pathspecs,
        }));
    }
}

fn assert_restore_blackboard_permitted(
    view: &RepoView,
    opts: &RestoreOptions,
    pathspecs: &[String],
    index_map: &BTreeMap<String, IndexEntry>,
) {
    if pathspecs.iter().any(|spec| spec.is_empty() || spec == ".") {
        super::blackboard::assert_blackboard_full_permitted(view.git_dir());
        return;
    }
    let mut targets: BTreeSet<String> = index_map
        .keys()
        .filter(|path| matches_any_pathspec(path, pathspecs))
        .cloned()
        .collect();
    if let Some(ref rev) = opts.source_rev {
        let source_tree = load_revision_tree_or_empty(view, rev);
        for path in source_tree.keys() {
            if matches_any_pathspec(path, pathspecs) {
                targets.insert(path.clone());
            }
        }
    }
    for spec in pathspecs {
        targets.insert(spec.clone());
    }
    let refs: Vec<&str> = targets.iter().map(String::as_str).collect();
    super::blackboard::assert_blackboard_paths_permitted(view.git_dir(), &refs);
}

/// Parses command-line arguments for `taxis restore`.
fn parse_restore_args(args: &[String]) -> RestoreOptions {
    let mut opts = RestoreOptions {
        source_rev: None,
        staged: false,
        worktree: false,
        pathspecs: Vec::new(),
    };
    let mut after_double_dash = false;
    let mut cursor = 0;

    while cursor < args.len() {
        let arg = &args[cursor];
        if after_double_dash {
            opts.pathspecs.push(normalize_rel_spec(arg));
            cursor += 1;
            continue;
        }
        cursor += apply_restore_token(args, cursor, &mut opts, &mut after_double_dash);
    }

    if opts.pathspecs.is_empty() {
        fail_usage("you must specify path(s) to restore");
    }
    if !opts.staged && !opts.worktree {
        opts.worktree = true;
    }
    opts
}

/// Applies one argument token for `taxis restore`, returning how many tokens were consumed.
fn apply_restore_token(
    args: &[String],
    cursor: usize,
    opts: &mut RestoreOptions,
    after_double_dash: &mut bool,
) -> usize {
    let arg = &args[cursor];
    match arg.as_str() {
        "--" => *after_double_dash = true,
        "--staged" => opts.staged = true,
        "--worktree" => opts.worktree = true,
        "--quiet" => {}
        "-s" | "--source" => {
            let Some(val) = args.get(cursor + 1) else {
                fail_usage("restore: --source requires a tree-ish argument");
            };
            opts.source_rev = Some(val.clone());
            return 2;
        }
        other if other.starts_with("--source=") => {
            opts.source_rev = Some(other["--source=".len()..].to_string());
        }
        other if other.starts_with("-s") && other.len() > 2 => {
            opts.source_rev = Some(other[2..].to_string());
        }
        other if other.starts_with('-') && !other.starts_with("--") && other.len() > 1 => {
            apply_restore_short_flags(&other[1..], &mut opts.staged, &mut opts.worktree);
        }
        other if other.starts_with('-') => {
            fail_usage(format!("restore: unknown option '{other}'"));
        }
        other => opts.pathspecs.push(normalize_rel_spec(other)),
    }
    1
}

/// Applies bundled short flags (`-SW`, `-WS`, `-Sq`) for `taxis restore`.
fn apply_restore_short_flags(cluster: &str, staged: &mut bool, worktree: &mut bool) {
    for ch in cluster.chars() {
        match ch {
            'S' => *staged = true,
            'W' => *worktree = true,
            'q' => {}
            _ => fail_unknown_restore_flag(ch),
        }
    }
}

#[cold]
fn fail_unknown_restore_flag(ch: char) -> ! {
    fail_usage(format!("restore: unknown option '-{ch}'"))
}

/// Restores matching index entries from a tree-ish revision (`taxis restore --staged`).
fn restore_index_from_tree(
    view: &RepoView,
    rev_and_specs: (&str, &[String]),
    index_map: &mut BTreeMap<String, IndexEntry>,
) {
    let (rev, pathspecs) = rev_and_specs;
    let source_tree = load_revision_tree_or_empty(view, rev);
    let candidates: BTreeSet<String> = source_tree
        .keys()
        .chain(index_map.keys())
        .cloned()
        .collect();

    for path in &candidates {
        if !matches_any_pathspec(path, pathspecs) {
            continue;
        }
        if let Some(tree_entry) = source_tree.get(path) {
            // Clear stat metadata when restoring an index entry from a tree so `taxis status`
            // treats the entry as racily-clean and verifies content OIDs rather than trusting
            // stale worktree timestamps/sizes.
            index_map.insert(
                path.clone(),
                IndexEntry {
                    path: path.clone(),
                    mode: tree_entry.mode,
                    oid: tree_entry.oid,
                    stage: IndexStage::Normal,
                    size: 0,
                    mtime_seconds: 0,
                    mtime_nanos: 0,
                    ctime_seconds: 0,
                    ctime_nanos: 0,
                    dev: 0,
                    ino: 0,
                    assume_valid: false,
                    skip_worktree: false,
                    intent_to_add: false,
                },
            );
        } else {
            index_map.remove(path);
        }
    }
}

/// Restores matching worktree files from a tree-ish revision (`taxis restore --source=<rev>`).
fn restore_worktree_from_tree(
    view: &RepoView,
    rev_specs_staged: (&str, &[String], bool),
    index_map: &mut BTreeMap<String, IndexEntry>,
) {
    let (rev, pathspecs, also_staged) = rev_specs_staged;
    let (_, tree_oid) = match view.resolve_tree(rev) {
        Ok(resolved) => resolved,
        Err(err) => fail_fatal(err),
    };
    let mut source_tree = BTreeMap::new();
    if let Err(err) = flatten_tree(view, &tree_oid, "", &mut source_tree) {
        fail_fatal(err);
    }
    for (path, tree_entry) in &source_tree {
        if !matches_any_pathspec(path, pathspecs) {
            continue;
        }
        write_blob_to_worktree(view, path, (tree_entry.mode, &tree_entry.oid));
        if also_staged {
            let full_path = view.work_root().join(path);
            let stat = worktree_stat(&full_path, 0);
            index_map.insert(
                path.clone(),
                IndexEntry {
                    path: path.clone(),
                    mode: tree_entry.mode,
                    oid: tree_entry.oid,
                    stage: IndexStage::Normal,
                    size: stat.size,
                    mtime_seconds: stat.mtime_seconds,
                    mtime_nanos: stat.mtime_nanos,
                    ctime_seconds: stat.ctime_seconds,
                    ctime_nanos: stat.ctime_nanos,
                    dev: stat.dev,
                    ino: stat.ino,
                    assume_valid: false,
                    skip_worktree: false,
                    intent_to_add: false,
                },
            );
        }
    }
    if also_staged {
        persist_index_state(view.git_dir(), index_map);
    }
}

/// Restores matching worktree files from the staging index (`taxis restore <path>`).
fn restore_worktree_from_index(
    view: &RepoView,
    pathspecs: &[String],
    index_map: &BTreeMap<String, IndexEntry>,
) {
    for spec in pathspecs {
        if !index_map.keys().any(|path| path_matches_spec(path, spec)) {
            fail_fatal(format!(
                "pathspec '{spec}' did not match any file(s) known to git"
            ));
        }
    }
    for (path, entry) in index_map {
        if !matches_any_pathspec(path, pathspecs) {
            continue;
        }
        write_blob_to_worktree(view, path, (entry.mode, &entry.oid));
    }
}

/// Writes one blob from the ODB into the working tree at `rel_path`.
fn write_blob_to_worktree(view: &RepoView, rel_path: &str, mode_and_oid: (FileMode, &Oid)) {
    let (mode, oid) = mode_and_oid;
    let full_path = match plan_worktree_path(view.work_root(), rel_path) {
        Ok(planned) => planned,
        Err(detail) => fail_fatal(detail),
    };
    if let Some(parent) = full_path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            fail_io("create parent directory", err);
        }
    }
    let payload = match view.blob_payload(oid) {
        Ok(bytes) => bytes,
        Err(err) => fail_fatal(err),
    };
    if let Err(err) = fs::write(&full_path, &payload) {
        fail_io("write restored file", err);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if mode == FileMode::ExecutableFile {
            let _ = fs::set_permissions(&full_path, fs::Permissions::from_mode(0o755));
        }
    }
    #[cfg(not(unix))]
    let _ = mode;
}

/// Loads the flattened tree of `rev`, returning an empty map when `HEAD` is unborn.
fn load_revision_tree_or_empty(view: &RepoView, rev: &str) -> BTreeMap<String, TreeEntry> {
    if rev == "HEAD" {
        match view.effective_head_commit() {
            Ok(Some((_, oid))) => {
                let (_, tree_oid) = match view.resolve_tree(&oid.to_hex()) {
                    Ok(resolved) => resolved,
                    Err(err) => fail_fatal(err),
                };
                let mut tree = BTreeMap::new();
                if let Err(err) = flatten_tree(view, &tree_oid, "", &mut tree) {
                    fail_fatal(err);
                }
                return tree;
            }
            Ok(None) => return BTreeMap::new(),
            Err(_) => {}
        }
    }
    let (_, tree_oid) = match view.resolve_tree(rev) {
        Ok(resolved) => resolved,
        Err(err) => fail_fatal(err),
    };
    let mut tree = BTreeMap::new();
    if let Err(err) = flatten_tree(view, &tree_oid, "", &mut tree) {
        fail_fatal(err);
    }
    tree
}
