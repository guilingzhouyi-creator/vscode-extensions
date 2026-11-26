//! Module: taxis_cmd::stage — Working Tree & Index Staging Commands
//! File Path: src/bin/taxis_cmd/stage.rs
//! Architecture Role: Implements native Git staging and working-copy porcelain commands (`add`,
//!   `rm`, `mv`, and `restore`) directly over the native staging index (`INDX`/`index.txi`) and object store.
//! Dependencies & Triggers: Dispatched by `src/bin/taxis.rs` for `add`, `rm`, `mv`, and `restore`.
//! Responsibilities: Stage working-tree additions/modifications/deletions into `INDX`/`index.txi`,
//!   remove or rename tracked entries, and restore working-tree or index state from tree snapshots.
//! Exit Semantics & Design Rationale:
//!   - Exits 128 on fatal pathspec or repository errors, matching Git's error contract.
//!   - Exits 129 on malformed command-line usage.
//!   - Persists mutations atomically into `repo.txc` `INDX` or linked `index.txi`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-IDX-001`: DIRC v2 index binary framing and stage-0 ordering guard
//! - `FGT-OBJ-001`: Canonical Git blob serialization guard
//! - `FGT-STO-001`: Atomic index and working-tree mutation guard

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::constants::git::OBJ_BLOB;
use fg_core::models::{FileMode, IndexStage};
use fg_core::traits::OdbStore;
use fg_index::{AttributeSet, IgnoreMatcher, IndexEntry};
use fractal_git::LooseOdb;

use super::blackboard::assert_blackboard_paths_permitted;
use super::checkout::{load_index_entries, plan_worktree_path, save_staging_index, worktree_stat};
use super::common::{fail_fatal, fail_io, fail_usage, print_json, CliContext};
use super::repo_view::RepoView;
pub use super::stage_restore::handle_restore;
use super::status_collect::stat_cache_matches_nanos;
use super::tree_view::worktree_mode;

/// Directory names excluded when walking the working tree for `taxis add`.
const SKIP_DIRS: [&str; 2] = [".git", ".taxis"];

/// Shared staging context for `taxis add` and `taxis commit -a`.
struct StageContext<'a> {
    view: &'a RepoView,
    odb: &'a LooseOdb,
    attributes: &'a AttributeSet,
    index_timestamp: Option<(u64, u32)>,
}

/// Shared directory-walk context for `collect_worktree_files`.
struct WorktreeWalkContext<'a> {
    work_root: &'a Path,
    matcher: &'a mut IgnoreMatcher,
    tracked: &'a BTreeSet<String>,
    force: bool,
}

/// Parsed command-line options for `taxis add`.
#[derive(Default)]
struct AddOptions {
    all: bool,
    update: bool,
    force: bool,
    dry_run: bool,
    emit_dry_run_paths: bool,
    pathspecs: Vec<String>,
}

