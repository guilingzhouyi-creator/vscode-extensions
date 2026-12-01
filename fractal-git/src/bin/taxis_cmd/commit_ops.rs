//! Module: taxis_cmd::commit_ops — Post-Commit Operations and Index Synchronization
//! File Path: src/bin/taxis_cmd/commit_ops.rs
//! Architecture Role: Handles write-ahead logging (WAL), index synchronization, block-level
//!   provenance recording, project lease updates, and console result reporting.
//! Dependencies & Triggers: Dispatched by `taxis_cmd::commit` upon successful materialization.
//! Responsibilities: WAL transaction completion, container updates, and lease tracking.
//! Exit Semantics & Design Rationale:
//!   - Isolates file and state mutations following object writing away from commit dispatching.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-STO-001`: Storage layer crash safety guard
//! - `FGT-GAT-001`: Gate and authority validation guard

use std::fs;
use std::path::Path;

use fg_core::models::{current_unix_seconds, FileMode, IndexStage, LeaseStatus, Oid};
use fg_index::IndexEntry;
use fg_native::sections::indx::{IndexEntry as NativeIndexEntry, StatCache};
use fg_object::borrowed::GitCommitRef;
use fg_storage::commit_materializer::{
    write_index_commit_objects_with_parents, IndexCommitRequest,
};
use fg_topology::project_store::DiskProjectStore;
use fractal_git::constants::cli::CliTag;
use fractal_git::{
    ActorIdentity, BlockProvenanceEntry, BlockProvenanceParams, DiskProvenanceStore, DiskRefStore,
    FractalRef, GitSignature, LooseOdb, RefStore, TaxisPolicy, ValidatedCommitWitness, WalJournal,
    WalRecord,
};

use super::checkout::worktree_stat;
use super::common::{fail_io, find_all_arg_values, print_json, reject, CliContext};
use super::container_transaction::{apply_commit_in_txn, run_container_txn, CommitContainerPatch};
use super::workflow_state::read_merge_heads as read_workflow_merge_heads;

/// Path handed to the tree builder when the caller supplies no `--file` flag.
pub(crate) const DEFAULT_COMMIT_FILE: &str = "README.md";

/// Opens the commit WAL journal and appends a `BeginTx` entry, failing closed on I/O error.
pub(crate) fn open_and_begin_commit_wal(git_dir: &Path, tx_id: &str) -> Option<WalJournal> {
    let wal_path = git_dir.join("journal/commit.wal");
    let wal = match WalJournal::open(&wal_path) {
        Ok(journal) => journal,
        Err(err) => reject(
            CliTag::ERROR,
            format!("open commit WAL '{}': {err}", wal_path.display()),
        ),
    };
    if let Err(err) = wal.append(&WalRecord::BeginTx {
        tx_id: tx_id.to_string(),
        timestamp_ms: current_unix_seconds() as i64 * 1000,
    }) {
        reject(CliTag::ERROR, format!("append WAL BeginTx: {err}"));
    }
    Some(wal)
}

/// Builds the updated native `INDX` section for `--add`/`--file` commits and records WAL `StageFile`s.
pub(crate) fn prepare_committed_native_index(
    ctx: &CliContext,
    tx: (&str, Option<&WalJournal>),
    materialized: (&[String], &[Oid], &[FileMode]),
    cached_index: Option<&super::native_index::StagingIndex>,
    repo_view: Option<&super::repo_view::RepoView>,
    base_indx: &fg_native::IndxSection,
) -> Option<fg_native::IndxSection> {
    let (tx_id, wal) = tx;
    let (staged_files, blob_oids, modes) = materialized;
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let declared_files = find_all_arg_values(&ctx.args, &["--file", "--add"]);
    let used_direct_index = declared_files.is_empty()
        && (cached_index.is_some_and(|idx| !idx.entries().is_empty())
            || repo_view.is_some_and(|v| v.effective_head_commit().ok().flatten().is_some()));
    if used_direct_index {
        return None;
    }
    let mut index_entry_map = std::collections::BTreeMap::new();
    if let Some(existing_index) = cached_index {
        for entry in existing_index.entries() {
            index_entry_map.insert(entry.path.clone(), entry.clone());
        }
    }
    let mut native_indx = base_indx.clone();
    upsert_staged_entries_after_commit(
        (&work_root, tx_id, wal),
        (staged_files, blob_oids, modes),
        (&mut index_entry_map, &mut native_indx),
    );
    Some(native_indx)
}

