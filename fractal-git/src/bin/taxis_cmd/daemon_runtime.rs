//! Module: taxis_cmd::daemon_runtime — Resident Hot-State IPC Session Engine
//! File Path: src/bin/taxis_cmd/daemon_runtime.rs
//! Architecture Role: Maintains an in-memory hot cache of `RepoDocument` and `InMemoryIndexTree`
//!   snapshots across local Agent IPC requests (`Ping`, `Status`, `Stage`, `Commit`, `DiffSlice`).
//! Dependencies & Triggers: Loaded by `src/bin/taxis_cmd/daemon.rs` during `--request`, `--once`,
//!   and `--serve` daemon invocations.
//! Responsibilities: Execute low-latency staging, tree/commit materialization, and scoped status
//!   or diff queries against warm memory state while keeping `.git` and TAXC containers synced.
//! Exit Semantics & Design Rationale: Never panics; returns structured `IpcDaemonReceipt` envelopes
//!   recording execution latency (`latency_us`), `cache_generation`, and `cache_hit` telemetry.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-IDX-001`: Lockless in-memory git index concurrency guard
//! - `FGT-TRN-001`: Network transport and framing guard

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Instant, SystemTime};

use super::super::daemon_fsmonitor::{resolve_worktree_root_for_monitor, DaemonFsMonitor};
use super::daemon_hot_cache::{DaemonHotCacheStats, DaemonHotCaches};
use fg_algorithms::diff::eloc_5d::evaluate_file_diff_5d_eloc_for_path;
use fg_core::constants::git::{OBJ_BLOB, OBJ_COMMIT, OBJ_TREE};
use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{
    current_unix_seconds, BranchEnforcementTier, DiffCoherenceMode, EnforcementTier, FileMode, Oid,
    TaxisPolicy,
};
use fg_core::traits::{OdbStore, RefStore};
use fg_gate::audit_engine::rule_registry::is_test_or_fixture_path;
use fg_gate::audit_engine::{scan_content_secrets, scan_destructive_taint};
use fg_gate::diff_bounds::{
    CommitBatchTotals, DiffBoundsGovernor, SingleFile5dBounds, DELETION_TURNOVER_WEIGHT,
};
use fg_gate::{BranchGovernanceFloor, BranchGuard, CommitMessageGuard, ConflictGuard, PolicyFloor};
use fg_index::InMemoryIndexTree;
use fg_native::sections::head::HeadState as NativeHeadState;
use fg_native::sections::indx::{IndexEntry as NativeIndexEntry, IndxSection};
use fg_native::sections::refs::RefRecord;
use fg_native::{MutationOutcome, RepoDocument};
use fg_storage::OdbRouter;
use fg_topology::DiskBlackboardStore;
use fractal_git::server::{IpcDaemonReceipt, IpcMessage, IpcStageEntry};
use fractal_git::{DiskRefStore, LooseOdb};

#[path = "daemon_runtime_helpers.rs"]
mod daemon_runtime_helpers;
use daemon_runtime_helpers::*;
pub(crate) use daemon_runtime_helpers::{empty_receipt, finalize_receipt, scoped_tree};

/// Lightweight immutable snapshot extracted under a brief `DaemonHotSession` lock.
pub(crate) struct AuditSessionSnapshot {
    pub(crate) index_tree: InMemoryIndexTree,
    pub(crate) odb_router: Option<Arc<OdbRouter>>,
}

struct DaemonHotCore {
    git_dir: PathBuf,
    cached_indx: IndxSection,
    index_tree: InMemoryIndexTree,
    cache_generation: u64,
    request_count: AtomicU64,
    container_mtime: Option<SystemTime>,
    pack_sig: (Option<SystemTime>, Option<SystemTime>),
    odb_router: Option<Arc<OdbRouter>>,
    hot_caches: DaemonHotCaches,
}

/// In-memory resident daemon session caching `IndxSection`, `InMemoryIndexTree`, and `OdbRouter`.
#[derive(Clone)]
pub struct DaemonHotSession {
    core: Arc<RwLock<DaemonHotCore>>,
    fsmonitor: DaemonFsMonitor,
}