/// Dispatches `taxis add`.
pub fn handle_add(ctx: &CliContext) {
    let mut options = parse_add_options(&ctx.args);
    options.emit_dry_run_paths = options.dry_run && !ctx.json_mode;
    if !options.all && !options.update && options.pathspecs.is_empty() {
        fail_usage("Nothing specified, nothing added.\nMaybe you wanted to say 'git add .'?");
    }

    let view = RepoView::open_or_exit(ctx);
    let options = rebase_pathspecs_to_root(&view, options).unwrap_or_else(|e| fail_fatal(e));
    let non_root_specs: Vec<&str> = options
        .pathspecs
        .iter()
        .map(String::as_str)
        .filter(|spec| !spec.is_empty() && *spec != ".")
        .collect();
    assert_blackboard_paths_permitted(view.git_dir(), &non_root_specs);
    if !non_root_specs.is_empty() {
        let floor = fg_gate::BranchGovernanceFloor::resolve(view.git_dir());
        let is_strict = floor.tier != fg_core::models::BranchEnforcementTier::Native;
        if let Err(scope_err) = super::worktree_projection::assert_paths_within_active_worktree(
            view.git_dir(),
            view.work_root(),
            &non_root_specs,
            is_strict,
        ) {
            fail_fatal(scope_err);
        }
    }
    let can_target = !options.all
        && !options.update
        && !options.pathspecs.is_empty()
        && options
            .pathspecs
            .iter()
            .all(|s| !s.is_empty() && !s.contains(['*', '?', '[']));
    let mut matcher = if can_target {
        IgnoreMatcher::load_for_paths(
            view.git_dir(),
            view.work_root(),
            options.pathspecs.iter().map(String::as_str),
        )
    } else {
        IgnoreMatcher::load_root(view.git_dir(), view.work_root())
    }
    .unwrap_or_else(|err| fail_fatal(err));
    let stage_hook_ref = if options.dry_run {
        String::new()
    } else {
        view.head_symbolic_ref()
            .ok()
            .flatten()
            .unwrap_or_else(|| "HEAD".to_owned())
    };
    let stage_hook_paths: Vec<String> = if options.dry_run {
        Vec::new()
    } else {
        options
            .pathspecs
            .iter()
            .map(|spec| spec.trim_end_matches('/'))
            .filter(|spec| !spec.is_empty() && *spec != "." && !spec.contains(['*', '?', '[']))
            .map(str::to_owned)
            .collect()
    };
    if !options.dry_run {
        super::pipeline_hooks::dispatch_lifecycle_phase(
            view.git_dir(),
            view.work_root(),
            fg_core::models::HookPhase::PreStage,
            &stage_hook_ref,
            &stage_hook_paths,
            false,
        );
    }
    if !options.dry_run && can_target {
        if let Some(receipt) =
            super::daemon_cli_bridge::try_forward_add(&view, &matcher, &options.pathspecs)
        {
            super::pipeline_hooks::dispatch_lifecycle_phase(
                view.git_dir(),
                view.work_root(),
                fg_core::models::HookPhase::PostStage,
                &stage_hook_ref,
                &stage_hook_paths,
                false,
            );
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "engine": "taxis", "ok": true, "operation": "add", "dry_run": false,
                    "tracked_count": receipt.entry_count, "pathspecs": options.pathspecs,
                    "daemon_forwarded": true, "cache_hit": receipt.cache_hit,
                    "cache_generation": receipt.cache_generation, "tree_oid": receipt.tree_oid,
                }));
            }
            return;
        }
    }
    let mut index_map = load_index_entries(view.git_dir());
    let before_snapshot: BTreeMap<String, (fg_core::models::Oid, FileMode)> = index_map
        .iter()
        .map(|(path, entry)| (path.clone(), (entry.oid, entry.mode)))
        .collect();
    let tracked_before: BTreeSet<String> = index_map.keys().cloned().collect();
    let odb = LooseOdb::new(view.common_dir());
    let index_timestamp = view.index_file_timestamp_nanos();

    if options.update && !options.all {
        stage_tracked_updates(&view, &odb, index_timestamp, &options, &mut index_map);
    } else {
        let mut walk_ctx = WorktreeWalkContext {
            work_root: view.work_root(),
            matcher: &mut matcher,
            tracked: &tracked_before,
            force: options.force,
        };
        stage_pathspecs_or_all(
            &view,
            &odb,
            index_timestamp,
            &mut walk_ctx,
            &options,
            &mut index_map,
        );
    }

    if !options.dry_run {
        LooseOdb::sync_objects_dir(view.common_dir());
        persist_index_state(view.git_dir(), &index_map);
        super::daemon::daemon_transport::notify_daemon_async_audit(view.git_dir(), None);
        let delta_paths = collect_index_delta(&before_snapshot, &index_map);
        let post_stage_paths = if delta_paths.is_empty() {
            &stage_hook_paths
        } else {
            &delta_paths
        };
        super::pipeline_hooks::dispatch_lifecycle_phase(
            view.git_dir(),
            view.work_root(),
            fg_core::models::HookPhase::PostStage,
            &stage_hook_ref,
            post_stage_paths,
            false,
        );
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis", "ok": true, "operation": "add",
            "dry_run": options.dry_run, "tracked_count": index_map.len(),
            "pathspecs": options.pathspecs,
        }));
    }
}

