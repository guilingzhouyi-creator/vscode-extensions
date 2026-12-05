//! Module: taxis_cmd::daemon_scheduler — Audit Cycle Dispatch & Ref Snapshot Loading
//! File Path: src/bin/taxis_cmd/daemon_scheduler/cycle.rs
//! Architecture Role: Resolves either committed ref ODB trees or live `DaemonHotSession` index
//!   snapshots and delegates materialization cleanly without holding session locks.
//! Dependencies & Triggers: Called by worker loop and `taxis audit run`.
//! Responsibilities: Keep hot session lock intervals minimal while supporting explicit `--ref`.
//! Exit Semantics & Design Rationale: Groups cycle inputs in [`CycleDispatchArgs`].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use fg_algorithms::scoring::ProjectArchetype;
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_core::traits::RefStore;
use fg_storage::OdbRouter;
use fg_topology::refs::DiskRefStore;
use fractal_git::LooseOdb;

use crate::taxis_cmd::daemon::daemon_runtime::DaemonHotSession;

use super::materialize::{materialize_cloned_snapshot, MaterializeArgs};
use super::ref_queries::resolve_audit_target_ref;
use super::snapshot_clone::{
    build_snapshot_outside_lock, load_commit_tree_entries, read_ordered_blobs, resolve_repo_name,
    ClonedSnapshotData,
};
use super::wal_telemetry::touch_matching_tree_baseline;
use super::SchedulerTelemetry;

pub(super) struct CycleDispatchArgs<'a> {
    pub(super) git_dir: &'a Path,
    pub(super) session: &'a Arc<Mutex<DaemonHotSession>>,
    pub(super) telemetry: &'a Arc<Mutex<SchedulerTelemetry>>,
    pub(super) source_ref: Option<&'a str>,
    pub(super) archetype: ProjectArchetype,
    pub(super) force: bool,
}

pub(super) fn dispatch_scheduled_cycle(
    args: &CycleDispatchArgs<'_>,
) -> FractalResult<Option<String>> {
    if let Some(ref_name) = args.source_ref {
        let odb = LooseOdb::new(args.git_dir);
        if let Some(tree) = load_committed_audit_tree(&odb, args.git_dir, ref_name)? {
            if !args.force {
                let audit_ref = resolve_audit_target_ref(Some(ref_name)).to_git_ref();
                if touch_matching_tree_baseline(args.telemetry, &audit_ref, tree.tree_oid) {
                    return Ok(None);
                }
            }
            let router = args
                .session
                .lock()
                .ok()
                .and_then(|guard| guard.snapshot_for_audit().ok())
                .and_then(|snap| snap.odb_router);
            let cloned = tree.read_blobs(&odb, args.git_dir, router.as_deref());
            return materialize_cloned_snapshot(MaterializeArgs {
                git_dir: args.git_dir,
                telemetry: args.telemetry,
                source_ref: Some(ref_name),
                archetype: args.archetype,
                force: args.force,
                cloned,
            });
        }
    }
    run_session_audit_cycle(args)
}

/// Runs one synchronous audit cycle against the hot session ODB and materializes into `refs/fractal/audit/...`.
///
/// # Errors
///
/// Propagates session lock, WAL, ODB, audit engine, or `AuditTreeMaterializer` failures.
pub fn execute_background_audit_cycle(
    git_dir: &Path,
    session: &Arc<Mutex<DaemonHotSession>>,
    telemetry: &Arc<Mutex<SchedulerTelemetry>>,
    source_ref: Option<&str>,
    archetype: ProjectArchetype,
) -> FractalResult<Option<String>> {
    run_session_audit_cycle(&CycleDispatchArgs {
        git_dir,
        session,
        telemetry,
        source_ref,
        archetype,
        force: true,
    })
}

fn run_session_audit_cycle(args: &CycleDispatchArgs<'_>) -> FractalResult<Option<String>> {
    let snap = {
        let guard = args.session.lock().map_err(|_| {
            FractalError::PolicyViolation(String::from("daemon session mutex poisoned"))
        })?;
        guard.snapshot_for_audit()?
    };
    let cloned = build_snapshot_outside_lock(args.git_dir, snap)?;
    materialize_cloned_snapshot(MaterializeArgs {
        git_dir: args.git_dir,
        telemetry: args.telemetry,
        source_ref: args.source_ref,
        archetype: args.archetype,
        force: args.force,
        cloned,
    })
}

/// Runs one synchronous audit cycle against an explicit ref's committed tree and materializes into `refs/fractal/audit/...`.
///
/// # Errors
///
/// Propagates ref resolution, ODB, WAL, audit engine, or `AuditTreeMaterializer` failures.
pub fn execute_ref_audit_cycle(
    git_dir: &Path,
    source_ref: &str,
    telemetry: &Arc<Mutex<SchedulerTelemetry>>,
    archetype: ProjectArchetype,
) -> FractalResult<Option<String>> {
    let Some(cloned) = load_committed_ref_snapshot(git_dir, source_ref)? else {
        return Ok(None);
    };
    materialize_cloned_snapshot(MaterializeArgs {
        git_dir,
        telemetry,
        source_ref: Some(source_ref),
        archetype,
        force: true,
        cloned,
    })
}

pub(super) fn load_committed_ref_snapshot(
    git_dir: &Path,
    source_ref: &str,
) -> FractalResult<Option<ClonedSnapshotData>> {
    let odb = LooseOdb::new(git_dir);
    Ok(load_committed_audit_tree(&odb, git_dir, source_ref)?
        .map(|tree| tree.read_blobs(&odb, git_dir, None)))
}

struct CommittedAuditTree {
    head_ref: String,
    commit_oid: Oid,
    tree_oid: Oid,
    ordered: BTreeMap<String, Oid>,
}

impl CommittedAuditTree {
    fn read_blobs(
        self,
        odb: &LooseOdb,
        git_dir: &Path,
        router_opt: Option<&OdbRouter>,
    ) -> ClonedSnapshotData {
        let (files, manifest_paths) = read_ordered_blobs(odb, router_opt, &self.ordered);
        ClonedSnapshotData {
            repository_id: resolve_repo_name(git_dir),
            head_ref: Some(self.head_ref),
            head_commit_oid: Some(self.commit_oid),
            tree_oid: self.tree_oid,
            parent_oids: vec![self.commit_oid],
            ordered: self.ordered,
            files,
            manifest_paths,
        }
    }
}

fn load_committed_audit_tree(
    odb: &LooseOdb,
    git_dir: &Path,
    source_ref: &str,
) -> FractalResult<Option<CommittedAuditTree>> {
    let ref_store = DiskRefStore::new(git_dir);
    let resolved_head_ref = if source_ref == "HEAD" {
        ref_store.read_symbolic_ref("HEAD").ok().flatten()
    } else {
        None
    };
    let commit_oid = if let Some(ref head_target) = resolved_head_ref {
        ref_store.get_ref(head_target).ok().flatten()
    } else {
        ref_store.get_ref(source_ref)?
    };
    let Some(commit_id) = commit_oid else {
        return Ok(None);
    };
    let (ordered, tree_oid) = load_commit_tree_entries(odb, &commit_id)?;
    Ok(Some(CommittedAuditTree {
        head_ref: resolved_head_ref.unwrap_or_else(|| source_ref.to_owned()),
        commit_oid: commit_id,
        tree_oid,
        ordered,
    }))
}