/// Synchronizes a linked worktree's isolated `HEAD` (when detached) and `index.txi` after commit.
pub(crate) fn sync_linked_commit_state(
    ctx: &CliContext,
    tx: (&str, Option<&WalJournal>),
    materialized: (&[String], &[Oid], &[FileMode]),
    cached_index: Option<&super::native_index::StagingIndex>,
    repo_view: Option<&super::repo_view::RepoView>,
    detached_commit: Option<Oid>,
) {
    if let Some(oid) = detached_commit {
        let ref_store = DiskRefStore::new(&ctx.git_dir);
        if let Err(err) = ref_store.update_head_detached(&oid) {
            reject(
                CliTag::ERROR,
                format!("advance linked detached HEAD: {err}"),
            );
        }
    }
    let view_index;
    let existing = match cached_index {
        Some(idx) => Some(idx.clone()),
        None => match repo_view.and_then(|v| v.index().ok().flatten()) {
            Some(idx) => Some(idx),
            None => {
                view_index = super::native_index::StagingIndex::load(&ctx.git_dir)
                    .ok()
                    .flatten();
                view_index
            }
        },
    };
    let base_indx = existing
        .as_ref()
        .and_then(|idx| super::native_index::StagingIndex::to_native_section(idx.entries()).ok())
        .unwrap_or_default();
    if let Some(updated_indx) = prepare_committed_native_index(
        ctx,
        tx,
        materialized,
        existing.as_ref(),
        repo_view,
        &base_indx,
    ) {
        let updated = super::native_index::StagingIndex::from_native_section(&updated_indx);
        if let Err(err) =
            super::native_index::StagingIndex::save_atomic(&ctx.git_dir, updated.entries())
        {
            fail_io("update linked staging index", err);
        }
    }
    if let Err(err) = super::workflow_state::mutate_wkfl_section(
        &ctx.git_dir,
        super::workflow_state::clear_merge_and_transplant_wkfl,
    ) {
        fail_io("clear linked workflow state after commit", err);
    }
}

/// Appends WAL `UpdateRef` and `CommitTx` records and checkpoints the WAL journal.
pub(crate) fn finalize_commit_wal(
    tx_id: &str,
    wal: Option<&WalJournal>,
    target_ref: &FractalRef,
    commit_oid: Oid,
) {
    if let Some(w) = wal {
        let final_records = [
            WalRecord::UpdateRef {
                tx_id: tx_id.to_string(),
                git_ref: target_ref.to_git_ref(),
                new_oid: commit_oid,
            },
            WalRecord::CommitTx {
                tx_id: tx_id.to_string(),
                commit_oid,
            },
        ];
        if let Err(err) = w.append_batch(&final_records) {
            reject(CliTag::ERROR, format!("append WAL finalize batch: {err}"));
        }
        if let Err(err) = w.checkpoint() {
            reject(CliTag::ERROR, format!("checkpoint commit WAL: {err}"));
        }
    }
}

/// Parameters shared between strict and normal native container commit finalization.
pub(crate) struct NativeCommitTxnRequest<'a> {
    pub(crate) sync_ctx: &'a CliContext,
    pub(crate) tx_id: &'a str,
    pub(crate) wal: Option<&'a WalJournal>,
    pub(crate) target_ref: &'a FractalRef,
    pub(crate) target_git_ref: &'a str,
    pub(crate) active_head_sync: Option<&'a str>,
    pub(crate) commit_oid: Oid,
    pub(crate) detached_head: bool,
    pub(crate) is_linked: bool,
    pub(crate) actor_name: &'a str,
    pub(crate) description: String,
    pub(crate) staged_files: &'a [String],
    pub(crate) blob_oids: &'a [Oid],
    pub(crate) modes: &'a [FileMode],
    pub(crate) cached_index: Option<&'a super::native_index::StagingIndex>,
    pub(crate) repo_view: Option<&'a super::repo_view::RepoView>,
}