/// Stages modifications and deletions of already-tracked files (`taxis commit -a` / `--all`).
pub(crate) fn stage_tracked_for_commit(ctx: &CliContext) {
    let view = RepoView::open_or_exit(ctx);
    let mut index_map = load_index_entries(view.git_dir());
    let before_snapshot: BTreeMap<String, (fg_core::models::Oid, FileMode)> = index_map
        .iter()
        .map(|(path, entry)| (path.clone(), (entry.oid, entry.mode)))
        .collect();
    let index_timestamp = view.index_file_timestamp_nanos();
    let dirty_tracked = collect_dirty_tracked_paths(&view, &index_map, index_timestamp);
    let hook_ref = view
        .head_symbolic_ref()
        .ok()
        .flatten()
        .unwrap_or_else(|| "HEAD".to_owned());
    let no_verify = ctx
        .args
        .iter()
        .any(|arg| arg == "-n" || arg == "--no-verify");
    if !dirty_tracked.is_empty() {
        super::pipeline_hooks::dispatch_lifecycle_phase(
            view.git_dir(),
            view.work_root(),
            fg_core::models::HookPhase::PreStage,
            &hook_ref,
            &dirty_tracked,
            no_verify,
        );
    }
    let odb = LooseOdb::new(view.common_dir());
    let options = AddOptions {
        update: true,
        ..AddOptions::default()
    };
    stage_tracked_updates(&view, &odb, index_timestamp, &options, &mut index_map);
    LooseOdb::sync_objects_dir(view.common_dir());
    persist_index_state(view.git_dir(), &index_map);
    let staged_delta = collect_index_delta(&before_snapshot, &index_map);
    if !staged_delta.is_empty() {
        super::pipeline_hooks::dispatch_lifecycle_phase(
            view.git_dir(),
            view.work_root(),
            fg_core::models::HookPhase::PostStage,
            &hook_ref,
            &staged_delta,
            no_verify,
        );
    }
}

/// Computes paths added, modified, or removed between two staging index snapshots.
fn collect_index_delta(
    before: &BTreeMap<String, (fg_core::models::Oid, FileMode)>,
    after: &BTreeMap<String, IndexEntry>,
) -> Vec<String> {
    after
        .iter()
        .filter(|(path, entry)| before.get(*path) != Some(&(entry.oid, entry.mode)))
        .map(|(path, _)| path.clone())
        .chain(
            before
                .keys()
                .filter(|path| !after.contains_key(*path))
                .cloned(),
        )
        .collect()
}

/// Identifies tracked non-`skip_worktree` paths whose working-tree state may differ from the index.
fn collect_dirty_tracked_paths(
    view: &RepoView,
    index_map: &BTreeMap<String, IndexEntry>,
    index_timestamp: Option<(u64, u32)>,
) -> Vec<String> {
    index_map
        .iter()
        .filter(|(rel_path, entry)| is_tracked_entry_dirty(view, rel_path, entry, index_timestamp))
        .map(|(rel_path, _)| rel_path.clone())
        .collect()
}

fn is_tracked_entry_dirty(
    view: &RepoView,
    rel_path: &str,
    entry: &IndexEntry,
    index_timestamp: Option<(u64, u32)>,
) -> bool {
    if entry.skip_worktree || entry.mode == FileMode::Gitlink {
        return false;
    }
    let full_path = view.work_root().join(rel_path);
    let Ok(meta) = fs::symlink_metadata(&full_path) else {
        return true;
    };
    if !meta.is_file() && !meta.file_type().is_symlink() {
        return true;
    }
    let fs_mtime = meta
        .modified()
        .ok()
        .and_then(|ts| ts.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|dur| (dur.as_secs(), dur.subsec_nanos()));
    entry.stage != IndexStage::Normal
        || !stat_cache_matches_nanos(entry, meta.len(), fs_mtime, index_timestamp)
}

