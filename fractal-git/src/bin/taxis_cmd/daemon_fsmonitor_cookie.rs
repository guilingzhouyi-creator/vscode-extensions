//! Module: taxis_cmd::daemon_fsmonitor_cookie — FSMonitor Cookie Barrier & Instance IDs
//! File Path: src/bin/taxis_cmd/daemon_fsmonitor_cookie.rs
//! Architecture Role: Provides unique monitor instance ID generation, cookie path filtering, and
//!   condvar-backed cookie barrier synchronization for zero-lag FSMonitor queries.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-PRF-001`: Low-overhead zero-lag worktree synchronization

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const COOKIE_BARRIER_TIMEOUT_MS: u64 = 50;
#[cfg_attr(not(windows), allow(dead_code))]
const MAX_SEEN_COOKIES: usize = 256;
static NEXT_INSTANCE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Generates a non-zero unique monitor instance identifier across restarts.
pub(crate) fn generate_monitor_instance_id() -> u64 {
    let seq = NEXT_INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u64, |dur| dur.as_nanos() as u64);
    let mut mixed = nanos
        ^ u64::from(std::process::id()).rotate_left(32)
        ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let out = mixed ^ (mixed >> 31);
    if out == 0 {
        1
    } else {
        out
    }
}

/// Returns `true` when `rel_path`'s basename is an internal FSMonitor sync cookie.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_cookie_rel_path(rel_path: &str) -> bool {
    let base = rel_path.rsplit('/').next().unwrap_or(rel_path);
    base.starts_with(".fsmon-cookie-") || base.starts_with(".taxis-fsmon-cookie-")
}

/// Returns `true` for daemon-owned or VCS internal subtrees excluded from dirty tracking.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_ignored_watch_rel_path(rel_path: &str) -> bool {
    matches!(
        rel_path.split('/').next().unwrap_or(""),
        ".taxis" | ".git" | ".worktrees"
    )
}

/// Resolves the worktree root associated with `git_dir`, if `git_dir` is a `.taxis`/`.git` or linked worktree.
#[must_use]
pub(crate) fn resolve_worktree_root_for_monitor(git_dir: &Path) -> Option<PathBuf> {
    if let Ok(body) = std::fs::read_to_string(git_dir.join("gitdir")) {
        let trimmed = body.lines().next().unwrap_or("").trim();
        if let Some(parent) = (!trimmed.is_empty())
            .then(|| Path::new(trimmed).parent())
            .flatten()
        {
            return Some(if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_path_buf()
            });
        }
    }
    let dir_name = git_dir.file_name().and_then(|name| name.to_str())?;
    (dir_name == ".taxis" || dir_name == ".git")
        .then(|| {
            git_dir.parent().map(|p| {
                if p.as_os_str().is_empty() {
                    PathBuf::from(".")
                } else {
                    p.to_path_buf()
                }
            })
        })
        .flatten()
}

/// Collects sorted deduplicated dirty paths and ancestor directories strictly after `since_epoch`.
pub(super) fn collect_delta_from_journal(
    journal: &std::collections::VecDeque<(u64, String)>,
    monitor_instance_id: u64,
    epochs: (u64, u64),
) -> super::FsMonitorDelta {
    let (since_epoch, current_epoch) = epochs;
    let (mut path_refs, mut dir_refs) = (Vec::new(), Vec::new());
    for (_, rel_path) in journal.iter().filter(|(ep, _)| *ep > since_epoch) {
        let mut cursor = rel_path.as_str();
        path_refs.push(cursor);
        dir_refs.push(cursor);
        while let Some(slash_idx) = cursor.rfind('/') {
            cursor = &cursor[..slash_idx];
            if !cursor.is_empty() {
                dir_refs.push(cursor);
            }
        }
    }
    path_refs.sort_unstable();
    path_refs.dedup();
    dir_refs.sort_unstable();
    dir_refs.dedup();
    super::FsMonitorDelta {
        active: true,
        monitor_instance_id,
        current_epoch,
        full_rescan_required: false,
        dirty_paths: path_refs.into_iter().map(str::to_owned).collect(),
        dirty_dirs: dir_refs.into_iter().map(str::to_owned).collect(),
    }
}

/// RAII guard ensuring temporary sync cookie files are removed on early exit.
pub(super) struct CookieFileGuard {
    pub(super) path: PathBuf,
    pub(super) armed: bool,
}

impl Drop for CookieFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Records observed cookie filenames and wakes any pending barrier waiters.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn record_observed_cookies(
    cookie_state: &(Mutex<BTreeSet<String>>, Condvar),
    paths: &mut Vec<String>,
) {
    if let Ok(mut seen) = cookie_state.0.lock() {
        if seen.len() > MAX_SEEN_COOKIES {
            seen.clear();
        }
        for mut cookie_path in paths.drain(..) {
            if let Some(slash) = cookie_path.rfind('/') {
                cookie_path.drain(..=slash);
            }
            seen.insert(cookie_path);
        }
    }
    cookie_state.1.notify_all();
}

/// Emits a temporary cookie file and blocks up to `COOKIE_BARRIER_TIMEOUT_MS` until observed.
pub(super) fn sync_cookie_barrier(
    worktree_root: &Path,
    cookie_seq: &AtomicU64,
    cookie_state: &(Mutex<BTreeSet<String>>, Condvar),
    active_and_overflow: (&AtomicBool, &AtomicU64),
) -> bool {
    let (active, overflow_epoch) = active_and_overflow;
    let (seq, pid) = (
        cookie_seq.fetch_add(1, Ordering::Relaxed) + 1,
        std::process::id(),
    );
    let taxis_dir = worktree_root.join(".taxis");
    let (cookie_name, cookie_path) = if taxis_dir.is_dir() {
        let name = format!(".fsmon-cookie-{pid}-{seq}");
        (name.clone(), taxis_dir.join(name))
    } else {
        let name = format!(".taxis-fsmon-cookie-{pid}-{seq}");
        (name.clone(), worktree_root.join(name))
    };
    let pre_overflow = overflow_epoch.load(Ordering::Acquire);
    let Ok(file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&cookie_path)
    else {
        return false;
    };
    let mut cleanup = CookieFileGuard {
        path: cookie_path,
        armed: true,
    };
    drop(file);
    if std::fs::remove_file(&cleanup.path).is_ok() {
        cleanup.armed = false;
    }
    let Ok(seen) = cookie_state.0.lock() else {
        return false;
    };
    let timeout = Duration::from_millis(COOKIE_BARRIER_TIMEOUT_MS);
    let Ok((mut seen, _)) = cookie_state.1.wait_timeout_while(seen, timeout, |set| {
        !set.contains(&cookie_name)
            && active.load(Ordering::Acquire)
            && overflow_epoch.load(Ordering::Acquire) == pre_overflow
    }) else {
        return false;
    };
    seen.remove(&cookie_name)
}
