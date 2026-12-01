//! Module: taxis_cmd::commit_staging — Staged Snapshot, Hook Blobs & Materialization
//! File Path: src/bin/taxis_cmd/commit_staging.rs
//! Architecture Role: Helper submodule for `taxis commit` encapsulating staged index delta
//!   collection, hook-audit blob extraction, active HEAD resolution, and commit/tree materialization.
//! Dependencies & Triggers: Loaded as a private submodule of `src/bin/taxis_cmd/commit.rs`.
//! Responsibilities: Gather staged paths/blobs under strict size budgets and materialize amend,
//!   direct-index, or working-tree commit objects.
//! Exit Semantics & Design Rationale:
//!   - Isolates index/ODB read-and-materialize machinery from commit governance dispatch so
//!     `commit.rs` stays concise and under the ELOC budget.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard

use std::path::Path;

use fg_core::models::IndexStage;
use fg_storage::commit_materializer::write_commit_objects_with_parents;
use fractal_git::RefStore;
use fractal_git::{CommitMaterializationRequest, DiskRefStore, FractalRef, GitSignature, LooseOdb};

use super::super::commit_amend::{materialize_amend_commit, AmendMaterializeSpec, AmendState};
use super::super::commit_identity::human_email;
use super::super::commit_ops::*;
use super::super::common::{fail_io, find_all_arg_values, CliContext};

pub(crate) struct StagedSnapshot {
    pub(crate) files: Vec<String>,
    pub(crate) staged_index: Option<super::super::native_index::StagingIndex>,
    pub(crate) active_head: Option<String>,
}

pub(crate) fn collect_staged_snapshot(
    ctx: &CliContext,
    repo_view: Option<&super::super::repo_view::RepoView>,
) -> StagedSnapshot {
    let declared = find_all_arg_values(&ctx.args, &["--add"]);
    let loaded_index = match repo_view {
        Some(view) => view.index().ok().flatten(),
        None => super::super::native_index::StagingIndex::load(&ctx.git_dir)
            .ok()
            .flatten(),
    };
    let active_head = resolve_active_head_ref(&ctx.git_dir, repo_view);
    let stage_zero: Vec<&fg_index::IndexEntry> = loaded_index
        .as_ref()
        .map(|idx| idx.entries_at_stage(IndexStage::Normal).collect())
        .unwrap_or_default();

    let head_tree_opt = repo_view
        .and_then(|v| {
            let (_, oid) = v.effective_head_commit().ok().flatten()?;
            Some((v, oid))
        })
        .and_then(|(v, oid)| super::super::tree_view::flatten_commit_tree(v, &oid).ok());
    let delta_opt = head_tree_opt
        .as_ref()
        .map(|head_tree| diff_index_entries_against_tree(&stage_zero, head_tree));

    let files = if !declared.is_empty() {
        let mut merged: std::collections::BTreeSet<String> = match delta_opt {
            Some(delta) => delta.into_iter().collect(),
            None => stage_zero.iter().map(|e| e.path.clone()).collect(),
        };
        merged.extend(declared.into_iter().map(str::to_owned));
        merged.into_iter().collect()
    } else if !stage_zero.is_empty() {
        match delta_opt {
            Some(delta) => delta,
            None => stage_zero.iter().map(|e| e.path.clone()).collect(),
        }
    } else if let Some(delta) = delta_opt {
        delta
    } else {
        vec![DEFAULT_COMMIT_FILE.to_string()]
    };

    StagedSnapshot {
        files,
        staged_index: loaded_index,
        active_head,
    }
}

fn diff_index_entries_against_tree(
    stage_zero: &[&fg_index::IndexEntry],
    head_tree: &std::collections::BTreeMap<String, super::super::tree_view::TreeEntry>,
) -> Vec<String> {
    let staged_paths: std::collections::BTreeSet<&str> =
        stage_zero.iter().map(|entry| entry.path.as_str()).collect();
    stage_zero
        .iter()
        .filter_map(|entry| match head_tree.get(&entry.path) {
            Some(te) if te.oid == entry.oid && te.mode == entry.mode => None,
            _ => Some(entry.path.clone()),
        })
        .chain(
            head_tree
                .keys()
                .filter(|path| !staged_paths.contains(path.as_str()))
                .cloned(),
        )
        .collect()
}

