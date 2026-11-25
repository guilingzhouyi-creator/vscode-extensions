//! Module: fractal_git::bench::cache_bench_ops — L2 Warm-Slot Reslice & VFS Overlay Benchmarks
//! File Path: src/bench/cache_bench_ops.rs
//! Architecture Role: Executes incremental warm-slot 20-diff projection benchmarks and
//!   100-step TXOV overlay write/read/stat/diff/persist cycles for `taxis bench --cache`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use fg_core::models::{FileMode, Oid};
use fg_core::traits::OdbStore;
use fg_storage::{
    reslice_slot_incremental, vfs_diff_summary, vfs_read, vfs_stat, vfs_write, BaseTreeEntry,
    EphemeralOverlay, LooseOdb, MaterializeTargetKind, MaterializedBlobPool, OdbRouter,
    OverlayStore, ResliceTargetEntry, SlotManifestEntry,
};

use super::cache_bench::{
    build_bench_blob, build_metric, indexed_file_name, BenchDirGuard, CacheBenchMetric,
};
use crate::bench::e2e::create_bench_temp_dir;

pub(super) fn bench_worktree_reslice_warm_slot_20diff() -> CacheBenchMetric {
    const TOTAL_FILES: usize = 100;
    const CHANGED_FILES: usize = 20;
    let scratch_path = create_bench_temp_dir("cache_bench_l2").expect("create l2 bench dir");
    let _guard = BenchDirGuard(scratch_path.clone());
    let repo_dir = scratch_path.join("repo");
    let slot_dir = scratch_path.join("warm_slot");
    let _ = fs::create_dir_all(repo_dir.join("objects"));
    let _ = fs::create_dir_all(slot_dir.join("module"));

    let odb_write = LooseOdb::new(&repo_dir);
    let pool = MaterializedBlobPool::open(repo_dir.join("cache/blobs"), 16 * 1024 * 1024);
    let mut prev_manifest = Vec::with_capacity(TOTAL_FILES);
    let mut target_entries = Vec::with_capacity(TOTAL_FILES);
    for idx in 0..TOTAL_FILES {
        seed_reslice_entry(
            idx,
            CHANGED_FILES,
            &odb_write,
            &pool,
            &slot_dir,
            &mut prev_manifest,
            &mut target_entries,
        );
    }

    let router = OdbRouter::open(repo_dir.join("objects")).expect("open router");
    let started = Instant::now();
    let stats =
        reslice_slot_incremental(&slot_dir, &prev_manifest, &target_entries, &router, &pool)
            .expect("reslice incremental");
    let duration = started.elapsed();
    assert_eq!(stats.noop_files, TOTAL_FILES - CHANGED_FILES);
    assert_eq!(stats.diff_written, CHANGED_FILES);

    build_metric(
        "worktree_reslice_warm_slot_20diff",
        TOTAL_FILES,
        duration,
        format!(
            "noop={}, diff_written={}, cas_hits={}",
            stats.noop_files, stats.diff_written, stats.cas_hits
        ),
    )
}

#[cold]
fn seed_reslice_entry(
    idx: usize,
    changed_files: usize,
    odb_write: &LooseOdb,
    pool: &MaterializedBlobPool,
    slot_dir: &Path,
    prev_manifest: &mut Vec<SlotManifestEntry>,
    target_entries: &mut Vec<ResliceTargetEntry>,
) {
    let rel_path = indexed_file_name("module/file", idx);
    let base_payload = build_bench_blob(idx, 1024);
    let base_oid = odb_write
        .write_object("blob", &base_payload)
        .expect("write base");
    let _ = pool
        .populate_and_materialize(
            &base_oid,
            &base_payload,
            &slot_dir.join(&rel_path),
            MaterializeTargetKind::ReadOnlyGhost,
        )
        .expect("seed slot");
    prev_manifest.push(SlotManifestEntry {
        rel_path: rel_path.clone(),
        oid: base_oid,
        mode: FileMode::RegularFile,
        size: 1024,
        in_scope: false,
    });
    let next_oid = if idx < changed_files {
        odb_write
            .write_object("blob", &build_bench_blob(idx + 500, 1024))
            .expect("write next")
    } else {
        base_oid
    };
    target_entries.push(ResliceTargetEntry {
        rel_path,
        oid: next_oid,
        mode: FileMode::RegularFile,
        size: 1024,
        in_scope: idx < changed_files,
    });
}

pub(super) fn bench_daemon_vfs_overlay_100steps() -> CacheBenchMetric {
    const STEPS: usize = 100;
    const SLOTS: usize = 8;
    let scratch_path = create_bench_temp_dir("cache_bench_vfs").expect("create vfs bench dir");
    let _guard = BenchDirGuard(scratch_path.clone());
    let repo_dir = scratch_path.join("repo");
    let _ = fs::create_dir_all(repo_dir.join("objects"));
    let odb_write = LooseOdb::new(&repo_dir);

    let mut base_tree = BTreeMap::new();
    let mut slot_paths = Vec::with_capacity(SLOTS);
    for idx in 0..SLOTS {
        let rel_path = indexed_file_name("src/unit", idx);
        let oid = odb_write
            .write_object("blob", b"fn base() -> u32 { 1 }\n")
            .expect("write base");
        base_tree.insert(
            rel_path.clone(),
            BaseTreeEntry {
                oid,
                mode: FileMode::RegularFile,
            },
        );
        slot_paths.push(rel_path);
    }

    let payloads: Vec<Vec<u8>> = (0..STEPS).map(|idx| build_bench_blob(idx, 256)).collect();
    let router = OdbRouter::open(repo_dir.join("objects")).expect("open router");
    let store = OverlayStore::open(scratch_path.join("overlays"));
    let mut overlay = EphemeralOverlay::empty(Oid::ZERO, 0);

    let started = Instant::now();
    for (step, payload) in payloads.into_iter().enumerate() {
        step_vfs_cycle(
            &store,
            &mut overlay,
            &base_tree,
            &router,
            &slot_paths[step % SLOTS],
            payload,
        );
    }
    let duration = started.elapsed();

    build_metric(
        "daemon_vfs_overlay_100steps",
        STEPS,
        duration,
        format!("steps={STEPS}, active_entries={}", overlay.entries.len()),
    )
}

fn step_vfs_cycle(
    store: &OverlayStore,
    overlay: &mut EphemeralOverlay,
    base_tree: &BTreeMap<String, BaseTreeEntry>,
    router: &OdbRouter,
    rel_path: &str,
    payload: Vec<u8>,
) {
    vfs_write(overlay, rel_path, payload, FileMode::RegularFile).expect("vfs write");
    let _ = vfs_read(base_tree, overlay, router, rel_path).expect("vfs read");
    let _ = vfs_stat(base_tree, overlay, router, rel_path).expect("vfs stat");
    let _ = vfs_diff_summary(base_tree, overlay);
    store.save("bench-session", overlay).expect("save overlay");
}
