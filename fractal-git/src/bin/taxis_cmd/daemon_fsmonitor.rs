//! Module: taxis_cmd::daemon_fsmonitor — Resident OS-Native Worktree FSMonitor
//! File Path: src/bin/taxis_cmd/daemon_fsmonitor.rs
//! Architecture Role: Maintains an epoch-indexed bounded dirty-path journal fed by OS-native
//!   directory change notifications with a cookie synchronization barrier for zero-lag queries.
//! Dependencies & Triggers: Owned by `DaemonHotSession`; queried via `QueryFsMonitorDirty`.
//! Responsibilities: Generate unique instance IDs, synchronize OS watcher delivery via cookies,
//!   filter internal paths, track overflow epochs, and join cleanly on drop.
//! Exit Semantics & Design Rationale: Fails closed with `full_rescan_required = true` on overflow,
//!   instance mismatch, cookie timeout, or inactive platform fallback (`FGT-PRF-001`).

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

#[path = "daemon_fsmonitor_cookie.rs"]
mod cookie;
#[cfg(windows)]
#[path = "daemon_fsmonitor_win.rs"]
mod win;

use cookie::{
    collect_delta_from_journal, generate_monitor_instance_id, record_observed_cookies,
    sync_cookie_barrier,
};
pub(crate) use cookie::{
    is_cookie_rel_path, is_ignored_watch_rel_path, resolve_worktree_root_for_monitor,
};

/// Maximum per-event records retained before triggering an overflow epoch reset.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_DIRTY_RECORDS: usize = 16_384;

/// Incremental worktree change delta returned by the daemon OS-native FSMonitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FsMonitorDelta {
    pub(crate) active: bool,
    pub(crate) monitor_instance_id: u64,
    pub(crate) current_epoch: u64,
    pub(crate) full_rescan_required: bool,
    pub(crate) dirty_paths: Vec<String>,
    pub(crate) dirty_dirs: Vec<String>,
}

impl FsMonitorDelta {
    fn rescan(active: bool, monitor_instance_id: u64, current_epoch: u64) -> Self {
        Self {
            active,
            monitor_instance_id,
            current_epoch,
            full_rescan_required: true,
            dirty_paths: Vec::new(),
            dirty_dirs: Vec::new(),
        }
    }
}

/// Thread-safe epoch-indexed dirty-path journal shared with the background watcher.
pub(crate) struct FsMonitorState {
    instance_id: u64,
    worktree_root: PathBuf,
    active: AtomicBool,
    watch_epoch: AtomicU64,
    overflow_epoch: AtomicU64,
    events: Mutex<VecDeque<(u64, String)>>,
    cookie_seq: AtomicU64,
    cookie_state: (Mutex<BTreeSet<String>>, Condvar),
}