/// Atomically commits `REFS`, `HEAD`, `INDX`, and `OPLG` inside `.taxis/repo.txc`, then syncs
/// linked-worktree sidecars and finalizes the commit WAL.
pub(crate) fn finalize_native_commit_txn(req: NativeCommitTxnRequest<'_>) {
    let NativeCommitTxnRequest {
        sync_ctx,
        tx_id,
        wal,
        target_ref,
        target_git_ref,
        active_head_sync,
        commit_oid,
        detached_head,
        is_linked,
        actor_name,
        description,
        staged_files,
        blob_oids,
        modes,
        cached_index,
        repo_view,
    } = req;
    if let Err(err) = run_container_txn(&sync_ctx.git_dir, |txn| {
        let replacement_indx = if is_linked {
            None
        } else {
            let base_indx = txn.indx()?.clone();
            prepare_committed_native_index(
                sync_ctx,
                (tx_id, wal),
                (staged_files, blob_oids, modes),
                cached_index,
                repo_view,
                &base_indx,
            )
        };
        let outcome = apply_commit_in_txn(
            txn,
            CommitContainerPatch {
                target_ref: target_git_ref,
                commit_oid,
                active_head_sync,
                detached_head,
                linked_worktree: is_linked,
                bypass_audit_ref: None,
                replacement_indx,
                actor: actor_name,
                description,
            },
        );
        Ok(match outcome {
            Ok(()) => fg_native::MutationOutcome::Commit(Ok(())),
            Err(detail) => fg_native::MutationOutcome::Unchanged(Err(detail)),
        })
    }) {
        fail_io("finalize commit container transaction", err);
    }
    if is_linked {
        sync_linked_commit_state(
            sync_ctx,
            (tx_id, wal),
            (staged_files, blob_oids, modes),
            cached_index,
            repo_view,
            detached_head.then_some(commit_oid),
        );
    }
    finalize_commit_wal(tx_id, wal, target_ref, commit_oid);
}

/// Inserts newly materialized staged files into the staging map and native index section.
pub(crate) fn upsert_staged_entries_after_commit(
    env_ctx: (&Path, &str, Option<&WalJournal>),
    staged_data: (&[String], &[Oid], &[FileMode]),
    targets: (
        &mut std::collections::BTreeMap<String, IndexEntry>,
        &mut fg_native::IndxSection,
    ),
) {
    let (work_root, tx_id, wal) = env_ctx;
    let (staged_files, blob_oids, modes) = staged_data;
    let (index_entry_map, native_indx) = targets;
    let mut wal_batch = if wal.is_some() {
        Vec::with_capacity(staged_files.len())
    } else {
        Vec::new()
    };

    for (i, path) in staged_files.iter().enumerate() {
        let blob_oid = blob_oids.get(i).copied().unwrap_or(Oid::ZERO);
        let full_path = work_root.join(path);
        let stat = worktree_stat(&full_path, 0);
        let mode = modes.get(i).copied().unwrap_or(FileMode::RegularFile);

        if wal.is_some() {
            push_stage_file_wal_record(&mut wal_batch, tx_id, (path, blob_oid));
        }

        index_entry_map.insert(
            path.clone(),
            IndexEntry {
                path: path.clone(),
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
            },
        );
        if let Err(err) = native_indx.upsert(NativeIndexEntry {
            path: path.clone(),
            mode,
            oid: blob_oid,
            stage: IndexStage::Normal,
            stat: StatCache {
                size: stat.size,
                mtime_secs: stat.mtime_seconds,
                mtime_nanos: stat.mtime_nanos,
                ctime_secs: stat.ctime_seconds,
                ctime_nanos: stat.ctime_nanos,
                dev: stat.dev,
                ino: stat.ino,
                uid: 0,
                gid: 0,
            },
            flags: 0,
        }) {
            reject_upsert_native_index_err(path, &err);
        }
    }

    if let Some(w) = wal {
        if !wal_batch.is_empty() {
            if let Err(err) = w.append_batch(&wal_batch) {
                reject(CliTag::ERROR, format!("append WAL StageFile batch: {err}"));
            }
        }
    }
}