impl DaemonHotSession {
    /// Warms a new resident session from `.taxis/repo.txc` and `objects/pack`.
    #[must_use]
    pub fn open(git_dir: &Path) -> Self {
        let (cached_indx, index_tree, container_mtime) = load_session_from_disk(git_dir);
        let fsmonitor = match resolve_worktree_root_for_monitor(git_dir) {
            Some(worktree_root) => DaemonFsMonitor::start(&worktree_root),
            None => DaemonFsMonitor::inactive(),
        };
        Self {
            core: Arc::new(RwLock::new(DaemonHotCore {
                git_dir: git_dir.to_path_buf(),
                cached_indx,
                index_tree,
                cache_generation: 1,
                request_count: AtomicU64::new(0),
                container_mtime,
                pack_sig: compute_pack_dir_signature(git_dir),
                odb_router: OdbRouter::open(git_dir.join("objects")).ok().map(Arc::new),
                hot_caches: DaemonHotCaches::open(git_dir),
            })),
            fsmonitor,
        }
    }

    /// Queries the resident OS-native FSMonitor for dirty paths strictly after `since_epoch`.
    #[must_use]
    pub(crate) fn query_fsmonitor_dirty(
        &self,
        since_instance_id: u64,
        since_epoch: u64,
    ) -> IpcMessage {
        let delta = self.fsmonitor.query_since(since_instance_id, since_epoch);
        IpcMessage::FsMonitorDirtyReply {
            active: delta.active,
            monitor_instance_id: delta.monitor_instance_id,
            current_epoch: delta.current_epoch,
            full_rescan_required: delta.full_rescan_required,
            dirty_paths: delta.dirty_paths,
            dirty_dirs: delta.dirty_dirs,
        }
    }

    /// Returns telemetry counters for the session's L3 blob and preflight SIEVE rings.
    #[must_use]
    pub fn hot_cache_stats(&self) -> Option<DaemonHotCacheStats> {
        self.core.read().ok().map(|g| g.hot_caches.stats())
    }

    /// Reloads `.taxis/repo.txc` and `objects/pack` if disk signatures changed.
    pub(crate) fn refresh_from_disk_if_stale(&self) -> bool {
        let stale = self.core.read().ok().map(|g| g.staleness_flags());
        matches!(stale, Some((true, _) | (_, true)))
            && self
                .core
                .write()
                .ok()
                .is_some_and(|mut g| g.apply_disk_refresh())
    }

    /// Returns the number of resolved entries currently held in the hot index tree.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.core.read().map_or(0, |g| g.index_tree.entry_count())
    }

    #[cfg(test)]
    pub(crate) fn odb_router_ptr(&self) -> Option<usize> {
        self.core
            .read()
            .ok()
            .and_then(|g| g.odb_router.as_ref().map(|arc| Arc::as_ptr(arc) as usize))
    }

    /// Captures a lightweight snapshot under a short lock for lock-free background auditing.
    pub(crate) fn snapshot_for_audit(&self) -> FractalResult<AuditSessionSnapshot> {
        let _ = self.refresh_from_disk_if_stale();
        let g = self.core.read().map_err(|_| poisoned_err())?;
        Ok(AuditSessionSnapshot {
            index_tree: g.index_tree.clone(),
            odb_router: g.odb_router.clone(),
        })
    }

    /// Executes one IPC command message against the hot session (concurrent for read queries).
    #[must_use]
    pub fn execute(&mut self, message: &IpcMessage) -> IpcDaemonReceipt {
        self.execute_concurrent(message)
    }

    /// Executes one IPC command using shared `RwLock` reads for `Ping`/`Status`/`DiffSlice`.
    pub(crate) fn execute_concurrent(&self, message: &IpcMessage) -> IpcDaemonReceipt {
        let started = Instant::now();
        if matches!(
            message,
            IpcMessage::Ping { .. }
                | IpcMessage::Status { .. }
                | IpcMessage::DiffSlice { .. }
                | IpcMessage::RevParse { .. }
                | IpcMessage::ViewCommits { .. }
        ) {
            let refreshed = self.refresh_from_disk_if_stale();
            let Ok(g) = self.core.read() else {
                return finalize_receipt(Err(poisoned_err()), started, 0, false);
            };
            let hit = g.request_count.fetch_add(1, Ordering::Relaxed) > 0 && !refreshed;
            let out = match message {
                IpcMessage::Ping { timestamp_ms: t } => {
                    let n = g.index_tree.entry_count();
                    Ok(empty_receipt("ping", n, format!("pong:{t}")))
                }
                IpcMessage::Status { scope_prefix: s } => Ok(g.exec_status(s.as_deref())),
                IpcMessage::DiffSlice {
                    scope_prefix: s,
                    base_oid: b,
                    head_oid: h,
                } => Ok(g.exec_diff_slice(s.as_deref(), b.as_deref(), h.as_deref())),
                IpcMessage::RevParse { .. } | IpcMessage::ViewCommits { .. } => {
                    Err(FractalError::ObjectCodec("query ipc pending".into()))
                }
                _ => Err(poisoned_err()),
            };
            return finalize_receipt(out, started, g.cache_generation, hit);
        }
        let Ok(mut g) = self.core.write() else {
            return finalize_receipt(Err(poisoned_err()), started, 0, false);
        };
        let refreshed = g.apply_disk_refresh();
        let hit = g.request_count.fetch_add(1, Ordering::Relaxed) > 0 && !refreshed;
        let out = match message {
            IpcMessage::Stage { entries } => g.exec_stage(entries),
            IpcMessage::Commit {
                target_ref: r,
                parent_oids: p,
                entries: e,
                message: m,
                author_name: n,
                author_email: a,
                timestamp_sec: ts,
                tz_offset: tz,
            } => g.exec_commit(r, p, e, m, (n, a, *ts, tz.as_deref())),
            _ => Err(FractalError::ObjectCodec("Unsupported command".into())),
        };
        finalize_receipt(out, started, g.cache_generation, hit)
    }
}