/// Parses command-line arguments for `taxis add`.
fn parse_add_options(args: &[String]) -> AddOptions {
    let mut options = AddOptions::default();
    let mut after_double_dash = false;
    for arg in args {
        if after_double_dash {
            options.pathspecs.push(normalize_rel_spec(arg));
            continue;
        }
        match arg.as_str() {
            "--" => after_double_dash = true,
            "--all" | "--no-ignore-removal" => options.all = true,
            "--update" => options.update = true,
            "--force" => options.force = true,
            "--dry-run" => options.dry_run = true,
            "--verbose" => {}
            other if other.starts_with('-') && !other.starts_with("--") && other.len() > 1 => {
                for ch in other[1..].chars() {
                    match ch {
                        'A' => options.all = true,
                        'u' => options.update = true,
                        'f' => options.force = true,
                        'n' => options.dry_run = true,
                        'v' => {}
                        _ => fail_unknown_short_option("add", ch),
                    }
                }
            }
            other if other.starts_with('-') => fail_usage(format!("add: unknown option '{other}'")),
            other => options.pathspecs.push(normalize_rel_spec(other)),
        }
    }
    options
}

fn stage_files_with_targeted_attrs(
    view: &RepoView,
    odb: &LooseOdb,
    index_timestamp: Option<(u64, u32)>,
    files: &[&str],
    index_map: &mut BTreeMap<String, IndexEntry>,
) {
    if files.is_empty() {
        return;
    }
    let attributes =
        AttributeSet::load_for_paths(view.git_dir(), view.work_root(), files.iter().copied())
            .unwrap_or_else(|err| fail_fatal(err));
    let s_ctx = StageContext {
        view,
        odb,
        attributes: &attributes,
        index_timestamp,
    };
    if files.len() < 16 {
        for rel_path in files {
            stage_single_file(&s_ctx, rel_path, index_map);
        }
        return;
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    let prepared = fg_pools::map_morsel_parallel(files, 8, workers, |&rel_path| {
        prepare_staged_entry(&s_ctx, rel_path, index_map.get(rel_path))
    })
    .unwrap_or_else(|msg| fail_fatal(msg));
    for outcome in prepared {
        match outcome {
            Ok(Some(entry)) => {
                index_map.insert(entry.path.clone(), entry);
            }
            Ok(None) => {}
            Err(err) => fail_fatal(err),
        }
    }
}

/// Stages modifications and deletions for already-tracked entries (`taxis add -u`).
fn stage_tracked_updates(
    view: &RepoView,
    odb: &LooseOdb,
    index_timestamp: Option<(u64, u32)>,
    options: &AddOptions,
    index_map: &mut BTreeMap<String, IndexEntry>,
) {
    let matched_paths: Vec<String> = index_map
        .iter()
        .filter(|(rel_path, entry)| {
            !entry.skip_worktree
                && entry.mode != FileMode::Gitlink
                && matches_any_pathspec(rel_path, &options.pathspecs)
        })
        .map(|(rel_path, _)| rel_path.clone())
        .collect();
    let batch_refs: Vec<&str> = matched_paths.iter().map(String::as_str).collect();
    assert_blackboard_paths_permitted(view.git_dir(), &batch_refs);

    let mut to_stage = Vec::new();
    for rel_path in &matched_paths {
        let full_path = view.work_root().join(rel_path);
        if fs::symlink_metadata(&full_path)
            .is_ok_and(|meta| meta.is_file() || meta.file_type().is_symlink())
        {
            if options.emit_dry_run_paths {
                println!("add '{rel_path}'");
            }
            if !options.dry_run {
                to_stage.push(rel_path.as_str());
            }
        } else {
            if options.emit_dry_run_paths {
                println!("remove '{rel_path}'");
            }
            if !options.dry_run {
                index_map.remove(rel_path);
            }
        }
    }
    if !options.dry_run {
        stage_files_with_targeted_attrs(view, odb, index_timestamp, &to_stage, index_map);
    }
}

/// Stages working-tree files and tracked deletions for `taxis add -A` or explicit pathspecs.
fn stage_pathspecs_or_all(
    view: &RepoView,
    odb: &LooseOdb,
    index_timestamp: Option<(u64, u32)>,
    walk_ctx: &mut WorktreeWalkContext<'_>,
    options: &AddOptions,
    index_map: &mut BTreeMap<String, IndexEntry>,
) {
    let can_fast_path = !options.all
        && !options.pathspecs.is_empty()
        && options.pathspecs.iter().all(|spec| !spec.is_empty());

    let mut worktree_files = Vec::new();
    if can_fast_path {
        collect_literal_pathspec_files(walk_ctx, &options.pathspecs, &mut worktree_files);
    } else {
        collect_worktree_files(walk_ctx, "", &mut worktree_files);
        for spec in &options.pathspecs {
            if !spec.is_empty() && !spec_matches_anything(spec, &worktree_files, walk_ctx.tracked) {
                fail_unmatched_pathspec(spec);
            }
        }
    }

    let files_to_stage: Vec<String> = worktree_files
        .into_iter()
        .filter(|rel_path| options.all || matches_any_pathspec(rel_path, &options.pathspecs))
        .collect();
    let deleted_tracked: Vec<String> = walk_ctx
        .tracked
        .iter()
        .filter(|tracked| {
            (options.all || matches_any_pathspec(tracked, &options.pathspecs))
                && fs::symlink_metadata(view.work_root().join(tracked)).is_err()
        })
        .cloned()
        .collect();

    let mut all_touched: Vec<&str> =
        Vec::with_capacity(files_to_stage.len() + deleted_tracked.len());
    all_touched.extend(files_to_stage.iter().map(String::as_str));
    all_touched.extend(deleted_tracked.iter().map(String::as_str));
    assert_blackboard_paths_permitted(view.git_dir(), &all_touched);

    if options.dry_run {
        if options.emit_dry_run_paths {
            for rel_path in &files_to_stage {
                println!("add '{rel_path}'");
            }
            for tracked in &deleted_tracked {
                println!("remove '{tracked}'");
            }
        }
        return;
    }

    let stage_refs: Vec<&str> = files_to_stage.iter().map(String::as_str).collect();
    stage_files_with_targeted_attrs(view, odb, index_timestamp, &stage_refs, index_map);
    for tracked in &deleted_tracked {
        index_map.remove(tracked);
    }
}

/// Fast-paths literal file and directory pathspecs without walking the whole repository.
fn collect_literal_pathspec_files(
    walk_ctx: &mut WorktreeWalkContext<'_>,
    pathspecs: &[String],
    out: &mut Vec<String>,
) {
    let mut sub_files = Vec::new();
    for spec in pathspecs {
        let full_path = match plan_worktree_path(walk_ctx.work_root, spec) {
            Ok(planned) => planned,
            Err(detail) => fail_fatal(detail),
        };
        match fs::symlink_metadata(&full_path) {
            Ok(meta) if meta.is_dir() => {
                sub_files.clear();
                if walk_ctx.force
                    || !walk_ctx.matcher.is_ignored(spec, true)
                    || has_tracked_under(walk_ctx.tracked, spec)
                {
                    collect_worktree_files(walk_ctx, spec, &mut sub_files);
                }
                if sub_files.is_empty() && !has_tracked_under(walk_ctx.tracked, spec) {
                    fail_unmatched_pathspec(spec);
                }
                out.append(&mut sub_files);
            }
            Ok(_) => {
                let ignored = !walk_ctx.force
                    && !walk_ctx.tracked.contains(spec)
                    && walk_ctx.matcher.is_ignored(spec, false);
                if ignored {
                    fail_unmatched_pathspec(spec);
                }
                out.push(spec.clone());
            }
            Err(_) => {
                if !walk_ctx.tracked.contains(spec) && !has_tracked_under(walk_ctx.tracked, spec) {
                    fail_unmatched_pathspec(spec);
                }
            }
        }
    }
    out.sort();
    out.dedup();
}

/// Checks whether a pathspec matches at least one discovered worktree file or tracked entry.
fn spec_matches_anything(
    spec: &str,
    worktree_files: &[String],
    tracked_before: &BTreeSet<String>,
) -> bool {
    worktree_files
        .iter()
        .any(|path| path_matches_spec(path, spec))
        || tracked_before
            .iter()
            .any(|path| path_matches_spec(path, spec))
}

/// Recursively collects candidate working-tree file paths relative to `work_root`.
fn collect_worktree_files(
    walk_ctx: &mut WorktreeWalkContext<'_>,
    prefix: &str,
    out: &mut Vec<String>,
) {
    let dir_path = if prefix.is_empty() {
        walk_ctx.work_root.to_path_buf()
    } else {
        walk_ctx.work_root.join(prefix)
    };
    let Ok(read_dir) = fs::read_dir(&dir_path) else {
        return;
    };
    let mut children: Vec<(String, bool)> = Vec::new();
    let mut has_gitignore = false;
    for entry_result in read_dir {
        let Ok(entry) = entry_result else {
            continue;
        };
        let Some((name, child_rel, is_dir)) = describe_dir_child(prefix, &entry) else {
            continue;
        };
        if SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        if !is_dir && name == ".gitignore" {
            has_gitignore = true;
        }
        children.push((child_rel, is_dir));
    }
    children.sort_by(|left, right| left.0.cmp(&right.0));
    let saved_rules = if has_gitignore && !prefix.is_empty() {
        let saved = walk_ctx.matcher.rule_count();
        if let Err(err) = walk_ctx
            .matcher
            .add_file(&dir_path.join(".gitignore"), prefix)
        {
            fail_fatal(err);
        }
        Some(saved)
    } else {
        None
    };

    for (child_rel, is_dir) in children {
        if is_dir {
            if !walk_ctx.force
                && walk_ctx.matcher.is_ignored(&child_rel, true)
                && !has_tracked_under(walk_ctx.tracked, &child_rel)
            {
                continue;
            }
            collect_worktree_files(walk_ctx, &child_rel, out);
        } else {
            if !walk_ctx.force
                && !walk_ctx.tracked.contains(&child_rel)
                && walk_ctx.matcher.is_ignored(&child_rel, false)
            {
                continue;
            }
            out.push(child_rel);
        }
    }
    if let Some(saved) = saved_rules {
        walk_ctx.matcher.truncate_rules(saved);
    }
}

/// Builds the relative path and directory flag for one `DirEntry`.
fn describe_dir_child(prefix: &str, entry: &fs::DirEntry) -> Option<(String, String, bool)> {
    let name = entry.file_name().to_string_lossy().into_owned();
    let file_type = entry.file_type().ok()?;
    let is_dir = file_type.is_dir() && !file_type.is_symlink();
    let child_rel = if prefix.is_empty() {
        name.clone()
    } else {
        format!("{prefix}/{name}")
    };
    Some((name, child_rel, is_dir))
}

/// Reports whether any tracked path lives inside `dir_rel` via $O(\log T)$ prefix binary search.
fn has_tracked_under(tracked: &BTreeSet<String>, dir_rel: &str) -> bool {
    let prefix = format!("{dir_rel}/");
    tracked
        .range(prefix.clone()..)
        .next()
        .is_some_and(|first| first.starts_with(&prefix))
}

/// Hashes one working-tree file, writes its blob to the ODB, and updates `index_map`.
fn stage_single_file(
    s_ctx: &StageContext<'_>,
    rel_path: &str,
    index_map: &mut BTreeMap<String, IndexEntry>,
) {
    match prepare_staged_entry(s_ctx, rel_path, index_map.get(rel_path)) {
        Ok(Some(entry)) => {
            index_map.insert(entry.path.clone(), entry);
        }
        Ok(None) => {}
        Err(err) => fail_fatal(err),
    }
}

/// Pure parallelizable staging step: stats, filters, hashes, and writes one blob without
/// mutating `index_map`, returning `Ok(None)` when the stat cache proves the file unchanged.
fn prepare_staged_entry(
    s_ctx: &StageContext<'_>,
    rel_path: &str,
    previous: Option<&IndexEntry>,
) -> Result<Option<IndexEntry>, String> {
    let full_path = plan_worktree_path(s_ctx.view.work_root(), rel_path)
        .map_err(|detail| detail.to_string())?;
    let metadata = fs::symlink_metadata(&full_path)
        .map_err(|err| format!("unable to stat '{rel_path}': {err}"))?;
    let previous_mode = previous.map_or(FileMode::RegularFile, |entry| entry.mode);
    let mode = worktree_mode(
        &metadata,
        previous_mode,
        s_ctx.view.config().trust_executable_bit(),
    );
    if let Some(prev) = previous {
        let fs_mtime = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()));
        if prev.stage == IndexStage::Normal
            && prev.mode == mode
            && stat_cache_matches_nanos(prev, metadata.len(), fs_mtime, s_ctx.index_timestamp)
            && (s_ctx.odb.has_object(&prev.oid) || s_ctx.view.odb_router().contains(&prev.oid))
        {
            return Ok(None);
        }
    }
    let previous_oid = previous.map(|entry| &entry.oid);
    let payload = s_ctx
        .view
        .worktree_payload(rel_path, mode, previous_oid, s_ctx.attributes)
        .map_err(|err| format!("unable to read '{rel_path}': {err}"))?;
    let blob_oid = s_ctx
        .odb
        .write_object_nosync(OBJ_BLOB, &payload)
        .map_err(|err| format!("unable to write blob for '{rel_path}': {err}"))?;
    let stat = worktree_stat(&full_path, payload.len() as u64);
    Ok(Some(IndexEntry {
        path: rel_path.to_string(),
        mode,
        oid: blob_oid,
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
    }))
}