fn push_stage_file_wal_record(batch: &mut Vec<WalRecord>, tx_id: &str, entry: (&str, Oid)) {
    let (path, oid) = entry;
    batch.push(WalRecord::StageFile {
        tx_id: tx_id.to_owned(),
        path: path.to_owned(),
        oid,
    });
}

#[cold]
fn reject_upsert_native_index_err(path: &str, err: &dyn std::fmt::Display) -> ! {
    reject(
        CliTag::ERROR,
        format!("upsert native index entry '{path}': {err}"),
    );
}

/// Reads every pending `MERGE_HEAD` parent recorded by the three-way merge path.
pub(crate) fn read_merge_heads(git_dir: &Path) -> Vec<Oid> {
    match read_workflow_merge_heads(git_dir) {
        Ok(heads) => heads,
        Err(detail) => reject(CliTag::ERROR, detail),
    }
}

/// Outputs commit creation results as JSON or human-readable text.
pub(crate) fn output_commit_result(
    ctx: &CliContext,
    commit_oid: &fractal_git::Oid,
    tree_oid: &fractal_git::Oid,
    policy: &TaxisPolicy,
    actor: &ActorIdentity,
    witness: &ValidatedCommitWitness,
    staged_files: &[String],
) {
    if ctx.json_mode {
        let commit_payload = serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "status": "committed",
            "commit_oid": commit_oid.to_hex(),
            "tree_oid": tree_oid.to_hex(),
            "files": staged_files,
            "policy": policy.name,
            "commit_type": witness.commit_type,
            "scope": witness.scope,
            "is_human": actor.is_human(),
            "actor": actor.display_name(),
        });
        print_json(&commit_payload);
    } else {
        println!(
            "{} Created atomic commit {}",
            CliTag::COMMIT_OK,
            commit_oid.to_hex()
        );
        println!("  Tree   : {}", tree_oid.to_hex());
        println!("  Files  : {:?}", staged_files);
        println!("  Policy : {} (Rust-Grade Strict)", policy.name);
        println!(
            "  Actor  : {} (Human: {})",
            actor.display_name(),
            actor.is_human()
        );
        println!(
            "  Type   : {}{}",
            witness.commit_type,
            witness
                .scope
                .as_ref()
                .map(|scope_val| format!("({})", scope_val))
                .unwrap_or_default()
        );
    }
}

/// Records mechanical block-level provenance with host nanosecond physical timestamps.
pub(crate) fn record_block_provenance(
    ctx: &CliContext,
    materialized: &fractal_git::MaterializedCommit,
    staged_files: &[String],
    agent_id: &str,
    cell_id: &str,
) {
    let physical_timestamp_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|dur| dur.as_nanos() as u64)
        .unwrap_or(0);

    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let mut entries = Vec::with_capacity(staged_files.len());
    let base_commit = materialized.parent_oid.unwrap_or(Oid::ZERO);

    for (i, file_path) in staged_files.iter().enumerate() {
        let blob_oid = materialized.blob_oids.get(i).copied().unwrap_or(Oid::ZERO);
        let full_path = work_root.join(file_path);
        let line_count = if let Ok(content) = fs::read_to_string(&full_path) {
            content.lines().count().max(1) as u32
        } else {
            1
        };

        entries.push(build_provenance_entry(
            file_path,
            (blob_oid, line_count, base_commit),
            (physical_timestamp_ns, agent_id, cell_id),
        ));
    }

    let common_dir = super::repo_view_locate::resolve_common_dir(&ctx.git_dir);
    let store = DiskProvenanceStore::new(&common_dir);
    let _ = store.record_batch(entries);
}

