//! Module: taxis_cmd::apply — Unified Diff Patch Application
//! File Path: src/bin/taxis_cmd/apply.rs
//! Architecture Role: Implements `git apply`, applying unified diffs to worktree and/or index.
//! Dependencies & Triggers: Dispatched by `taxis apply`, called by `taxis am`.
//! Responsibilities: Parse unified diff patches and hunks, perform context matching,
//!   execute dry-run `--check`, render `--stat`, and mutate worktree and staged index.
//! Exit Semantics & Design Rationale:
//!   - Exits 0 on successful application or `--check` pass.
//!   - Exits 1 with diagnostic on patch mismatch or hunk conflict.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-ALG-001`: Unified patch generation and application

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{FileMode, IndexStage};
use fg_index::IndexEntry;
use fg_storage::LooseOdb;
use fractal_git::OdbStore;

use super::common::{fail_fatal, fail_usage, CliContext};
use super::repo_view::RepoView;

/// Options for `taxis apply`.
#[derive(Debug, Clone)]
pub struct ApplyOptions {
    pub stat_only: bool,
    pub numstat: bool,
    pub check_only: bool,
    pub cached: bool,
    pub index: bool,
    pub reverse: bool,
    pub strip_leading: usize,
    pub files: Vec<String>,
}

pub use super::patch_parser::{parse_unified_diff, DiffHunk, FilePatch, HunkLine};

