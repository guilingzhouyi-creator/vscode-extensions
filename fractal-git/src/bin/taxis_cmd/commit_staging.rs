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

pub(super) struct HookBlobRequest<'a> {
    pub(super) ctx: &'a CliContext,
    pub(super) work_root: &'a Path,
    pub(super) repo_view: Option<&'a super::super::repo_view::RepoView>,
    pub(super) cached_index: Option<&'a super::super::native_index::StagingIndex>,
    pub(super) declared_add: &'a [&'a str],
    pub(super) strict_source_blobs: bool,
}

fn find_stage_zero_entry<'a>(
    entries: &'a [fg_index::IndexEntry],
    path: &str,
) -> Option<&'a fg_index::IndexEntry> {
    let pos = entries.partition_point(|entry| entry.path.as_str() < path);
    entries[pos..]
        .iter()
        .take_while(|entry| entry.path.as_str() == path)
        .find(|entry| entry.stage == IndexStage::Normal)
}

pub(super) fn collect_staged_hook_blobs(
    staged_files: &[String],
    req: &HookBlobRequest<'_>,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>, String> {
    const MAX_HOOK_BLOB_BYTES: usize = 2 * 1024 * 1024;
    const MAX_TOTAL_HOOK_BYTES: usize = 64 * 1024 * 1024;
    let mut blobs = std::collections::BTreeMap::new();
    let mut total_bytes: usize = 0;
    let index_entries: &[fg_index::IndexEntry] = req
        .cached_index
        .map_or(&[], super::super::native_index::StagingIndex::entries);
    let fallback_odb = LooseOdb::new(&req.ctx.git_dir);
    let vault_bundle = super::super::pipeline_hooks::load_vault_hook_bundle(&req.ctx.git_dir);
    let hygiene_caps = vault_bundle
        .hygiene
        .unwrap_or_else(|| fg_core::models::HygieneProfile::Strict.default_capabilities());

    for path in staged_files {
        insert_single_staged_blob(
            path,
            (
                index_entries,
                req,
                &fallback_odb,
                (&vault_bundle.taxonomy, hygiene_caps),
                (MAX_HOOK_BLOB_BYTES, MAX_TOTAL_HOOK_BYTES),
            ),
            (&mut blobs, &mut total_bytes),
        )?;
    }
    Ok(blobs)
}

type HookBlobLookup<'a> = (
    &'a [fg_index::IndexEntry],
    &'a HookBlobRequest<'a>,
    &'a LooseOdb,
    (
        &'a fg_core::models::FileTaxonomyPolicy,
        fg_core::models::HygieneCapabilities,
    ),
    (usize, usize),
);

fn insert_single_staged_blob(
    path: &str,
    lookup: HookBlobLookup<'_>,
    state: (&mut std::collections::BTreeMap<String, Vec<u8>>, &mut usize),
) -> Result<(), String> {
    let (index_entries, req, fallback_odb, (taxonomy, hygiene_caps), (max_bytes, max_total_bytes)) =
        lookup;
    let (out, total_bytes) = state;
    let must_inspect = req.strict_source_blobs
        && fg_gate::auto_audit_hook::is_auditable_or_secret_path_with(path, taxonomy, hygiene_caps);

    if let Some(entry) = find_stage_zero_entry(index_entries, path) {
        if !matches!(
            entry.mode,
            fg_core::models::FileMode::RegularFile | fg_core::models::FileMode::ExecutableFile
        ) {
            return Ok(());
        }
        if let Some(bytes) = read_odb_blob_checked(
            (path, must_inspect),
            (req.repo_view, fallback_odb, &entry.oid),
            max_bytes,
        )? {
            push_hook_blob(
                (path, must_inspect),
                bytes,
                (out, total_bytes, max_total_bytes),
            )?;
        }
        return Ok(());
    }

    let from_worktree = req.declared_add.contains(&path)
        || (req.cached_index.is_none() && path == DEFAULT_COMMIT_FILE);
    if !from_worktree {
        return Ok(());
    }
    if let Ok(full_path) = fg_core::safe_join(req.work_root, path) {
        if let Ok(meta) = std::fs::symlink_metadata(&full_path) {
            if meta.is_file() {
                if meta.len() > max_bytes as u64 {
                    if must_inspect {
                        return Err(format!(
                            "FGT-POL-001: staged auditable/config file '{path}' ({} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance",
                            meta.len()
                        ));
                    }
                    return Ok(());
                }
                if let Ok(bytes) = std::fs::read(&full_path) {
                    push_hook_blob(
                        (path, must_inspect),
                        bytes,
                        (out, total_bytes, max_total_bytes),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn push_hook_blob(
    path_and_strict: (&str, bool),
    bytes: Vec<u8>,
    state: (
        &mut std::collections::BTreeMap<String, Vec<u8>>,
        &mut usize,
        usize,
    ),
) -> Result<(), String> {
    let (path, must_inspect) = path_and_strict;
    let (out, total_bytes, max_total_bytes) = state;
    let next_total = total_bytes.saturating_add(bytes.len());
    if next_total > max_total_bytes {
        if must_inspect {
            return Err(format!(
                "FGT-POL-001: cumulative staged hook payload exceeds {max_total_bytes} B limit on '{path}' under Strict governance"
            ));
        }
        return Ok(());
    }
    *total_bytes = next_total;
    out.insert(path.to_owned(), bytes);
    Ok(())
}

fn read_odb_blob_checked(
    path_and_strict: (&str, bool),
    store_and_oid: (
        Option<&super::super::repo_view::RepoView>,
        &LooseOdb,
        &fractal_git::Oid,
    ),
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, String> {
    let (path, must_inspect) = path_and_strict;
    let (repo_view, fallback_odb, oid) = store_and_oid;
    if let Some(view) = repo_view {
        if let Ok(Some(sz)) = view.object_size(oid) {
            if sz > max_bytes as u64 {
                if must_inspect {
                    return Err(format!(
                        "FGT-POL-001: staged auditable/config file '{path}' ({sz} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance"
                    ));
                }
                return Ok(None);
            }
        }
        if let Ok(Some((_, shared))) = view.object_shared(oid) {
            if shared.len() > max_bytes {
                if must_inspect {
                    return Err(format!(
                        "FGT-POL-001: staged auditable/config file '{path}' ({} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance",
                        shared.len()
                    ));
                }
                return Ok(None);
            }
            return Ok(Some(shared.as_ref().to_vec()));
        }
    }
    if let Ok(raw) = fg_core::traits::OdbStore::read_object(fallback_odb, oid) {
        if let Ok((_, body)) = fg_core::models::parse_loose_header(&raw) {
            if body.len() > max_bytes {
                if must_inspect {
                    return Err(format!(
                        "FGT-POL-001: staged auditable/config file '{path}' ({} B) exceeds hook inspection limit ({max_bytes} B) under Strict governance",
                        body.len()
                    ));
                }
                return Ok(None);
            }
            return Ok(Some(body.to_vec()));
        }
    }
    Ok(None)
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