fn build_provenance_entry(
    file_path: &str,
    target_meta: (Oid, u32, Oid),
    actor_meta: (u64, &str, &str),
) -> BlockProvenanceEntry {
    let (blob_oid, line_count, base_commit) = target_meta;
    let (physical_timestamp_ns, agent_id, cell_id) = actor_meta;
    BlockProvenanceEntry::new(BlockProvenanceParams {
        file_path: file_path.to_owned(),
        block_id: format!("{file_path}:root"),
        line_span: (1, line_count),
        block_hash: blob_oid,
        physical_timestamp_ns,
        ccd_generation: 1,
        agent_uid: agent_id.to_owned(),
        cell_id: cell_id.to_owned(),
        base_commit,
    })
}

/// Asserts that all staged files belong to active controlled projects and no TTL lease has expired.
#[cfg(feature = "archive")]
pub(crate) fn verify_project_lease_authorization(git_dir: &Path, staged_files: &[String]) {
    let _ = verify_project_lease_authorization_cached(git_dir, staged_files);
}

/// Verifies project lease authorization and returns the resolved affected project IDs for reuse.
pub(crate) fn verify_project_lease_authorization_cached(
    git_dir: &Path,
    staged_files: &[String],
) -> Vec<String> {
    let now_secs = current_unix_seconds() as u64;
    let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
    let store = DiskProjectStore::new(&common_dir);
    let work_root = super::repo_view::resolve_work_root(&common_dir);

    let cache = match store.load_or_discover(Some(&work_root), now_secs) {
        Ok(loaded_cache) => loaded_cache,
        Err(err) => reject(
            CliTag::AUTHORITY_BREACH,
            format!("project lease store unavailable or corrupted: {err}"),
        ),
    };

    let files_to_check: Vec<&str> = if staged_files.is_empty() {
        vec![DEFAULT_COMMIT_FILE]
    } else {
        staged_files.iter().map(|path| path.as_str()).collect()
    };

    let affected_projects = store.resolve_affected_projects(&cache, &files_to_check);
    for project_id in &affected_projects {
        if let Some(lease) = cache.get(project_id) {
            if lease.status == LeaseStatus::Frozen || lease.is_expired(now_secs) {
                reject_expired_project_lease(project_id);
            }
        }
    }
    affected_projects
}

#[cold]
fn reject_expired_project_lease(project_id: &str) -> ! {
    reject(
        CliTag::AUTHORITY_BREACH,
        format!(
            "Commit authorization locked: TTL lease expired for project '{project_id}'. All human and agent commits are frozen. Run 'taxis project renew {project_id}' to unfreeze."
        ),
    );
}

/// Touches already-resolved project leases without re-scanning the workspace.
pub(crate) fn touch_affected_project_ids(git_dir: &Path, affected_projects: &[String]) {
    if affected_projects.is_empty() {
        return;
    }
    let now_secs = current_unix_seconds() as u64;
    let common_dir = super::repo_view_locate::resolve_common_dir(git_dir);
    let store = DiskProjectStore::new(&common_dir);
    for project_id in affected_projects {
        let _ = store.touch_project(project_id, now_secs);
    }
}

/// Parameter bundle for materializing a commit directly from the staged index.
pub(crate) struct GitIndexCommitParams<'a> {
    pub(crate) ref_store: &'a DiskRefStore,
    pub(crate) git_dir: &'a Path,
    pub(crate) cached_index: Option<&'a super::native_index::StagingIndex>,
    pub(crate) repo_view: Option<&'a super::repo_view::RepoView>,
    pub(crate) message: &'a str,
    pub(crate) author: &'a GitSignature,
    pub(crate) committer: &'a GitSignature,
    pub(crate) target_ref: &'a str,
    pub(crate) merge_heads: &'a [Oid],
}