/// Parsed options for `taxis rm`.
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

/// Persists `index_map` into native `INDX` (or linked `index.txi`).
pub(crate) fn persist_index_state(git_dir: &Path, index_map: &BTreeMap<String, IndexEntry>) {
    let entries: Vec<IndexEntry> = index_map.values().cloned().collect();
    save_staging_index(git_dir, &entries);
}

/// Normalizes a CLI pathspec to forward slashes and strips leading `./` or trailing `/`.
pub(crate) fn normalize_rel_spec(raw: &str) -> String {
    let forward = raw.replace('\\', "/");
    let stripped = forward.strip_prefix("./").unwrap_or(&forward);
    if stripped == "." {
        String::new()
    } else {
        stripped.trim_matches('/').to_string()
    }
}

/// Rewrites every pathspec in `options` to be work-root relative.
fn rebase_pathspecs_to_root(
    view: &RepoView,
    mut options: AddOptions,
) -> Result<AddOptions, String> {
    options.pathspecs = rebase_specs_to_root(view, &options.pathspecs)?;
    Ok(options)
}

/// Rewrites a list of command-line paths to be work-root relative.
///
/// Applied uniformly by `add`, `rm`, `mv` and `restore` because all four resolve their arguments the
/// same way Git does: against the caller's directory. Doing it in one place keeps the four commands
/// from drifting apart, which is how the subdirectory defect survived in three of them after the
/// first was fixed.
pub(crate) fn rebase_specs_to_root(
    view: &RepoView,
    specs: &[String],
) -> Result<Vec<String>, String> {
    specs
        .iter()
        .map(|spec| rebase_spec_against_work_root(view, spec))
        .collect()
}

