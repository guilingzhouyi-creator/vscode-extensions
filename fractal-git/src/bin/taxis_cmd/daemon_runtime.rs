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
            IpcMessage::Ping { .. } | IpcMessage::Status { .. } | IpcMessage::DiffSlice { .. }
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
        let (txc_changed, pack_changed) = self.staleness_flags();
        if pack_changed {
            self.pack_sig = compute_pack_dir_signature(&self.git_dir);
            self.odb_router = OdbRouter::open(self.git_dir.join("objects"))
                .ok()
                .map(Arc::new);
            self.hot_caches.clear_on_pack_refresh();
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

fn pack_dir_signature_changed(
    git_dir: &Path,
    cached: (Option<SystemTime>, Option<SystemTime>),
) -> bool {
    compute_pack_dir_signature(git_dir) != cached
}

fn compute_pack_dir_signature(git_dir: &Path) -> (Option<SystemTime>, Option<SystemTime>) {
    let p = git_dir.join("objects").join("pack");
    (path_mtime(&p), path_mtime(&p.join("multi-pack-index")))
}

fn path_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
}

fn load_session_from_disk(git_dir: &Path) -> (IndxSection, InMemoryIndexTree, Option<SystemTime>) {
    let txc_path = fg_native::container_path(git_dir);
    let txc_mtime = path_mtime(&txc_path);
    let indx = if txc_path.is_file() {
        RepoDocument::load_indx_section(&txc_path).unwrap_or_default()
    } else {
        IndxSection::new()
    };
    let mut index_tree = InMemoryIndexTree::new();
    apply_container_entries(&indx, &mut index_tree);
    (indx, index_tree, txc_mtime)
}

fn apply_container_entries(indx: &IndxSection, index_tree: &mut InMemoryIndexTree) {
    for entry in indx.entries() {
        let _ = index_tree.stage_oid(&entry.path, entry.mode, entry.oid);
    }
}

fn parse_ipc_mode(mode_str: &str) -> FractalResult<FileMode> {
    match mode_str.trim() {
        "100644" => Ok(FileMode::RegularFile),
        "100755" => Ok(FileMode::ExecutableFile),
        "120000" => Ok(FileMode::Symlink),
        "160000" => Ok(FileMode::Gitlink),
        other => Err(FractalError::ObjectCodec(format!(
            "Unsupported IPC file mode '{other}'"
        ))),
    }
}

fn stage_one_entry(
    odb: &LooseOdb,
    tree: &mut InMemoryIndexTree,
    indx: &mut IndxSection,
    entry: &IpcStageEntry,
) -> FractalResult<()> {
    let mode = parse_ipc_mode(&entry.mode)?;
    let oid = match (&entry.oid, &entry.content, mode) {
        (Some(hex), _, _) => Oid::from_hex(hex)?,
        (None, Some(text), FileMode::Gitlink) => Oid::from_hex(text.trim())?,
        (None, Some(text), _) => odb.write_object_nosync(OBJ_BLOB, text.as_bytes())?,
        (None, None, _) => return Err(FractalError::ObjectCodec("Missing IPC oid".to_owned())),
    };
    tree.stage_oid(&entry.path, mode, oid)?;
    let _ = indx.upsert(NativeIndexEntry::new(entry.path.clone(), mode, oid));
    Ok(())
}

pub(crate) fn scoped_tree<'a>(
    tree: &'a InMemoryIndexTree,
    scope: Option<&str>,
) -> Cow<'a, InMemoryIndexTree> {
    match scope {
        Some(prefix) if !prefix.trim().is_empty() => Cow::Owned(tree.filter_by_scope(&[prefix])),
        _ => Cow::Borrowed(tree),
    }
}

fn format_commit_payload(
    tree_oid: &Oid,
    parent_oids: &[String],
    message: &str,
    author_meta: (&str, &str, Option<i64>, Option<&str>),
) -> FractalResult<String> {
    let (name, email, ts_opt, tz_opt) = author_meta;
    let ts = ts_opt.unwrap_or_else(current_unix_seconds);
    let tz = tz_opt.unwrap_or("+0000");
    let bad =
        |s: &str| s.trim().is_empty() || s.bytes().any(|b| matches!(b, 0 | 10 | 13 | 60 | 62));
    let tb = tz.as_bytes();
    let bad_tz =
        tb.len() != 5 || !matches!(tb[0], b'+' | b'-') || !tb[1..].iter().all(u8::is_ascii_digit);
    if bad(name) || bad(email) || message.trim().is_empty() || message.contains('\0') || bad_tz {
        return Err(FractalError::ObjectCodec(String::from(
            "Invalid IPC commit metadata",
        )));
    }
    let (clean_name, clean_email) = (name.trim(), email.trim());
    let mut header = format!("tree {}\n", tree_oid.to_hex());
    for parent_hex in parent_oids {
        append_parent_line(&mut header, &Oid::from_hex(parent_hex)?);
    }
    Ok(format!(
        "{header}author {clean_name} <{clean_email}> {ts} {tz}\ncommitter {clean_name} <{clean_email}> {ts} {tz}\n\n{message}"
    ))
}

