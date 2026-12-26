//! Unit & platform integration tests for `daemon_fsmonitor`.

use super::*;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[test]
fn overflow_and_instance_mismatch_invalidate_prior_epochs() {
    let id = generate_monitor_instance_id();
    let state = FsMonitorState::new(true, PathBuf::new(), id);
    let init = state.query_since(0, 0);
    assert!(init.active && init.full_rescan_required && init.monitor_instance_id == id);
    state.record_batch(&mut vec![String::from("src/a.rs"), String::from("sub")]);
    let mid = state.query_since(id, init.current_epoch);
    assert!(
        !mid.full_rescan_required
            && mid.dirty_paths == vec!["src/a.rs", "sub"]
            && mid.dirty_dirs == vec!["src", "src/a.rs", "sub"]
    );
    assert!(
        state
            .query_since(id.wrapping_add(1), init.current_epoch)
            .full_rescan_required
    );
    state.mark_overflow();
    let after_old = state.query_since(id, init.current_epoch);
    assert!(after_old.full_rescan_required && after_old.current_epoch > init.current_epoch);
    let after_new = state.query_since(id, after_old.current_epoch);
    assert!(!after_new.full_rescan_required && after_new.dirty_paths.is_empty());
}

#[cfg(windows)]
#[test]
fn windows_watcher_cookie_barrier_and_restart_nonce_work_without_sleep() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join(".taxis")).expect("mkdir .taxis");
    std::fs::create_dir_all(root.join("src")).expect("mkdir src");
    let monitor = DaemonFsMonitor::start(root);
    let base = monitor.query_since(0, 0);
    assert!(base.active && base.monitor_instance_id != 0 && base.current_epoch >= 1);
    let (target, renamed) = (root.join("src/watched.txt"), root.join("src/renamed.txt"));
    std::fs::write(&target, b"v1").expect("create");
    std::fs::write(&target, b"v2").expect("modify");
    std::fs::rename(&target, &renamed).expect("rename");
    std::fs::remove_file(&renamed).expect("delete");
    std::fs::write(root.join(".taxis/ignored.tmp"), b"noise").expect("ignored");
    let delta = monitor.query_since(base.monitor_instance_id, base.current_epoch);
    assert!(delta.active && !delta.full_rescan_required);
    assert!(
        delta.dirty_paths.iter().any(|p| p == "src/watched.txt")
            && delta.dirty_paths.iter().any(|p| p == "src/renamed.txt")
    );
    assert!(
        delta.dirty_dirs.iter().any(|d| d == "src")
            && !delta.dirty_paths.iter().any(|p| p.starts_with(".taxis"))
    );
    let drop_start = Instant::now();
    drop(monitor);
    assert!(drop_start.elapsed() < Duration::from_secs(2));
    let restarted = DaemonFsMonitor::start(root);
    let stale = restarted.query_since(base.monitor_instance_id, delta.current_epoch);
    assert!(
        stale.active
            && stale.full_rescan_required
            && stale.monitor_instance_id != base.monitor_instance_id
    );
}
