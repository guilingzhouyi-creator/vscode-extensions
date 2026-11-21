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
use fg_index::{write_dirc_v2, IndexEntry};
use fg_native::sections::indx::{IndexEntry as NativeIndexEntry, StatCache};
use fg_native::sections::refs::RefRecord;
use fg_native::RepoDocument;
use fg_object::borrowed::GitCommitRef;
use fg_storage::commit_materializer::{
    write_index_commit_objects_with_parents, IndexCommitRequest,
};
use fg_topology::project_store::DiskProjectStore;
use fractal_git::constants::cli::CliTag;
use fractal_git::{
    ActorIdentity, BlockProvenanceEntry, BlockProvenanceParams, DiskProvenanceStore, DiskRefStore,
    FractalRef, GitSignature, LooseOdb, TaxisPolicy, ValidatedCommitWitness, WalJournal, WalRecord,
};

use super::checkout::worktree_stat;
use super::common::{fail_io, find_all_arg_values, find_arg_value, print_json, reject, CliContext};
use super::operation::{record_head_operation, HeadOperationSpec};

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

/// Synchronizes `.taxis/index`, native container `doc.indx`/`doc.refs`, and WAL records.
#[allow(dead_code)]
pub(crate) fn sync_committed_index_and_container(
    ctx: &CliContext,
    tx: (&str, Option<&WalJournal>, &FractalRef),
    materialized: (&[String], Oid, &[Oid], &[FileMode]),
) {
    sync_committed_index_and_container_cached(ctx, tx, materialized, None, None);
}

/// Synchronizes `.taxis/index`, native container `doc.indx`/`doc.refs`, and WAL records,
/// reusing already-loaded index and container snapshots when provided.
pub(crate) fn sync_committed_index_and_container_cached(
    ctx: &CliContext,
    tx: (&str, Option<&WalJournal>, &FractalRef),
    materialized: (&[String], Oid, &[Oid], &[FileMode]),
    cached_index: Option<&fg_index::GitIndex>,
    cached_doc: Option<RepoDocument>,
) {
    let (tx_id, wal, target_ref) = tx;
    let (staged_files, commit_oid, blob_oids, modes) = materialized;
    let work_root = super::repo_view::resolve_work_root(&ctx.git_dir);
    let declared_files = find_all_arg_values(&ctx.args, &["--file", "--add"]);
    let index_file = ctx.git_dir.join("index");
    let used_direct_index = declared_files.is_empty() && index_file.is_file();

    let mut index_entry_map = std::collections::BTreeMap::new();
    if !used_direct_index && index_file.is_file() {
        if let Some(existing_index) = cached_index {
            for entry in existing_index.entries() {
                index_entry_map.insert(entry.path.clone(), entry.clone());
            }
        } else {
            match fg_index::GitIndex::load(&index_file) {
                Ok(existing_index) => {
                    for entry in existing_index.entries() {
                        index_entry_map.insert(entry.path.clone(), entry.clone());
                    }
                }
                Err(err) => reject(
                    CliTag::ERROR,
                    format!("load index '{}': {err}", index_file.display()),
                ),
            }
        }
    }

    let container_path = fg_native::container_path(&ctx.git_dir);
    let native_doc = if let Some(doc) = cached_doc {
        Some(doc)
    } else if container_path.is_file() {
        match RepoDocument::load(&container_path) {
            Ok(doc) => Some(doc),
            Err(err) => reject(
                CliTag::ERROR,
                format!("load container '{}': {err}", container_path.display()),
            ),
        }
    } else {
        None
    };
    let mut native_indx = native_doc
        .as_ref()
        .map(|d| d.indx.clone())
        .unwrap_or_else(fg_native::IndxSection::new);

    if !used_direct_index {
        upsert_staged_entries_after_commit(
            (&work_root, tx_id, wal),
            (staged_files, blob_oids, modes),
            (&mut index_entry_map, &mut native_indx),
        );
        let final_index_entries: Vec<IndexEntry> = index_entry_map.into_values().collect();
        if let Err(err) = write_dirc_v2(&index_file, &final_index_entries) {
            reject(
                CliTag::ERROR,
                format!("write index '{}': {err}", index_file.display()),
            );
        }
    }

    if let Some(w) = wal {
        if let Err(err) = w.append(&WalRecord::UpdateRef {
            tx_id: tx_id.to_string(),
            git_ref: target_ref.to_git_ref(),
            new_oid: commit_oid,
        }) {
            reject(CliTag::ERROR, format!("append WAL UpdateRef: {err}"));
        }
    }

    if let Some(mut doc) = native_doc {
        let target_git_ref = target_ref.to_git_ref();
        if let Err(err) = doc.refs.upsert(RefRecord {
            name: target_git_ref.clone(),
            oid: commit_oid,
            peeled: None,
        }) {
            reject(CliTag::ERROR, format!("upsert container target ref: {err}"));
        }
        if find_arg_value(&ctx.args, &["--target"]).is_none() {
            if let Ok(fg_topology::HeadState::Symbolic { name, .. }) =
                DiskRefStore::new(&ctx.git_dir).head()
            {
                if name != target_git_ref && !super::commit::is_protected_trunk(&name) {
                    if let Err(err) = doc.refs.upsert(RefRecord {
                        name,
                        oid: commit_oid,
                        peeled: None,
                    }) {
                        reject(CliTag::ERROR, format!("upsert container branch ref: {err}"));
                    }
                }
            }
        }
        doc.indx = native_indx;
        if let Err(err) = doc.save_atomic(&container_path) {
            reject(
                CliTag::ERROR,
                format!("save container '{}': {err}", container_path.display()),
            );
        }
    }

    if let Some(w) = wal {
        if let Err(err) = w.append(&WalRecord::CommitTx {
            tx_id: tx_id.to_string(),
            commit_oid,
        }) {
            reject(CliTag::ERROR, format!("append WAL CommitTx: {err}"));
        }
        if let Err(err) = w.checkpoint() {
            reject(CliTag::ERROR, format!("checkpoint commit WAL: {err}"));
        }
    }
}