fn append_parent_line(header: &mut String, parent_oid: &Oid) {
    header.push_str("parent ");
    header.push_str(&parent_oid.to_hex());
    header.push('\n');
}

fn resolve_head_ref(git_dir: &Path) -> Option<String> {
    let store = DiskRefStore::new(git_dir);
    match store.head().ok()? {
        fg_topology::HeadState::Symbolic { name, .. } => Some(name),
        fg_topology::HeadState::Detached(oid) => Some(oid.to_hex()),
        fg_topology::HeadState::Absent => None,
    }
}

pub(crate) fn empty_receipt(command: &str, entry_count: usize, detail: String) -> IpcDaemonReceipt {
    IpcDaemonReceipt {
        command: command.to_owned(),
        ok: true,
        latency_us: 1,
        cache_generation: 1,
        cache_hit: false,
        tree_oid: None,
        commit_oid: None,
        target_ref: None,
        entry_count,
        entries: Vec::new(),
        detail,
    }
}

pub(crate) fn finalize_receipt(
    outcome: FractalResult<IpcDaemonReceipt>,
    started: Instant,
    cache_generation: u64,
    cache_hit: bool,
) -> IpcDaemonReceipt {
    let latency_us = u64::try_from(started.elapsed().as_micros())
        .unwrap_or(u64::MAX)
        .max(1);
    let mut receipt = outcome.unwrap_or_else(|err| {
        let mut failed = empty_receipt("error", 0, err.to_string());
        failed.ok = false;
        failed
    });
    receipt.latency_us = latency_us;
    receipt.cache_generation = cache_generation;
    receipt.cache_hit = cache_hit;
    receipt
}

#[cfg(test)]
mod tests {
    use super::*;
    use fg_native::{LayoutMode, RepoLayout};
    use std::time::Duration;