fn poisoned_err() -> FractalError {
    FractalError::PolicyViolation(String::from("daemon session poisoned"))
}

/// Extracts a concise operation-log description matching the commit type prefix.
fn commit_op_description(message: &str) -> String {
    let header = message.lines().next().unwrap_or_default().trim();
    let commit_type = header
        .split(['(', ':'])
        .next()
        .map(str::trim)
        .filter(|prefix| !prefix.is_empty() && prefix.len() <= 24)
        .unwrap_or("native");
    format!("commit: {commit_type}")
}

impl DaemonHotCore {
    fn exec_status(&self, scope_prefix: Option<&str>) -> IpcDaemonReceipt {
        let scoped = scoped_tree(&self.index_tree, scope_prefix);
        let mut receipt =
            empty_receipt("status", scoped.entry_count(), "hot_index_ready".to_owned());
        receipt.entries = scoped.entries().keys().cloned().collect();
        receipt.target_ref = resolve_head_ref(&self.git_dir);
        receipt
    }

    fn exec_stage(&mut self, entries: &[IpcStageEntry]) -> FractalResult<IpcDaemonReceipt> {
        for entry in entries {
            fg_core::validate_repo_relative_path(&entry.path)?;
        }
        let odb = LooseOdb::new(&self.git_dir);
        let tree_oid = self.stage_and_persist_tree(&odb, entries)?;
        self.flush_indx_atomic();
        self.cache_generation += 1;
        let mut receipt =
            empty_receipt("stage", self.index_tree.entry_count(), "staged".to_owned());
        receipt.tree_oid = Some(tree_oid.to_hex());
        receipt.entries = self.index_tree.entries().keys().cloned().collect();
        Ok(receipt)
    }