/// Dispatches `taxis apply`.
pub fn handle_apply(ctx: &CliContext) {
    let opts = parse_apply_args(&ctx.args);
    let view = RepoView::open_or_exit(ctx);
    let policy_floor = fg_gate::PolicyFloor::resolve(view.git_dir());
    if let Err(err) = policy_floor.assert_healthy() {
        super::common::reject(
            fractal_git::constants::cli::CliTag::COMMIT_GOVERNANCE_FAIL,
            format!("{err}"),
        );
    }

    let patch_bytes = match load_patch_payload(&opts.files) {
        Ok(b) => b,
        Err(err) => fail_fatal(err),
    };

    let patches = match parse_unified_diff(&patch_bytes, opts.strip_leading, opts.reverse) {
        Ok(p) => p,
        Err(err) => fail_fatal(err),
    };

    if opts.stat_only || opts.numstat {
        render_apply_stats(&patches, opts.numstat);
        return;
    }

    if let Err(err) = preflight_raw_patch_headers(
        view.work_root(),
        &patch_bytes,
        opts.strip_leading,
        patches.is_empty(),
    ) {
        eprintln!("{err}");
        std::process::exit(1);
    }

    if let Err(err) = execute_apply(&view, &patches, &opts) {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

/// Parses CLI flags for `apply`.
fn parse_apply_args(args: &[String]) -> ApplyOptions {
    let mut opts = ApplyOptions {
        stat_only: false,
        numstat: false,
        check_only: false,
        cached: false,
        index: false,
        reverse: false,
        strip_leading: 1,
        files: Vec::new(),
    };

    let mut raw_files: Vec<&str> = Vec::new();
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        match arg {
            "--stat" => opts.stat_only = true,
            "--numstat" => opts.numstat = true,
            "--check" => opts.check_only = true,
            "--cached" => opts.cached = true,
            "--index" => opts.index = true,
            "-R" | "--reverse" => opts.reverse = true,
            other if other.starts_with("-p") => {
                let num_str = other.strip_prefix("-p").unwrap_or("1");
                opts.strip_leading = num_str.parse().unwrap_or(1);
            }
            other if other.starts_with('-') && other != "-" => {
                fail_usage(format!("apply: unsupported option '{other}'"));
            }
            file => raw_files.push(file),
        }
        cursor += 1;
    }

    opts.files = raw_files.into_iter().map(str::to_owned).collect();
    opts
}

/// Reads patch bytes from stdin or specified files.
fn load_patch_payload(files: &[String]) -> FractalResult<Vec<u8>> {
    if files.is_empty() || (files.len() == 1 && files[0] == "-") {
        let mut buf = Vec::new();
        io::stdin()
            .read_to_end(&mut buf)
            .map_err(|e| FractalError::ObjectCodec(format!("reading stdin patch failed: {e}")))?;
        return Ok(buf);
    }

    let mut combined = Vec::new();
    for path_str in files {
        let bytes = fs::read(path_str).map_err(|e| {
            FractalError::ObjectCodec(format!("could not read patch file '{path_str}': {e}"))
        })?;
        combined.extend_from_slice(&bytes);
        if !combined.ends_with(b"\n") {
            combined.push(b'\n');
        }
    }
    Ok(combined)
}

/// Validates a single patch-relative path under `work_root`, rejecting traversal, symlinks, and
/// `.git`/`.taxis` metadata paths case-insensitively.
fn resolve_patch_target_path(work_root: &Path, rel_path: &str) -> Result<PathBuf, String> {
    let first = rel_path.split(['/', '\\']).next().unwrap_or("");
    let trimmed_head = first.trim_end_matches('.');
    if trimmed_head.eq_ignore_ascii_case(".git") || trimmed_head.eq_ignore_ascii_case(".taxis") {
        return Err(format!(
            "[PATH_ESCAPE] patch target '{rel_path}' cannot modify repository metadata"
        ));
    }
    let joined =
        fg_core::safe_join(work_root, rel_path).map_err(|err| format!("[PATH_ESCAPE] {err}"))?;
    verify_no_symlink_escape(work_root, &joined, rel_path)?;
    Ok(joined)
}

fn verify_no_symlink_escape(work_root: &Path, joined: &Path, rel_path: &str) -> Result<(), String> {
    let canon_root = std::fs::canonicalize(work_root)
        .map_err(|err| format!("[PATH_ESCAPE] canonicalize worktree root: {err}"))?;
    let rel = joined
        .strip_prefix(work_root)
        .map_err(|_| format!("[PATH_ESCAPE] '{rel_path}' escapes worktree root"))?;
    let mut cursor = work_root.to_path_buf();
    for component in rel.components() {
        cursor.push(component);
        match std::fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || std::fs::read_link(&cursor).is_ok() {
                    return Err(format!(
                        "[PATH_ESCAPE] patch target '{rel_path}' traverses or targets a symlink"
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(format!("[PATH_ESCAPE] stat '{rel_path}': {err}")),
        }
    }
    let mut ancestor = joined.parent();
    while let Some(dir) = ancestor {
        if dir.exists() {
            let canon_anc = std::fs::canonicalize(dir)
                .map_err(|err| format!("[PATH_ESCAPE] canonicalize '{rel_path}': {err}"))?;
            if !canon_anc.starts_with(&canon_root) {
                return Err(format!(
                    "[PATH_ESCAPE] patch target '{rel_path}' resolves outside worktree root"
                ));
            }
            break;
        }
        ancestor = dir.parent();
    }
    Ok(())
}

/// Validates raw `diff --git`, `---`, and `+++` headers before `parse_unified_diff` drops orphan stanzas.
pub(crate) fn preflight_raw_patch_headers(
    work_root: &Path,
    patch_bytes: &[u8],
    strip_leading: usize,
    parsed_empty: bool,
) -> Result<(), String> {
    let text = String::from_utf8_lossy(patch_bytes);
    let mut saw_header = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            saw_header = true;
            for token in rest.split_whitespace().take(2) {
                let stripped = super::patch_parser::strip_path_prefix(token, strip_leading);
                resolve_patch_target_path(work_root, &stripped)?;
            }
            continue;
        }
        let header_target = line
            .strip_prefix("--- ")
            .or_else(|| line.strip_prefix("+++ "));
        if let Some(rest) = header_target {
            saw_header = true;
            let raw_path = rest.split('\t').next().unwrap_or("").trim();
            if raw_path != "/dev/null" {
                let stripped = super::patch_parser::strip_path_prefix(raw_path, strip_leading);
                resolve_patch_target_path(work_root, &stripped)?;
            }
        }
    }
    if parsed_empty && saw_header {
        return Err("patch contains file headers that produced no valid patch stanza".to_string());
    }
    Ok(())
}

/// Validates every old/new path across a patch batch before any filesystem mutation occurs.
pub(crate) fn preflight_patch_paths(work_root: &Path, patches: &[FilePatch]) -> Result<(), String> {
    for patch in patches {
        if let Some(old_path) = patch.old_path.as_deref() {
            resolve_patch_target_path(work_root, old_path)?;
        }
        if let Some(new_path) = patch.new_path.as_deref() {
            resolve_patch_target_path(work_root, new_path)?;
        }
        if patch.old_path.is_none() && patch.new_path.is_none() {
            return Err("patch specifies neither old nor new path".to_string());
        }
    }
    Ok(())
}

/// Executes patch application in dry-run or write mode.
pub fn execute_apply(
    view: &RepoView,
    patches: &[FilePatch],
    opts: &ApplyOptions,
) -> Result<(), String> {
    preflight_patch_paths(view.work_root(), patches)?;
    if !opts.check_only {
        let mut patch_paths: Vec<&str> = Vec::new();
        for patch in patches {
            if let Some(old_path) = patch.old_path.as_deref() {
                patch_paths.push(old_path);
            }
            if let Some(new_path) = patch.new_path.as_deref() {
                patch_paths.push(new_path);
            }
        }
        super::blackboard::assert_blackboard_paths_permitted(view.git_dir(), &patch_paths);
    }

    let odb = LooseOdb::new(view.git_dir());
    let mut staged_entries = match view.index() {
        Ok(Some(idx)) => idx.entries().to_vec(),
        Ok(None) => Vec::new(),
        Err(err) => return Err(format!("failed reading index: {err}")),
    };

    for patch in patches {
        apply_single_file_patch(view, patch, (opts, &odb, &mut staged_entries))?;
    }

    if (opts.cached || opts.index) && !opts.check_only {
        staged_entries.sort_by(|a, b| a.path.cmp(&b.path));
        super::native_index::StagingIndex::save_atomic(view.git_dir(), &staged_entries)
            .map_err(|e| format!("failed updating index: {e}"))?;
    }

    Ok(())
}

/// Applies one file patch to the worktree and/or staged index.
fn apply_single_file_patch(
    view: &RepoView,
    patch: &FilePatch,
    state: (&ApplyOptions, &LooseOdb, &mut Vec<IndexEntry>),
) -> Result<(), String> {
    let (opts, odb, staged_entries) = state;
    if let Some(old_path) = patch.old_path.as_deref() {
        resolve_patch_target_path(view.work_root(), old_path)?;
    }
    let target_path = patch
        .new_path
        .as_deref()
        .or(patch.old_path.as_deref())
        .ok_or_else(|| "patch specifies neither old nor new path".to_string())?;
    let disk_path = resolve_patch_target_path(view.work_root(), target_path)?;

    if patch.is_deleted {
        if !opts.cached && disk_path.exists() && !opts.check_only {
            fs::remove_file(&disk_path)
                .map_err(|e| format!("could not remove '{target_path}': {e}"))?;
        }
        if (opts.cached || opts.index) && !opts.check_only {
            staged_entries.retain(|e| e.path != target_path);
        }
        return Ok(());
    }

    let existing_content =
        read_apply_target_content(view, (target_path, &disk_path), (opts, staged_entries))?;
    let new_content = apply_hunks_to_content(&existing_content, &patch.hunks, target_path)?;
    if opts.check_only {
        return Ok(());
    }

    if !opts.cached {
        if let Some(parent) = disk_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("could not create directory for '{target_path}': {e}"))?;
        }
        fs::write(&disk_path, new_content.as_bytes())
            .map_err(|e| format!("could not write to '{target_path}': {e}"))?;
    }

    if opts.cached || opts.index {
        let blob_oid = odb
            .write_object("blob", new_content.as_bytes())
            .map_err(|e| format!("ODB write failed: {e}"))?;
        staged_entries.retain(|e| e.path != target_path);
        staged_entries.push(IndexEntry {
            path: target_path.to_string(),
            mode: FileMode::RegularFile,
            oid: blob_oid,
            stage: IndexStage::Normal,
            size: new_content.len() as u64,
            mtime_seconds: 0,
            mtime_nanos: 0,
            ctime_seconds: 0,
            ctime_nanos: 0,
            dev: 0,
            ino: 0,
            assume_valid: false,
            skip_worktree: false,
            intent_to_add: false,
        });
    }
    Ok(())
}

