//! Module: taxis_cmd::merge_finish — Conflict Materialization & Merge Lineage Finalization
//! File Path: src/bin/taxis_cmd/merge_finish.rs
//! Architecture Role: Finalizes conflicted three-way merges by populating DIRC stages 1/2/3,
//!   rendering conflict markers according to active presentation mode, writing `MERGE_HEAD`/
//!   `MERGE_MSG`, emitting agent conflict slices, and recording clean merge lineage operations.
//! Dependencies & Triggers: Invoked by `taxis_cmd::merge`.
//! Responsibilities: Multi-stage conflict indexing, conflict payload rendering, agent slice
//!   reporting, and OperationGraph / lineage ledger persistence for completed merges.
//! Exit Semantics & Design Rationale:
//!   - Preflights every conflict target path inside the worktree jail before mutating files or index.
//!   - Preserves Git-compatible `MERGE_HEAD`/`MERGE_MSG` metadata while supporting algebraic mode.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard
//! - `FGT-ALG-001`: Algorithmic three-way tree equivalence guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use fg_algorithms::merge::{ConflictEntry, TextThreeWayMerge};
use fg_core::models::{ConflictPresentationMode, FileMode, IndexStage, Oid};
use fg_index::IndexEntry;
use fg_topology::conflict_tree::{ConflictSlice, ConflictTreeManager};
use fractal_git::constants::cli::CliTag;

use super::checkout::update_dirc_index;
use super::common::{fail_io, print_json, reject, CliContext};
use super::container_transaction::run_container_txn;
use super::merge::MergeOptions;
use super::merge_lineage::{record_merge_lineage, MergeLineageContext};
use super::native_index::StagingIndex;
use super::operation::{record_head_operation, HeadOperationSpec};
use super::repo_view::RepoView;
use super::tree_view::TreeEntry;
use super::workflow_state::{has_native_container, set_merge_wkfl, write_merge_state_fallback};

/// Context parameter object for completing a conflicted merge.
pub(super) struct ConflictedMergeContext<'a> {
    pub(super) view: &'a RepoView,
    pub(super) opts: &'a MergeOptions,
    pub(super) base_files: &'a BTreeMap<String, TreeEntry>,
    pub(super) ours_files: &'a BTreeMap<String, TreeEntry>,
    pub(super) theirs_files: &'a BTreeMap<String, TreeEntry>,
    pub(super) theirs_commit: Oid,
    pub(super) conflict_mode: ConflictPresentationMode,
    pub(super) ctx: &'a CliContext,
}