    fn init_dev_repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout = RepoLayout::dev(dir.path());
        layout.initialize().expect("init native repo");
        let taxis_dir = layout.repo_dir().to_path_buf();
        (dir, taxis_dir)
    }

    fn stage_entry(path: &str, content: Option<&str>, oid: Option<String>) -> IpcStageEntry {
        IpcStageEntry {
            path: path.to_owned(),
            mode: "100644".to_owned(),
            content: content.map(str::to_owned),
            oid,
        }
    }

    #[test]
    fn refresh_from_disk_if_stale_picks_up_external_container_index_write() {
        let (_dir, taxis_dir) = init_dev_repo();
        let txc_path = fg_native::container_path(&taxis_dir);

        let blob_a = Oid::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("oid a");
        let blob_b = Oid::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").expect("oid b");
        RepoDocument::update_indx_atomic(&txc_path, |indx| {
            indx.upsert(NativeIndexEntry::new(
                "src/a.rs",
                FileMode::RegularFile,
                blob_a,
            ))
        })
        .expect("save indx 1");

        let session = DaemonHotSession::open(&taxis_dir);
        assert_eq!(session.entry_count(), 1);
        assert!(!session.refresh_from_disk_if_stale());

        std::thread::sleep(Duration::from_millis(25));
        RepoDocument::update_indx_atomic(&txc_path, |indx| {
            indx.upsert(NativeIndexEntry::new(
                "src/b.rs",
                FileMode::RegularFile,
                blob_b,
            ))
        })
        .expect("save indx 2");

        assert!(session.refresh_from_disk_if_stale());
        assert_eq!(session.entry_count(), 2);
        let core = session.core.read().expect("read");
        assert!(core.index_tree.entries().contains_key("src/b.rs"));
        assert!(!taxis_dir.join("index").exists());
        let _ = LayoutMode::Dev;
    }

    #[test]
    fn exec_commit_rejects_header_injection_and_enforces_guards() {
        let oid = Oid::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("oid");
        let ok = |n, e, tz| format_commit_payload(&oid, &[], "ok", (n, e, None, Some(tz))).is_ok();
        assert!(!ok("Evil\nRoot", "e@x", "+0000") && !ok("Agent", "a@x>", "+0000"));
        assert!(!ok("Agent", "a@x", "+0000\nbad") && ok("Agent", "a@x", "+0000"));
        let dir = tempfile::tempdir().expect("tempdir");
        let git_dir = dir.path().join(".git");
        let core = DaemonHotSession::open(&git_dir).core;
        let g = core.read().expect("read");
        let chk = |r, m| g.enforce_commit_guards(r, &[], m).is_ok();
        assert!(chk("refs/heads/main", "ok"));
        let p = fg_native::container_path(&git_dir);
        std::fs::create_dir_all(p.parent().expect("p")).expect("mkdir");
        std::fs::write(&p, b"stub").expect("txc");
        assert!(!chk("refs/heads/main", "feat: ok"));
    }

    #[test]
    fn hot_session_reuses_odb_router_when_pack_sig_is_unchanged() {
        let (_dir, taxis_dir) = init_dev_repo();
        let mut session = DaemonHotSession::open(&taxis_dir);
        let initial_ptr = session.odb_router_ptr().expect("odb router present");

        let ping = session.execute(&IpcMessage::Ping { timestamp_ms: 1 });
        assert!(ping.ok);
        let stage = session.execute(&IpcMessage::Stage {
            entries: vec![stage_entry("src/ok.rs", Some("pub fn ok() {}\n"), None)],
        });
        assert!(stage.ok);
        assert_eq!(session.odb_router_ptr(), Some(initial_ptr));
    }

    #[test]
    fn hot_caches_sieve_blob_ring_hits_on_repeated_oid_reads() {
        let (_dir, taxis_dir) = init_dev_repo();
        let odb = LooseOdb::new(&taxis_dir);
        let blob_oid = odb
            .write_object(OBJ_BLOB, b"pub fn cached_fast() -> u8 { 7 }\n")
            .expect("write blob");

        let session = DaemonHotSession::open(&taxis_dir);
        let read_blob = || {
            let core = session.core.read().expect("read");
            read_daemon_object_payload(core.odb_router.as_deref(), &core.hot_caches, &blob_oid)
                .expect("read blob")
        };
        assert_eq!(read_blob(), read_blob());
        let stats = session.hot_cache_stats().expect("stats");
        assert!(stats.blobs.entries == 1 && stats.blobs.misses >= 1 && stats.blobs.hits >= 1);
    }

    #[test]
    fn hot_caches_record_real_blob_and_commit_tree_hits_and_clear_on_refresh() {
        let (_dir, taxis_dir) = init_dev_repo();
        let mut session = DaemonHotSession::open(&taxis_dir);

        // Seed an initial commit with one tracked file on refs/heads/dev-cache so HEAD tree exists.
        let initial_commit = session.execute(&IpcMessage::Commit {
            target_ref: "refs/heads/dev-cache".to_owned(),
            parent_oids: Vec::new(),
            entries: vec![stage_entry(
                "src/base.rs",
                Some("pub fn base() -> u32 { 1 }\n"),
                None,
            )],
            message: "feat(cache): seed initial tree".to_owned(),
            author_name: "Agent".to_owned(),
            author_email: "agent@example.com".to_owned(),
            timestamp_sec: Some(1_700_000_000),
            tz_offset: Some("+0000".to_owned()),
        });
        assert!(
            initial_commit.ok,
            "initial commit failed: {}",
            initial_commit.detail
        );

        // Stage a second file into cached_indx without advancing refs/heads/dev-cache so
        // collect_guard_payloads reads both the committed HEAD tree (preflight cache) and the
        // newly staged blob (blobs cache).
        let stage = session.execute(&IpcMessage::Stage {
            entries: vec![stage_entry(
                "src/extra.rs",
                Some("pub fn extra() -> u32 { 2 }\n"),
                None,
            )],
        });
        assert!(stage.ok, "stage failed: {}", stage.detail);

        {
            let core = session.core.read().expect("read");
            for pass in 0..2 {
                let collected = core
                    .collect_guard_payloads("refs/heads/dev-cache", &[])
                    .expect("guard payload collection");
                assert_eq!(collected.len(), 1, "pass {pass}");
                assert_eq!(collected[0].path, "src/extra.rs");
            }
        }

        let stats = session.hot_cache_stats().expect("stats");
        assert!(
            stats.blobs.entries >= 1 && stats.blobs.hits >= 1,
            "blobs={:?}",
            stats.blobs
        );
        assert!(
            stats.preflight.entries == 1
                && stats.preflight.hits >= 1
                && stats.preflight.current_bytes > 0,
            "preflight={:?}",
            stats.preflight
        );

        {
            let core = session.core.read().expect("read");
            core.hot_caches.clear_on_pack_refresh();
        }
        let after_clear = session.hot_cache_stats().expect("stats after clear");
        assert_eq!(after_clear.preflight.entries, 0);
        assert_eq!(after_clear.preflight.current_bytes, 0);
        assert!(after_clear.blobs.entries >= 1);
    }

    #[test]
    fn commit_guards_inspect_oid_when_both_oid_and_content_are_supplied() {
        let (_dir, taxis_dir) = init_dev_repo();
        let odb = LooseOdb::without_cache(&taxis_dir);
        let secret_payload = format!("const KEY: &str = \"{}{}\";\n", "AK", "IAIOSFODNN7QWER1234");
        let secret_oid = odb
            .write_object(OBJ_BLOB, secret_payload.as_bytes())
            .expect("write secret blob");

        let session = DaemonHotSession::open(&taxis_dir);
        let core = session.core.read().expect("read");
        let dual_entry = vec![stage_entry(
            "src/config.rs",
            Some("pub fn benign() {}\n"),
            Some(secret_oid.to_hex()),
        )];

        let collected = core
            .collect_guard_payloads("refs/heads/dev-guard", &dual_entry)
            .expect("collect guard payloads");
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].bytes.as_ref(), secret_payload.as_bytes());

        let err = core
            .enforce_commit_guards(
                "refs/heads/dev-guard",
                &dual_entry,
                "feat(guard): test dual oid and content",
            )
            .expect_err("secret-bearing oid must be rejected even with benign inline content");
        assert!(
            matches!(err, FractalError::GateRejection { .. }),
            "expected GateRejection, got {err:?}"
        );
    }
}