impl FsMonitorState {
    /// Creates a new journal state (`watch_epoch = 1` when active, `0` when inactive).
    #[must_use]
    pub(crate) fn new(initially_active: bool, worktree_root: PathBuf, instance_id: u64) -> Self {
        Self {
            instance_id,
            worktree_root,
            active: AtomicBool::new(initially_active),
            watch_epoch: AtomicU64::new(u64::from(initially_active)),
            overflow_epoch: AtomicU64::new(0),
            events: Mutex::new(VecDeque::with_capacity(256)),
            cookie_seq: AtomicU64::new(0),
            cookie_state: (Mutex::new(BTreeSet::new()), Condvar::new()),
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn set_active(&self, enabled: bool) {
        if enabled && self.watch_epoch.load(Ordering::Acquire) == 0 {
            let _ = self
                .watch_epoch
                .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
        }
        self.active.store(enabled, Ordering::Release);
        if !enabled {
            self.cookie_state.1.notify_all();
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn reset_overflow_locked(&self, guard: &mut VecDeque<(u64, String)>) {
        guard.clear();
        let next_epoch = self.watch_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.overflow_epoch.store(next_epoch, Ordering::Release);
    }

    /// Marks a kernel or journal overflow, clearing buffered events and bumping `overflow_epoch`.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn mark_overflow(&self) {
        if let Ok(mut guard) = self.events.lock() {
            self.reset_overflow_locked(&mut guard);
        }
        self.cookie_state.1.notify_all();
    }

    /// Appends normalized paths to the journal, then signals any observed cookie barriers.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn record_batch(&self, paths: &mut Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let mut cookie_count = 0usize;
        for idx in 0..paths.len() {
            if is_cookie_rel_path(&paths[idx]) {
                paths.swap(cookie_count, idx);
                cookie_count += 1;
            }
        }
        let real_count = paths[cookie_count..]
            .iter()
            .filter(|rel| !is_ignored_watch_rel_path(rel))
            .count();
        if real_count > 0 {
            if let Ok(mut guard) = self.events.lock() {
                if guard.len().saturating_add(real_count) > MAX_DIRTY_RECORDS {
                    self.reset_overflow_locked(&mut guard);
                } else {
                    for rel_path in paths
                        .drain(cookie_count..)
                        .filter(|rel| !is_ignored_watch_rel_path(rel))
                    {
                        guard.push_back((
                            self.watch_epoch.fetch_add(1, Ordering::AcqRel) + 1,
                            rel_path,
                        ));
                    }
                }
            }
        }
        paths.truncate(cookie_count);
        if !paths.is_empty() {
            record_observed_cookies(&self.cookie_state, paths);
        }
    }

    /// Queries dirty paths and directories observed strictly after `(since_instance_id, since_epoch)`.
    #[must_use]
    pub(crate) fn query_since(&self, since_instance_id: u64, since_epoch: u64) -> FsMonitorDelta {
        if !self.active.load(Ordering::Acquire) {
            return FsMonitorDelta::rescan(false, 0, 0);
        }
        if since_instance_id == 0 || since_instance_id != self.instance_id || since_epoch == 0 {
            return FsMonitorDelta::rescan(
                true,
                self.instance_id,
                self.watch_epoch.load(Ordering::Acquire),
            );
        }
        if !self.worktree_root.as_os_str().is_empty()
            && !sync_cookie_barrier(
                &self.worktree_root,
                &self.cookie_seq,
                &self.cookie_state,
                (&self.active, &self.overflow_epoch),
            )
        {
            let active = self.active.load(Ordering::Acquire);
            return FsMonitorDelta::rescan(
                active,
                if active { self.instance_id } else { 0 },
                if active {
                    self.watch_epoch.load(Ordering::Acquire)
                } else {
                    0
                },
            );
        }
        let Ok(guard) = self.events.lock() else {
            return FsMonitorDelta::rescan(false, 0, self.watch_epoch.load(Ordering::Acquire));
        };
        let (current_epoch, overflow_epoch) = (
            self.watch_epoch.load(Ordering::Acquire),
            self.overflow_epoch.load(Ordering::Acquire),
        );
        if since_epoch < overflow_epoch
            || since_epoch > current_epoch
            || guard
                .front()
                .is_some_and(|e| e.0 > since_epoch.saturating_add(1))
        {
            return FsMonitorDelta::rescan(true, self.instance_id, current_epoch);
        }
        collect_delta_from_journal(&guard, self.instance_id, (since_epoch, current_epoch))
    }
}

struct FsMonitorInner {
    state: Arc<FsMonitorState>,
    #[cfg(windows)]
    _backend: Option<win::WindowsWatchStop>,
}

/// Cloneable `Arc`-backed handle to the daemon's OS-native worktree FSMonitor.
#[derive(Clone)]
pub(crate) struct DaemonFsMonitor {
    inner: Arc<FsMonitorInner>,
}

impl DaemonFsMonitor {
    /// Starts watching `worktree_root` on supported platforms, or returns an inactive fallback.
    #[must_use]
    pub(crate) fn start(worktree_root: &Path) -> Self {
        let state = Arc::new(FsMonitorState::new(
            false,
            worktree_root.to_path_buf(),
            generate_monitor_instance_id(),
        ));
        #[cfg(windows)]
        let backend = win::start_windows_watcher(worktree_root, Arc::clone(&state));
        #[cfg(not(windows))]
        let _ = worktree_root;
        Self {
            inner: Arc::new(FsMonitorInner {
                state,
                #[cfg(windows)]
                _backend: backend,
            }),
        }
    }

    /// Constructs an inactive monitor (for bare repositories without a worktree).
    #[must_use]
    pub(crate) fn inactive() -> Self {
        let state = Arc::new(FsMonitorState::new(false, PathBuf::new(), 0));
        Self {
            inner: Arc::new(FsMonitorInner {
                state,
                #[cfg(windows)]
                _backend: None,
            }),
        }
    }

    /// Queries incremental dirty worktree changes strictly after `(since_instance_id, since_epoch)`.
    #[must_use]
    pub(crate) fn query_since(&self, since_instance_id: u64, since_epoch: u64) -> FsMonitorDelta {
        self.inner.state.query_since(since_instance_id, since_epoch)
    }
}

#[cfg(test)]
#[path = "daemon_fsmonitor_tests.rs"]
mod tests;