/// Inserts newly materialized staged files into the DIRC map and native index section.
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

    for (i, path) in staged_files.iter().enumerate() {
        let blob_oid = blob_oids.get(i).copied().unwrap_or(Oid::ZERO);
        let full_path = work_root.join(path);
        let (size, mtime_sec, mtime_nano) = worktree_stat(&full_path, 0);
        let mode = modes.get(i).copied().unwrap_or(FileMode::RegularFile);

        if let Some(w) = wal {
            if let Err(err) = w.append(&WalRecord::StageFile {
                tx_id: tx_id.to_string(),
                path: path.clone(),
                oid: blob_oid,
            }) {
                reject(CliTag::ERROR, format!("append WAL StageFile: {err}"));
            }
        }

        index_entry_map.insert(
            path.clone(),
            IndexEntry {
                path: path.clone(),
                mode,
                oid: blob_oid,
                stage: IndexStage::Normal,
                size,
                mtime_seconds: mtime_sec,
                mtime_nanos: mtime_nano,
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
                size: u64::from(size),
                mtime_secs: i64::from(mtime_sec),
                mtime_nanos: mtime_nano,
                ctime_secs: i64::from(mtime_sec),
                ctime_nanos: mtime_nano,
                dev: 0,
                ino: 0,
                uid: 0,
                gid: 0,
            },
            flags: 0,
        }) {
            reject(
                CliTag::ERROR,
                format!("upsert native index entry '{path}': {err}"),
            );
        }
    }
}

/// Ensures `HEAD` exists on disk if absent, or advances commit OID when detached.
pub(crate) fn advance_head_after_commit(git_dir: &Path, target_ref: &FractalRef, commit_oid: &Oid) {
    let ref_store = DiskRefStore::new(git_dir);
    match ref_store.head() {
        Ok(fg_topology::HeadState::Absent) => {
            if let Err(err) = ref_store.update_head_symbolic(&target_ref.to_git_ref()) {
                reject(CliTag::ERROR, format!("initialize symbolic HEAD: {err}"));
            }
        }
        Ok(fg_topology::HeadState::Detached(_)) => {
            if let Err(err) = ref_store.update_head_detached(commit_oid) {
                reject(CliTag::ERROR, format!("advance detached HEAD: {err}"));
            }
        }
        Err(err) => reject(CliTag::ERROR, format!("read HEAD state: {err}")),
        Ok(fg_topology::HeadState::Symbolic { .. }) => {}
    }
}

/// Reads every pending `MERGE_HEAD` parent recorded by the three-way merge path.
pub(crate) fn read_merge_heads(git_dir: &Path) -> Vec<Oid> {
    let contents = match fs::read_to_string(git_dir.join("MERGE_HEAD")) {
        Ok(contents) => contents,
        Err(_) => return Vec::new(),
    };
    let mut heads = Vec::new();
    for line in contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        match Oid::from_hex(line) {
            Ok(oid) => heads.push(oid),
            Err(_) => reject(
                CliTag::ERROR,
                format!("MERGE_HEAD contains an invalid object id '{line}'"),
            ),
        }
    }
    heads
}