    fn exec_commit(
        &mut self,
        target_ref: &str,
        parent_oids: &[String],
        entries: &[IpcStageEntry],
        message: &str,
        author_meta: (&str, &str, Option<i64>, Option<&str>),
    ) -> FractalResult<IpcDaemonReceipt> {
        self.enforce_commit_guards_for(target_ref, entries, message, Some(author_meta.0))?;
        let odb = LooseOdb::new(&self.git_dir);
        let tree_oid = self.stage_and_persist_tree(&odb, entries)?;
        let payload = format_commit_payload(&tree_oid, parent_oids, message, author_meta)?;
        let commit_oid = odb.write_object_nosync(OBJ_COMMIT, payload.as_bytes())?;
        odb.sync_batch();
        let txc_path = fg_native::container_path(&self.git_dir);
        if txc_path.is_file() {
            let next_indx = self.cached_indx.clone();
            let has_new_entries = !entries.is_empty();
            let op_description = commit_op_description(message);
            let actor_name = author_meta.0;
            RepoDocument::mutate_sections_atomic(&txc_path, |txn| {
                let resolved_ref = if target_ref == "HEAD" {
                    match txn.head()? {
                        NativeHeadState::Detached { .. } => {
                            *txn.head_mut()? = NativeHeadState::Detached { oid: commit_oid };
                            None
                        }
                        NativeHeadState::Symbolic { target } => Some(target.clone()),
                    }
                } else {
                    Some(target_ref.to_owned())
                };
                if let Some(ref_name) = resolved_ref {
                    txn.refs_mut()?.upsert(RefRecord {
                        name: ref_name,
                        oid: commit_oid,
                        peeled: None,
                    })?;
                }
                if has_new_entries {
                    *txn.indx_mut()? = next_indx;
                }
                crate::taxis_cmd::container_transaction::record_op_in_txn(
                    txn,
                    commit_oid,
                    actor_name,
                    "commit",
                    op_description.clone(),
                )
                .map_err(|msg| fg_native::NativeError::Io(std::io::Error::other(msg)))?;
                Ok(MutationOutcome::Commit(()))
            })
            .map_err(|err| FractalError::CorruptStore(err.to_string()))?;
            self.container_mtime = path_mtime(&txc_path);
        } else {
            DiskRefStore::new(&self.git_dir).update_ref(target_ref, &commit_oid, None)?;
        }
        self.cache_generation += 1;
        let mut receipt = empty_receipt(
            "commit",
            self.index_tree.entry_count(),
            "committed".to_owned(),
        );
        receipt.tree_oid = Some(tree_oid.to_hex());
        receipt.commit_oid = Some(commit_oid.to_hex());
        receipt.target_ref = Some(target_ref.to_owned());
        receipt.entries = self.index_tree.entries().keys().cloned().collect();
        Ok(receipt)
    }

    fn exec_diff_slice(
        &self,
        scope: Option<&str>,
        base: Option<&str>,
        head: Option<&str>,
    ) -> IpcDaemonReceipt {
        let scoped = scoped_tree(&self.index_tree, scope);
        let entries: Vec<String> = scoped.entries().keys().cloned().collect();
        let detail = format!(
            "slice {}..{} ({})",
            base.unwrap_or("INDEX"),
            head.unwrap_or("WORKTREE"),
            entries.join(",")
        );
        let mut receipt = empty_receipt("diff_slice", entries.len(), detail);
        receipt.entries = entries;
        receipt
    }

    fn stage_and_persist_tree(
        &mut self,
        odb: &LooseOdb,
        entries: &[IpcStageEntry],
    ) -> FractalResult<Oid> {
        for entry in entries {
            stage_one_entry(odb, &mut self.index_tree, &mut self.cached_indx, entry)?;
        }
        let oid = self
            .index_tree
            .write_tree_with_payload_persister(|payload| {
                odb.write_object_nosync(OBJ_TREE, payload)
            })?;
        odb.sync_batch();
        Ok(oid)
    }

    fn flush_indx_atomic(&mut self) {
        let path = fg_native::container_path(&self.git_dir);
        if path.is_file() {
            let next_indx = self.cached_indx.clone();
            let _ = RepoDocument::mutate_sections_atomic(&path, |txn| {
                *txn.indx_mut()? = next_indx;
                Ok(MutationOutcome::Commit(()))
            });
            self.container_mtime = path_mtime(&path);
        }
    }

    fn staleness_flags(&self) -> (bool, bool) {
        let pack_changed = pack_dir_signature_changed(&self.git_dir, self.pack_sig);
        (
            path_mtime(&fg_native::container_path(&self.git_dir)) != self.container_mtime,
            pack_changed,
        )
    }

    fn apply_disk_refresh(&mut self) -> bool {
        let (txc_changed, store_changed) = self.staleness_flags();
        if store_changed {
            if pack_dir_signature_changed(&self.git_dir, self.pack_sig) {
                self.pack_sig = compute_pack_dir_signature(&self.git_dir);
                self.odb_router = OdbRouter::open(self.git_dir.join("objects"))
                    .ok()
                    .map(Arc::new);
                self.hot_caches.clear_on_pack_refresh();
            }

        }
        if !txc_changed {
            return false;
        }
        (self.cached_indx, self.index_tree, self.container_mtime) =
            load_session_from_disk(&self.git_dir);
        self.hot_caches.clear_on_pack_refresh();
        self.cache_generation += 1;
        true
    }