/// Materializes a commit directly from `repo.txc` `INDX` entries (`write_index_commit_objects_with_parents`).
pub(crate) fn materialize_from_git_index(
    ctx: &CliContext,
    odb: &LooseOdb,
    params: &GitIndexCommitParams<'_>,
) -> fractal_git::MaterializedCommit {
    let cow_index;
    let owned_index;
    let loaded = match params.cached_index {
        Some(idx) => idx,
        None => {
            if let Some(view_idx) = params.repo_view.and_then(|v| v.index_cow().ok().flatten()) {
                cow_index = view_idx;
                &*cow_index
            } else {
                owned_index = match super::native_index::StagingIndex::load(params.git_dir) {
                    Ok(Some(idx)) => idx,
                    Ok(None) => super::native_index::StagingIndex::empty(),
                    Err(err) => fail_io("load staging index", err),
                };
                &owned_index
            }
        }
    };
    let entries: Vec<(String, FileMode, Oid)> = loaded
        .entries()
        .iter()
        .filter(|entry| entry.stage == IndexStage::Normal)
        .map(|entry| (entry.path.clone(), entry.mode, entry.oid))
        .collect();
    let entries_empty = entries.is_empty();
    let allow_empty = ctx.args.iter().any(|arg| arg == "--allow-empty");
    let request = IndexCommitRequest {
        entries,
        message: params.message.to_string(),
        author: params.author.clone(),
        committer: params.committer.clone(),
        target_ref: params.target_ref.to_string(),
    };
    let written = match write_index_commit_objects_with_parents(
        odb,
        params.ref_store,
        &request,
        params.merge_heads,
    ) {
        Ok(materialized) => materialized,
        Err(err) => fail_io("materialize index commit", err),
    };
    if !allow_empty
        && params.merge_heads.is_empty()
        && is_unchanged_commit(ctx, params.repo_view, &written, entries_empty)
    {
        reject(CliTag::ERROR, "nothing to commit, working tree clean");
    }
    written
}

/// Reports whether the newly built tree is identical to the parent commit's tree.
fn is_unchanged_commit(
    ctx: &CliContext,
    repo_view: Option<&super::repo_view::RepoView>,
    materialized: &fractal_git::MaterializedCommit,
    index_is_empty: bool,
) -> bool {
    let Some(parent_oid) = materialized.parent_oid else {
        return index_is_empty;
    };
    let owned_view;
    let view_ref = match repo_view {
        Some(v) => Some(v),
        None => {
            owned_view = super::repo_view::RepoView::open(ctx).ok();
            owned_view.as_ref()
        }
    };
    if let Some(view) = view_ref {
        if let Ok(parent_obj) = view.object(&parent_oid) {
            if let Ok(commit_ref) = GitCommitRef::parse(&parent_obj.payload) {
                return *commit_ref.tree_oid() == materialized.tree_oid;
            }
        }
    }
    false
}

/// Typed context for dispatching commits over the persistent Taxis daemon fast path.
pub(crate) struct DaemonFastCommitCtx<'a> {
    pub(crate) flags: &'a super::commit_flags::CommitCliFlags<'a>,
    pub(crate) has_bypass: bool,
    pub(crate) repo_view: Option<&'a super::repo_view::RepoView>,
    pub(crate) target_ref: &'a FractalRef,
    pub(crate) final_message: &'a str,
    pub(crate) human_author: Option<&'a str>,
    pub(crate) agent_id: &'a str,
    pub(crate) cell_id: &'a str,
    pub(crate) git_native_default: bool,
    pub(crate) policy: &'a TaxisPolicy,
    pub(crate) actor: &'a ActorIdentity,
    pub(crate) witness: &'a ValidatedCommitWitness,
    pub(crate) staged_files: &'a [String],
    pub(crate) affected_projects: &'a [String],
    pub(crate) audited_turnover: Option<f64>,
}