/// Removes the merge bookkeeping files once a merge commit is final.
pub(crate) fn clear_merge_state(git_dir: &Path, had_merge_head: bool) {
    if !had_merge_head {
        return;
    }
    let _ = fs::remove_file(git_dir.join("MERGE_HEAD"));
    let _ = fs::remove_file(git_dir.join("MERGE_MSG"));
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

/// Records the commit operation snapshot into the operation graph.
pub(crate) fn record_commit_in_operation_graph(
    ctx: &CliContext,
    commit_oid: &fractal_git::Oid,
    target_ref: &FractalRef,
    actor: &ActorIdentity,
    witness: &ValidatedCommitWitness,
) {
    let git_ref = target_ref.to_git_ref();
    let actor_name = actor.display_name();
    record_head_operation(HeadOperationSpec {
        git_dir: &ctx.git_dir,
        head_oid: *commit_oid,
        branch_or_ref: Some(&git_ref),
        actor: &actor_name,
        command: "commit",
        description: format!("commit: {}", witness.commit_type),
    });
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

        entries.push(BlockProvenanceEntry::new(BlockProvenanceParams {
            file_path: file_path.clone(),
            block_id: format!("{file_path}:root"),
            line_span: (1, line_count),
            block_hash: blob_oid,
            physical_timestamp_ns,
            ccd_generation: 1,
            agent_uid: agent_id.to_string(),
            cell_id: cell_id.to_string(),
            base_commit,
        }));
    }

    let store = DiskProvenanceStore::new(&ctx.git_dir);
    let _ = store.record_batch(entries);
}

/// Asserts that all staged files belong to active controlled projects and no TTL lease has expired.
pub(crate) fn verify_project_lease_authorization(git_dir: &Path, staged_files: &[String]) {
    let _ = verify_project_lease_authorization_cached(git_dir, staged_files);
}

/// Verifies project lease authorization and returns the resolved affected project IDs for reuse.
pub(crate) fn verify_project_lease_authorization_cached(
    git_dir: &Path,
    staged_files: &[String],
) -> Vec<String> {
    let now_secs = current_unix_seconds() as u64;
    let store = DiskProjectStore::new(git_dir);
    let work_root = git_dir.parent().unwrap_or_else(|| Path::new("."));

    let cache = match store.load_or_discover(Some(work_root), now_secs) {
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
                reject(
                    CliTag::AUTHORITY_BREACH,
                    format!(
                        "Commit authorization locked: TTL lease expired for project '{}'. All human and agent commits are frozen. Run 'taxis project renew {}' to unfreeze.",
                        project_id, project_id
                    ),
                );
            }
        }
    }
    affected_projects
}

/// Touches already-resolved project leases without re-scanning the workspace.
pub(crate) fn touch_affected_project_ids(git_dir: &Path, affected_projects: &[String]) {
    if affected_projects.is_empty() {
        return;
    }
    let now_secs = current_unix_seconds() as u64;
    let store = DiskProjectStore::new(git_dir);
    for project_id in affected_projects {
        let _ = store.touch_project(project_id, now_secs);
    }
}

/// Touches affected project leases to record commit activity and reset dormant counter.
#[allow(dead_code)]
pub(crate) fn touch_affected_project_leases(git_dir: &Path, staged_files: &[String]) {
    let now_secs = current_unix_seconds() as u64;
    let store = DiskProjectStore::new(git_dir);
    let work_root = git_dir.parent().unwrap_or_else(|| Path::new("."));

    let cache = match store.load_or_discover(Some(work_root), now_secs) {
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
    for project_id in affected_projects {
        let _ = store.touch_project(&project_id, now_secs);
    }
}

/// Parameter bundle for materializing a commit directly from `.git/index`.
pub(crate) struct GitIndexCommitParams<'a> {
    pub(crate) ref_store: &'a DiskRefStore,
    pub(crate) index_file: &'a Path,
    pub(crate) cached_index: Option<&'a fg_index::GitIndex>,
    pub(crate) repo_view: Option<&'a super::repo_view::RepoView>,
    pub(crate) message: &'a str,
    pub(crate) author: &'a GitSignature,
    pub(crate) committer: &'a GitSignature,
    pub(crate) target_ref: &'a str,
    pub(crate) merge_heads: &'a [Oid],
}

/// Materializes a commit directly from `.git/index` entries (`write_index_commit_objects_with_parents`).
pub(crate) fn materialize_from_git_index(
    ctx: &CliContext,
    odb: &LooseOdb,
    params: &GitIndexCommitParams<'_>,
) -> fractal_git::MaterializedCommit {
    let owned_index;
    let loaded = match params.cached_index {
        Some(idx) => idx,
        None => {
            owned_index = match fg_index::GitIndex::load(params.index_file) {
                Ok(idx) => idx,
                Err(err) => fail_io("load git index", err),
            };
            &owned_index
        }
    };
    let entries: Vec<(String, FileMode, Oid)> = loaded
        .entries()
        .iter()
        .filter(|entry| entry.stage == IndexStage::Normal)
        .map(|entry| (entry.path.clone(), entry.mode, entry.oid))
        .collect();
    let allow_empty = ctx.args.iter().any(|arg| arg == "--allow-empty");
    let request = IndexCommitRequest {
        entries: entries.clone(),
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
        && is_unchanged_commit(ctx, params.repo_view, &written, entries.is_empty())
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