    #[cfg(test)]
    fn enforce_commit_guards(&self, r: &str, e: &[IpcStageEntry], msg: &str) -> FractalResult<()> {
        self.enforce_commit_guards_for(r, e, msg, None)
    }

    fn enforce_commit_guards_for(
        &self,
        r: &str,
        e: &[IpcStageEntry],
        msg: &str,
        author_name: Option<&str>,
    ) -> FractalResult<()> {
        for entry in e {
            fg_core::validate_repo_relative_path(&entry.path)?;
        }
        let branch_floor = BranchGovernanceFloor::resolve(&self.git_dir);
        BranchGuard::assert_vault_healthy(&branch_floor)?;
        let policy_floor = PolicyFloor::resolve(&self.git_dir);
        policy_floor.assert_healthy()?;
        let txc_path = fg_native::container_path(&self.git_dir);
        let resolved_ref: Cow<'_, str> = if r == "HEAD" {
            if txc_path.is_file() {
                match RepoDocument::load_head_and_refs(&txc_path) {
                    Ok((NativeHeadState::Symbolic { target }, _)) => Cow::Owned(target),
                    _ => Cow::Borrowed(r),
                }
            } else {
                match resolve_head_ref(&self.git_dir) {
                    Some(target) if target.starts_with("refs/") => Cow::Owned(target),
                    _ => Cow::Borrowed(r),
                }
            }
        } else {
            Cow::Borrowed(r)
        };
        BranchGuard::check_ref_mutation(&branch_floor, resolved_ref.as_ref(), false, false)?;
        let touched: Vec<String> = if e.is_empty() {
            self.index_tree.entries().keys().cloned().collect()
        } else {
            e.iter().map(|entry| entry.path.clone()).collect()
        };
        let dev_single = !txc_path.is_file() && branch_floor.tier != BranchEnforcementTier::Strict;
        let strict =
            branch_floor.tier == BranchEnforcementTier::Strict || msg.trim().contains('\n');
        let policy = match (dev_single, strict, policy_floor.tier) {
            (true, _, _) | (_, true, EnforcementTier::Native) => TaxisPolicy::git_native(),
            (_, true, EnforcementTier::Conventional) => TaxisPolicy::conventional_semantic(),
            (_, true, EnforcementTier::Strict) => TaxisPolicy::strict_default(),
            _ => TaxisPolicy {
                require_blank_line: false,
                min_body_chars: 0,
                forbidden_terms: TaxisPolicy::strict_default().forbidden_terms,
                diff_coherence: DiffCoherenceMode::Disabled,
                ..TaxisPolicy::conventional_semantic()
            },
        };
        CommitMessageGuard::parse_and_verify(msg, &policy, Some(&touched))?;
        let bound_worktree = crate::taxis_cmd::worktree_projection::load_common_wktr(&self.git_dir)
            .and_then(|wktr| {
                wktr.find_by_fractal_ref(resolved_ref.as_ref())
                    .or_else(|| {
                        resolved_ref
                            .as_ref()
                            .strip_prefix("refs/heads/")
                            .and_then(|short| wktr.find_by_fractal_ref(short))
                    })
                    .cloned()
            });
        if let Some(ref wt) = bound_worktree {
            if !wt.is_full {
                if touched.is_empty() {
                    return Err(FractalError::TopologyBreach {
                        source_ref: resolved_ref.to_string(),
                        target_ref: wt.path.clone(),
                        reason: "empty commit rejected in scoped worktree".to_owned(),
                    });
                }
                for path in &touched {
                    if !wt.permits(path) {
                        return Err(FractalError::TopologyBreach {
                            source_ref: path.clone(),
                            target_ref: wt.path.clone(),
                            reason: "staged path escapes registered worktree scope projection"
                                .to_owned(),
                        });
                    }
                }
            }
        }
        let active_tier = bound_worktree
            .as_ref()
            .and_then(|wt| wt.projection_tier)
            .unwrap_or(fg_core::models::ProjectionTier::SystemTrunk);
        if !touched.is_empty() {
            let (cell_opt, agent_opt) = match author_name.map(str::trim).filter(|s| !s.is_empty()) {
                Some(name) => match name.split_once(':') {
                    Some((cell, agent)) => (Some(cell), Some(agent)),
                    None => (None, Some(name)),
                },
                None => (None, None),
            };
            let path_refs: Vec<&str> = touched.iter().map(String::as_str).collect();
            if let Some(collision) = DiskBlackboardStore::new(&self.git_dir).check_paths_or_full(
                Some(&path_refs),
                current_unix_seconds() * 1000,
                agent_opt,
                cell_opt,
            )? {
                return Err(FractalError::PolicyViolation(format!(
                    "Intent conflict detected: scope '{}' in '{}' is already claimed by agent '{}'",
                    collision.scope_id, collision.file_path, collision.conflicting_agent
                )));
            }
        }
        if policy.enforcement_tier() != EnforcementTier::Native {
            let commit_type = msg.split(['(', ':', ' ']).next().unwrap_or("feat");
            let strict_vault = branch_floor.tier == BranchEnforcementTier::Strict;
            let payloads = self.collect_guard_payloads(resolved_ref.as_ref(), e)?;
            if !payloads.is_empty() {
                enforce_staged_payload_hygiene(
                    &self.git_dir,
                    (active_tier, commit_type, strict_vault),
                    &payloads,
                )?;
            }
        }
        Ok(())
    }

    fn collect_guard_payloads<'a>(
        &'a self,
        resolved_ref: &str,
        entries: &'a [IpcStageEntry],
    ) -> FractalResult<Vec<DaemonGuardEntry<'a>>> {
        if !entries.is_empty() {
            let mut out = Vec::with_capacity(entries.len());
            for entry in entries {
                let mode = parse_ipc_mode(&entry.mode)?;
                if !matches!(mode, FileMode::RegularFile | FileMode::ExecutableFile) {
                    continue;
                }
                // Match `stage_one_entry` precedence: explicit `oid` overrides inline `content`.
                if entry.oid.is_some() {
                    push_oid_guard_payload(
                        (self.odb_router.as_deref(), &self.hot_caches),
                        entry,
                        &mut out,
                    )?;
                } else if let Some(ref content) = entry.content {
                    out.push(DaemonGuardEntry {
                        path: entry.path.as_str(),
                        bytes: Cow::Borrowed(content.as_bytes()),
                    });
                } else {
                    push_oid_guard_payload(
                        (self.odb_router.as_deref(), &self.hot_caches),
                        entry,
                        &mut out,
                    )?;
                }
            }
            return Ok(out);
        }

        let staged = self.cached_indx.entries();
        if staged.is_empty() {
            return Ok(Vec::new());
        }
        let head_tree = resolve_daemon_ref_oid(&self.git_dir, resolved_ref).and_then(|oid| {
            self.hot_caches
                .get_or_load_commit_tree(self.odb_router.as_deref(), &oid)
                .ok()
        });
        let mut out = Vec::with_capacity(staged.len());
        for entry in staged {
            if entry.stage != fg_core::models::IndexStage::Normal
                || !matches!(entry.mode, FileMode::RegularFile | FileMode::ExecutableFile)
            {
                continue;
            }
            if let Some(ref tree) = head_tree {
                if tree
                    .get(&entry.path)
                    .is_some_and(|te| te.oid == entry.oid && te.mode == entry.mode)
                {
                    continue;
                }
            }
            push_native_indx_guard_payload(
                (self.odb_router.as_deref(), &self.hot_caches),
                entry,
                &mut out,
            )?;
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "daemon_runtime_tests.rs"]
mod tests;