/// Attempts zero-overhead commit forwarding through the warm persistent daemon.
pub(crate) fn try_commit_via_daemon_fast_path(
    ctx: &CliContext,
    fast: &DaemonFastCommitCtx<'_>,
) -> bool {
    if fast.flags.amend
        || fast.has_bypass
        || ctx.args.iter().any(|arg| arg == "--allow-empty")
        || !find_all_arg_values(&ctx.args, &["--file", "--add"]).is_empty()
    {
        return false;
    }
    let parent_oids = resolve_daemon_commit_parents(&ctx.git_dir, fast.repo_view, fast.target_ref);
    let signer = resolve_commit_committer(
        ctx,
        fast.git_native_default,
        fast.human_author,
        fast.agent_id,
        fast.cell_id,
        fast.repo_view,
    );
    let Some(receipt) = super::daemon_cli_bridge::try_forward_commit(
        ctx,
        fast.target_ref,
        &parent_oids,
        fast.final_message,
        (&signer.name, &signer.email),
    ) else {
        return false;
    };
    let (Some(commit_hex), Some(tree_hex)) = (&receipt.commit_oid, &receipt.tree_oid) else {
        return false;
    };
    let (Ok(commit_oid), Ok(tree_oid)) = (Oid::from_hex(commit_hex), Oid::from_hex(tree_hex))
    else {
        return false;
    };
    touch_affected_project_ids(&ctx.git_dir, fast.affected_projects);
    if let Some(turnover) = fast.audited_turnover {
        let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
        super::gate_slice::append_admission_ledger_sample(&work_root, &commit_oid, turnover);
    }
    if ctx.json_mode {
        print_json(&serde_json::json!({
            "engine": "taxis",
            "ok": true,
            "status": "committed",
            "commit_oid": commit_oid.to_hex(),
            "tree_oid": tree_oid.to_hex(),
            "files": fast.staged_files,
            "policy": fast.policy.name,
            "commit_type": fast.witness.commit_type,
            "scope": fast.witness.scope,
            "is_human": fast.actor.is_human(),
            "actor": fast.actor.display_name(),
            "daemon_forwarded": true,
            "cache_hit": receipt.cache_hit,
            "cache_generation": receipt.cache_generation,
        }));
    } else {
        output_commit_result(
            ctx,
            &commit_oid,
            &tree_oid,
            fast.policy,
            fast.actor,
            fast.witness,
            fast.staged_files,
        );
    }
    true
}

fn resolve_daemon_commit_parents(
    git_dir: &Path,
    repo_view: Option<&super::repo_view::RepoView>,
    target_ref: &FractalRef,
) -> Vec<String> {
    let ref_store = DiskRefStore::new(git_dir);
    if let Ok(Some(tip)) = ref_store.get_ref(&target_ref.to_git_ref()) {
        return vec![tip.to_hex()];
    }
    repo_view
        .and_then(|v| v.effective_head_commit().ok().flatten())
        .map(|(_, oid)| vec![oid.to_hex()])
        .unwrap_or_default()
}

/// Resolves the committer signature used for commit headers and `--signoff`.
pub(crate) fn resolve_commit_committer(
    ctx: &CliContext,
    git_native_default: bool,
    human_author: Option<&str>,
    agent_id: &str,
    cell_id: &str,
    repo_view: Option<&super::repo_view::RepoView>,
) -> GitSignature {
    let timestamp_sec = chrono::Utc::now().timestamp();
    if git_native_default {
        if let Some(view) = repo_view {
            return super::index_plumbing::resolve_git_signature(
                view,
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL",
                "GIT_COMMITTER_DATE",
            );
        }
        if let Ok(view) = super::repo_view::RepoView::open(ctx) {
            return super::index_plumbing::resolve_git_signature(
                &view,
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL",
                "GIT_COMMITTER_DATE",
            );
        }
        return GitSignature::new("Taxis User", "taxis@local", current_unix_seconds());
    }
    match human_author {
        Some(human_name) => GitSignature::new(
            human_name,
            super::commit_identity::human_email(human_name),
            timestamp_sec,
        ),
        None => GitSignature::for_agent(agent_id, cell_id, timestamp_sec),
    }
}

/// Resolves author signature from Git environment variables or `.git/config`.
pub(crate) fn resolve_git_native_signature(
    ctx: &CliContext,
    repo_view: Option<&super::repo_view::RepoView>,
) -> GitSignature {
    if let Some(view) = repo_view {
        return super::index_plumbing::resolve_git_signature(
            view,
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_AUTHOR_DATE",
        );
    }
    if let Ok(view) = super::repo_view::RepoView::open(ctx) {
        return super::index_plumbing::resolve_git_signature(
            &view,
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_AUTHOR_DATE",
        );
    }
    GitSignature::new("Taxis User", "taxis@local", current_unix_seconds())
}