/// Reads existing file content from either the staged index (`--cached`) or the working tree.
fn read_apply_target_content(
    view: &RepoView,
    target: (&str, &std::path::Path),
    state: (&ApplyOptions, &[IndexEntry]),
) -> Result<String, String> {
    let (target_path, disk_path) = target;
    let (opts, staged_entries) = state;
    if opts.cached {
        return Ok(staged_entries
            .iter()
            .find(|e| e.path == target_path)
            .and_then(|e| view.object(&e.oid).ok())
            .map(|o| String::from_utf8_lossy(&o.payload).into_owned())
            .unwrap_or_default());
    }
    if disk_path.exists() {
        fs::read_to_string(disk_path).map_err(|e| format!("cannot read '{target_path}': {e}"))
    } else {
        Ok(String::new())
    }
}

/// Applies parsed hunks to a string text.
pub fn apply_hunks_to_content(
    original: &str,
    hunks: &[DiffHunk],
    path_for_err: &str,
) -> Result<String, String> {
    if hunks.is_empty() {
        return Ok(original.to_string());
    }

    let orig_lines: Vec<&str> = if original.is_empty() {
        Vec::new()
    } else {
        original.lines().collect()
    };

    let mut result_lines = orig_lines.clone();
    let mut line_offset: isize = 0;
    let mut hunk_deletions = Vec::new();
    let mut hunk_additions = Vec::new();
    let mut hunk_contexts = Vec::new();

    for hunk in hunks {
        let expected_idx = (hunk.old_start as isize - 1 + line_offset).max(0) as usize;

        hunk_deletions.clear();
        hunk_additions.clear();
        hunk_contexts.clear();

        for line in &hunk.lines {
            match line {
                HunkLine::Context(c) => {
                    hunk_contexts.push(c.as_str());
                    hunk_additions.push(c.as_str());
                    hunk_deletions.push(c.as_str());
                }
                HunkLine::Deletion(d) => hunk_deletions.push(d.as_str()),
                HunkLine::Addition(a) => hunk_additions.push(a.as_str()),
            }
        }

        let del_len = hunk_deletions.len();
        let add_len = hunk_additions.len();

        let mut matched_idx = None;
        if expected_idx + del_len <= result_lines.len() {
            let slice = &result_lines[expected_idx..expected_idx + del_len];
            if slice == hunk_deletions.as_slice() {
                matched_idx = Some(expected_idx);
            }
        }

        if matched_idx.is_none() {
            if let Some(max_candidate) = result_lines.len().checked_sub(del_len) {
                for candidate in 0..=max_candidate {
                    if &result_lines[candidate..candidate + del_len] == hunk_deletions.as_slice() {
                        matched_idx = Some(candidate);
                        break;
                    }
                }
            }
        }

        let match_pos =
            matched_idx.ok_or_else(|| format_patch_failed_error(path_for_err, hunk.old_start))?;

        result_lines.splice(
            match_pos..match_pos + del_len,
            hunk_additions.iter().copied(),
        );

        line_offset += (add_len as isize) - (del_len as isize);
    }

    let mut final_text = result_lines.join("\n");
    if original.ends_with('\n') || (original.is_empty() && !final_text.is_empty()) {
        final_text.push('\n');
    }
    Ok(final_text)
}

/// Formats a git-compatible patch rejection message outside hunk application loops.
fn format_patch_failed_error(path: &str, old_start: usize) -> String {
    format!("error: patch failed: {path}:{old_start}\nerror: {path}: patch does not apply")
}

/// Renders diff statistics for `apply --stat` and `apply --numstat`.
fn render_apply_stats(patches: &[FilePatch], numstat: bool) {
    for patch in patches {
        let path = patch
            .new_path
            .as_deref()
            .or(patch.old_path.as_deref())
            .unwrap_or("unknown");

        let mut adds = 0;
        let mut dels = 0;
        for hunk in &patch.hunks {
            for line in &hunk.lines {
                match line {
                    HunkLine::Addition(_) => adds += 1,
                    HunkLine::Deletion(_) => dels += 1,
                    HunkLine::Context(_) => {}
                }
            }
        }

        if numstat {
            println!("{adds}\t{dels}\t{path}");
        } else {
            let total = adds + dels;
            let pluses = "+".repeat(adds.min(50));
            let minuses = "-".repeat(dels.min(50));
            println!(" {path:<30} | {total:>4} {pluses}{minuses}");
        }
    }
}