const MAX_DAEMON_HOOK_BLOB_BYTES: usize = 2 * 1024 * 1024;

struct DaemonGuardEntry<'a> {
    path: &'a str,
    bytes: Cow<'a, [u8]>,
}

fn push_oid_guard_payload<'a>(
    store: (Option<&OdbRouter>, &DaemonHotCaches),
    entry: &'a IpcStageEntry,
    out: &mut Vec<DaemonGuardEntry<'a>>,
) -> FractalResult<()> {
    let oid_hex = entry.oid.as_deref().ok_or_else(|| {
        FractalError::ObjectCodec(format!("Missing IPC oid for '{}'", entry.path))
    })?;
    let oid = Oid::from_hex(oid_hex)?;
    let bytes = read_daemon_object_payload(store.0, store.1, &oid)?;
    out.push(DaemonGuardEntry {
        path: entry.path.as_str(),
        bytes: Cow::Owned(bytes),
    });
    Ok(())
}

fn push_native_indx_guard_payload<'a>(
    store: (Option<&OdbRouter>, &DaemonHotCaches),
    entry: &'a NativeIndexEntry,
    out: &mut Vec<DaemonGuardEntry<'a>>,
) -> FractalResult<()> {
    let bytes = read_daemon_object_payload(store.0, store.1, &entry.oid)?;
    out.push(DaemonGuardEntry {
        path: entry.path.as_str(),
        bytes: Cow::Owned(bytes),
    });
    Ok(())
}