/// Renders conflict markers and populates DIRC multi-stage index slots.
pub(super) fn finish_conflicted_merge(
    c_ctx: &ConflictedMergeContext<'_>,
    merged_tree: &BTreeMap<String, Oid>,
    conflicts: &[ConflictEntry],
) {
    let mut index_entries = Vec::new();

    // 1. Stage non-conflicting merged files as normal stage 0
    for (path, oid) in merged_tree {
        let mode = c_ctx
            .theirs_files
            .get(path)
            .or_else(|| c_ctx.ours_files.get(path))
            .map(|e| e.mode)
            .unwrap_or(FileMode::RegularFile);

        index_entries.push(IndexEntry {
            path: path.clone(),
            mode,
            oid: *oid,
            stage: IndexStage::Normal,
            size: 0,
            mtime_seconds: 0,
            mtime_nanos: 0,
            assume_valid: false,
            skip_worktree: false,
            intent_to_add: false,
        });
    }

    // Preflight all conflict target paths before writing conflict markers or mutating the index.
    for conflict in conflicts {
        if let Err(err) = fg_core::safe_join(c_ctx.view.work_root(), &conflict.path) {
            reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}"));
        }
    }
    let lease_paths: Vec<&str> = merged_tree
        .keys()
        .map(String::as_str)
        .chain(conflicts.iter().map(|c| c.path.as_str()))
        .collect();
    super::blackboard::assert_blackboard_paths_permitted(c_ctx.view.git_dir(), &lease_paths);

    // 2. Stage conflicting files with stage 1, 2, 3 and write conflict markers
    for conflict in conflicts {
        println!("Auto-merging {}", conflict.path);
        println!("CONFLICT (content): Merge conflict in {}", conflict.path);

        push_conflict_stage_entries(c_ctx, conflict, &mut index_entries);

        let base_payload = conflict
            .base_oid
            .and_then(|oid| c_ctx.view.blob_payload(&oid).ok())
            .unwrap_or_default();
        let ours_payload = conflict
            .ours_oid
            .and_then(|oid| c_ctx.view.blob_payload(&oid).ok())
            .unwrap_or_default();
        let theirs_payload = conflict
            .theirs_oid
            .and_then(|oid| c_ctx.view.blob_payload(&oid).ok())
            .unwrap_or_default();

        let marker_bytes = render_conflict_file_payload(
            c_ctx.conflict_mode,
            (&base_payload, &ours_payload, &theirs_payload),
            (
                &c_ctx.opts.target,
                conflict.ours_oid.is_some(),
                conflict.theirs_oid.is_some(),
            ),
        );

        let target_path = fg_core::safe_join(c_ctx.view.work_root(), &conflict.path)
            .unwrap_or_else(|err| reject_conflict_path_err(&err));
        if let Some(parent) = target_path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                fail_conflict_parent_dir(parent, err);
            }
        }
        if let Err(err) = fs::write(&target_path, marker_bytes) {
            fail_conflict_write(&conflict.path, err);
        }
    }

    let agent_slices = build_agent_conflict_slices(conflicts, c_ctx);

    let merge_msg = format!(
        "Merge branch '{}'\n\n# Conflicts:\n#\t{}\n",
        c_ctx.opts.target,
        conflicts
            .iter()
            .map(|c| c.path.as_str())
            .collect::<Vec<_>>()
            .join("\n#\t")
    );
    if has_native_container(c_ctx.view.git_dir()) {
        if let Err(err) = run_container_txn(c_ctx.view.git_dir(), |txn| {
            let section = match StagingIndex::to_native_section(&index_entries) {
                Ok(s) => s,
                Err(detail) => {
                    return Ok(fg_native::MutationOutcome::Unchanged(Err(
                        detail.to_string()
                    )))
                }
            };
            *txn.indx_mut()? = section;
            set_merge_wkfl(txn.wkfl_mut()?, &[c_ctx.theirs_commit], &merge_msg);
            Ok(fg_native::MutationOutcome::Commit(Ok(())))
        }) {
            fail_io("persist conflicted merge state", err);
        }
    } else {
        update_dirc_index(c_ctx.view.git_dir(), &index_entries);
        write_merge_state_fallback(c_ctx.view.git_dir(), &[c_ctx.theirs_commit], &merge_msg);
    }

    if c_ctx.ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "operation": "merge",
            "status": "conflicted",
            "conflict_mode": c_ctx.conflict_mode.as_str(),
            "conflict_count": conflicts.len(),
            "conflicts": conflicts.iter().map(|c| &c.path).collect::<Vec<_>>(),
            "conflict_slices": agent_slices,
        }));
    } else if c_ctx.conflict_mode == ConflictPresentationMode::AgentAlgebraic {
        println!("Automatic merge failed; recorded unmerged conflict slices while keeping files clean.\nMode: agent-algebraic (files left compilable). Use 'taxis diff' or 'taxis status' to inspect.");
    } else {
        println!("Automatic merge failed; fix conflicts and then commit the result.");
    }

    std::process::exit(1);
}

/// Appends stage 1/2/3 `IndexEntry` slots for one conflicting file.
fn push_conflict_stage_entries(
    c_ctx: &ConflictedMergeContext<'_>,
    conflict: &ConflictEntry,
    index_entries: &mut Vec<IndexEntry>,
) {
    let default_mode = c_ctx
        .ours_files
        .get(&conflict.path)
        .or_else(|| c_ctx.theirs_files.get(&conflict.path))
        .map(|e| e.mode)
        .unwrap_or(FileMode::RegularFile);

    let stages = [
        (conflict.base_oid, c_ctx.base_files, IndexStage::Base),
        (conflict.ours_oid, c_ctx.ours_files, IndexStage::Ours),
        (conflict.theirs_oid, c_ctx.theirs_files, IndexStage::Theirs),
    ];
    for (oid_opt, files_map, stage) in stages {
        if let Some(oid) = oid_opt {
            let mode = files_map
                .get(&conflict.path)
                .map(|e| e.mode)
                .unwrap_or(default_mode);
            index_entries.push(IndexEntry {
                path: conflict.path.clone(),
                mode,
                oid,
                stage,
                size: 0,
                mtime_seconds: 0,
                mtime_nanos: 0,
                assume_valid: false,
                skip_worktree: false,
                intent_to_add: false,
            });
        }
    }
}