/// Rewrites a command-line path into a path relative to the repository root.
///
/// Delegates to the library implementation so the arithmetic has exactly one definition and the
/// unit tests exercise the code the commands actually run.
fn rebase_spec_against_work_root(view: &RepoView, raw: &str) -> Result<String, String> {
    let cwd = std::env::current_dir().map_err(|err| format!("resolve working directory: {err}"))?;
    fractal_git::pathspec::spec_relative_to_root(view.work_root(), &cwd, raw)
}

/// Reports whether `rel_path` matches any pathspec in `specs` (empty `specs` matches everything).
pub(crate) fn matches_any_pathspec(rel_path: &str, specs: &[String]) -> bool {
    if specs.is_empty() {
        return true;
    }
    specs.iter().any(|spec| path_matches_spec(rel_path, spec))
}

/// Reports whether `rel_path` equals `spec` or lives inside directory `spec`.
pub(crate) fn path_matches_spec(rel_path: &str, spec: &str) -> bool {
    if spec.is_empty() || rel_path == spec {
        return true;
    }
    rel_path
        .strip_prefix(spec)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn fail_unknown_short_option(cmd: &str, ch: char) -> ! {
    fail_usage(format!("{cmd}: unknown option '-{ch}'"))
}

fn fail_unmatched_pathspec(spec: &str) -> ! {
    fail_fatal(format!("pathspec '{spec}' did not match any files"))
}

fn fail_rm_non_recursive(spec: &str) -> ! {
    fail_fatal(format!("not removing '{spec}' recursively without -r"))
}