fn read_daemon_object_payload(
    odb_router: Option<&OdbRouter>,
    hot_caches: &DaemonHotCaches,
    oid: &Oid,
) -> FractalResult<Vec<u8>> {
    hot_caches.get_or_load_blob(odb_router, oid)
}

fn resolve_daemon_ref_oid(git_dir: &Path, ref_name: &str) -> Option<Oid> {
    let txc_path = fg_native::container_path(git_dir);
    if txc_path.is_file() {
        if let Ok((head_state, refs)) = RepoDocument::load_head_and_refs(&txc_path) {
            if let Some(found) = refs.get(ref_name) {
                return Some(found.oid);
            }
            if ref_name == "HEAD" {
                return match head_state {
                    NativeHeadState::Detached { oid } => Some(oid),
                    NativeHeadState::Symbolic { target } => refs.get(&target).map(|r| r.oid),
                };
            }
        }
    }
    DiskRefStore::new(git_dir).get_ref(ref_name).ok().flatten()
}

fn enforce_staged_payload_hygiene(
    git_dir: &Path,
    tier_cfg: (fg_core::models::ProjectionTier, &str, bool),
    entries: &[DaemonGuardEntry<'_>],
) -> FractalResult<()> {
    let (tier, commit_type, is_strict) = tier_cfg;
    let (taxonomy, overrides) =
        crate::taxis_cmd::worktree_projection::load_policy_taxonomy_and_limits(git_dir);
    let vault_bundle = crate::taxis_cmd::pipeline_hooks::load_vault_hook_bundle(git_dir);
    let hygiene_caps = vault_bundle.hygiene.unwrap_or_else(|| {
        if is_strict {
            fg_core::models::HygieneProfile::Strict.default_capabilities()
        } else {
            fg_core::models::HygieneProfile::Standard.default_capabilities()
        }
    });
    let mut bounds_store: Vec<SingleFile5dBounds> = Vec::with_capacity(entries.len());
    let mut meta_store: Vec<(&str, u64, bool, fg_core::models::ResolvedFilePolicy, usize)> =
        Vec::with_capacity(entries.len());
    let mut total_phys_add = 0usize;
    let mut total_phys_del = 0usize;
    let mut total_eloc_add = 0.0f64;
    let mut total_eloc_del = 0.0f64;

    for entry in entries {
        let bytes = entry.bytes.as_ref();
        if is_strict
            && bytes.len() > MAX_DAEMON_HOOK_BLOB_BYTES
            && fg_gate::auto_audit_hook::is_auditable_or_secret_path_with(
                entry.path,
                &vault_bundle.taxonomy,
                hygiene_caps,
            )
        {
            return reject_daemon_oversize_entry(entry.path, bytes.len());
        }
        let is_binary = bytes.iter().take(8000).any(|b| *b == 0);
        let resolved = taxonomy.classify_path(entry.path, is_binary);
        let needs_text_audit = !is_binary
            && (matches!(
                resolved.kind,
                fg_core::models::FileArtifactKind::SourceCode
                    | fg_core::models::FileArtifactKind::Documentation
            ) || fg_gate::auto_audit_hook::is_auditable_or_secret_path_with(
                entry.path,
                &vault_bundle.taxonomy,
                hygiene_caps,
            ));
        if needs_text_audit {
            ConflictGuard::assert_clean_content(entry.path, bytes)?;
            match std::str::from_utf8(bytes) {
                Ok(content) => {
                    if !is_test_or_fixture_path(entry.path) {
                        check_inline_security_guards(entry.path, content)?;
                    }
                    if matches!(
                        resolved.kind,
                        fg_core::models::FileArtifactKind::SourceCode
                            | fg_core::models::FileArtifactKind::Documentation
                    ) {
                        let delta = evaluate_file_diff_5d_eloc_for_path(entry.path, "", content);
                        let bounds = SingleFile5dBounds::new(
                            true,
                            delta.physical_lines_added,
                            delta.physical_lines_deleted,
                            delta.effective_lines_added,
                            delta.effective_lines_deleted,
                            delta.substantive_ratio_added,
                            delta.preservation_ratio_added,
                        );
                        total_phys_add += bounds.physical_lines_added;
                        total_phys_del += bounds.physical_lines_deleted;
                        total_eloc_add += bounds.effective_lines_added;
                        total_eloc_del += bounds.effective_lines_deleted;
                        let idx = bounds_store.len();
                        bounds_store.push(bounds);
                        meta_store.push((entry.path, bytes.len() as u64, is_binary, resolved, idx));
                        continue;
                    }
                }
                Err(_) if is_strict => {
                    return reject_daemon_invalid_utf8(entry.path);
                }
                Err(_) => {}
            }
        }
        meta_store.push((
            entry.path,
            bytes.len() as u64,
            is_binary,
            resolved,
            usize::MAX,
        ));
    }
    if meta_store.is_empty() {
        return Ok(());
    }
    let turnover =
        ((total_eloc_add + total_eloc_del * DELETION_TURNOVER_WEIGHT) * 100.0).round() / 100.0;
    let totals = CommitBatchTotals::new(
        total_phys_add,
        total_phys_del,
        total_eloc_add,
        total_eloc_del,
        turnover,
    );
    let mut evaluated = Vec::with_capacity(meta_store.len());
    for &(path, file_bytes, is_binary, resolved_policy, bounds_idx) in &meta_store {
        evaluated.push(fg_gate::EvaluatedArtifactEntry {
            path,
            file_bytes,
            is_binary,
            resolved_policy,
            bounds: bounds_store.get(bounds_idx).copied(),
            is_refactor_witness: false,
            is_deleted: false,
        });
    }
    let verdict = DiffBoundsGovernor::evaluate_for_tier(&fg_gate::TierBatchInput {
        tier,
        commit_type,
        is_strict,
        entries: &evaluated,
        totals: &totals,
        history_samples: &[],
        consecutive_low_turnover_commits: 0,
        overrides: &overrides,
    });
    let has_admission_block = is_strict && verdict.admission_violation.is_some();
    if !verdict.file_violations.is_empty()
        || verdict.batch_violation.is_some()
        || has_admission_block
    {
        return Err(FractalError::GateRejection {
            score: 0.0,
            violations: vec![format!(
                "FGT-GAT-001: inline commit exceeded differential/taxonomy bounds (files={}, batch={}, admission={})",
                verdict.file_violations.len(),
                verdict.batch_violation.is_some(),
                has_admission_block
            )],
        });
    }
    Ok(())
}

fn reject_daemon_oversize_entry(path: &str, byte_len: usize) -> FractalResult<()> {
    Err(FractalError::GateRejection {
        score: 0.0,
        violations: vec![format!(
            "FGT-POL-001: staged auditable/config file '{path}' ({byte_len} B) exceeds hook inspection limit under Strict governance"
        )],
    })
}

fn reject_daemon_invalid_utf8(path: &str) -> FractalResult<()> {
    Err(FractalError::GateRejection {
        score: 0.0,
        violations: vec![format!(
            "[FGT-VRF-001] {path}:1 non-UTF-8 auditable/config content is invalid under Strict governance"
        )],
    })
}

/// Audits one inline staged text entry under strict enforcement for credential leaks and shell taint.
fn check_inline_security_guards(path: &str, content: &str) -> FractalResult<()> {
    if let Some((line, reason)) = scan_content_secrets(content).into_iter().next() {
        return Err(FractalError::GateRejection {
            score: 0.0,
            violations: vec![format!("[HC-SECRET] {path}:{line} {reason}")],
        });
    }
    if let Some((line, rule_id, msg)) = scan_destructive_taint(path, content).into_iter().next() {
        return Err(FractalError::GateRejection {
            score: 0.0,
            violations: vec![format!("[{rule_id}] {path}:{line} {msg}")],
        });
    }
    Ok(())
}