/// Resolves the symbolic reference currently pointed to by HEAD.
pub(crate) fn resolve_active_head_ref(
    git_dir: &Path,
    repo_view: Option<&super::super::repo_view::RepoView>,
) -> Option<String> {
    if let Some(view) = repo_view {
        return view.head_symbolic_ref().ok().flatten();
    }
    DiskRefStore::new(git_dir)
        .read_symbolic_ref("HEAD")
        .ok()
        .flatten()
}

/// Materializes blobs, trees, the commit object, and the advanced reference.
pub(crate) fn materialize_staged_files(
    ctx: &CliContext,
    staged_files: &[String],
    message: &str,
    human_author: Option<&str>,
    actor_meta: (&str, &str, bool),
    target_and_amend: (&FractalRef, Option<&AmendState>),
    cached: (
        Option<&super::super::repo_view::RepoView>,
        Option<&super::super::native_index::StagingIndex>,
        Option<&str>,
    ),
) -> fractal_git::MaterializedCommit {
    let (agent_id, cell_id, reset_author) = actor_meta;
    let (target_ref, amend_state) = target_and_amend;
    let (repo_view, cached_index, active_head) = cached;
    let timestamp_sec = chrono::Utc::now().timestamp();
    let author = match human_author {
        Some(human_name) => GitSignature::new(human_name, human_email(human_name), timestamp_sec),
        None => GitSignature::for_agent(agent_id, cell_id, timestamp_sec),
    };
    let committer = author.clone();

    let work_root = super::super::repo_view::resolve_work_root(&ctx.git_dir);
    let target_ref_name = target_ref.to_git_ref();
    let odb = LooseOdb::new(&ctx.git_dir);
    let ref_store = DiskRefStore::new(&ctx.git_dir);
    if target_ref_name.starts_with("refs/fractal/cell/")
        && ref_store.get_ref(&target_ref_name).ok().flatten().is_none()
    {
        if let Some(head_ref) = active_head {
            if let Ok(Some(trunk_oid)) = ref_store.get_ref(head_ref) {
                if let Err(seed_err) = ref_store.update_ref(&target_ref_name, &trunk_oid, None) {
                    fail_io("seed cell ref from active HEAD", seed_err);
                }
            }
        }
    }
    let merge_heads = read_merge_heads(&ctx.git_dir);
    let declared_files = find_all_arg_values(&ctx.args, &["--add"]);
    let has_direct_index = declared_files.is_empty()
        && (cached_index.is_some_and(|idx| !idx.entries().is_empty())
            || repo_view.is_some_and(|v| v.effective_head_commit().ok().flatten().is_some()));

    if let Some(state) = amend_state {
        materialize_amend_commit(
            ctx,
            &AmendMaterializeSpec {
                odb: &odb,
                state,
                git_dir: &ctx.git_dir,
                declared_files: &declared_files,
                staged_files,
                work_root: &work_root,
                repo_view,
                cached_index,
                message,
                author_override: &author,
                committer: &committer,
                reset_author,
            },
        )
    } else if has_direct_index {
        materialize_from_git_index(
            ctx,
            &odb,
            &GitIndexCommitParams {
                ref_store: &ref_store,
                git_dir: &ctx.git_dir,
                cached_index,
                repo_view,
                message,
                author: &author,
                committer: &committer,
                target_ref: &target_ref_name,
                merge_heads: &merge_heads,
            },
        )
    } else {
        let request = CommitMaterializationRequest {
            files: staged_files.to_vec(),
            work_root: work_root.clone(),
            message: message.to_string(),
            author,
            target_ref: target_ref_name.clone(),
        };
        match write_commit_objects_with_parents(&odb, &ref_store, &request, &merge_heads) {
            Ok(written) => written,
            Err(materialize_err) => fail_io("materialize commit", materialize_err),
        }
    }
}