/// Renders file content according to active conflict mode.
fn render_conflict_file_payload(
    mode: ConflictPresentationMode,
    payloads: (&[u8], &[u8], &[u8]),
    target_and_presence: (&str, bool, bool),
) -> Vec<u8> {
    let (base, ours, theirs) = payloads;
    let (target_label, has_ours, has_theirs) = target_and_presence;
    match mode {
        ConflictPresentationMode::AgentAlgebraic => {
            if has_ours {
                ours.to_vec()
            } else if has_theirs {
                theirs.to_vec()
            } else {
                Vec::new()
            }
        }
        ConflictPresentationMode::GitCompat => {
            if has_ours && has_theirs {
                TextThreeWayMerge::merge(base, ours, theirs, "HEAD", target_label).content
            } else if has_ours {
                ours.to_vec()
            } else if has_theirs {
                theirs.to_vec()
            } else {
                Vec::new()
            }
        }
        ConflictPresentationMode::Diff3 => {
            if has_ours && has_theirs {
                ConflictTreeManager::render_diff3(base, ours, theirs, "HEAD", "base", target_label)
            } else if has_ours {
                ours.to_vec()
            } else if has_theirs {
                theirs.to_vec()
            } else {
                Vec::new()
            }
        }
    }
}

/// Builds structured agent conflict slice reports for all unmerged paths.
fn build_agent_conflict_slices(
    conflicts: &[ConflictEntry],
    c_ctx: &ConflictedMergeContext<'_>,
) -> Vec<fg_topology::conflict_tree::AgentConflictSliceReport> {
    let mut slices = Vec::with_capacity(conflicts.len());
    for c in conflicts {
        let ours_len = c
            .ours_oid
            .and_then(|oid| c_ctx.view.blob_payload(&oid).ok())
            .map(|b| b.len())
            .unwrap_or(0);
        let theirs_len = c
            .theirs_oid
            .and_then(|oid| c_ctx.view.blob_payload(&oid).ok())
            .map(|b| b.len())
            .unwrap_or(0);
        let mode = c_ctx
            .ours_files
            .get(&c.path)
            .or_else(|| c_ctx.theirs_files.get(&c.path))
            .map(|e| e.mode)
            .unwrap_or(FileMode::RegularFile);
        slices.push(
            ConflictSlice::new(c.path.clone(), mode, c.base_oid, c.ours_oid, c.theirs_oid)
                .to_agent_report(ours_len, theirs_len),
        );
    }
    slices
}

/// Records merge operation to OperationGraph and cryptographic lineage ledger.
pub(super) fn record_merge_operation(
    view: &RepoView,
    merged_commit: Oid,
    target: &str,
    branch_name: Option<&str>,
) {
    record_head_operation(HeadOperationSpec {
        git_dir: view.git_dir(),
        head_oid: merged_commit,
        branch_or_ref: branch_name,
        actor: "operator",
        command: "merge",
        description: format!("merge: {target}"),
    });
    record_merge_lineage(
        view,
        &MergeLineageContext {
            source_raw: target,
            dest_branch: branch_name,
            merged_commit,
        },
    );
}

#[cold]
fn reject_conflict_path_err(err: &dyn std::fmt::Display) -> ! {
    reject(CliTag::ERROR, format!("[PATH_ESCAPE] {err}"))
}

#[cold]
fn fail_conflict_parent_dir(parent: &Path, err: impl std::fmt::Display) -> ! {
    fail_io(
        format!("create conflict parent directory '{}'", parent.display()),
        err,
    )
}

#[cold]
fn fail_conflict_write(path: &str, err: impl std::fmt::Display) -> ! {
    fail_io(format!("write conflict markers '{path}'"), err)
}
