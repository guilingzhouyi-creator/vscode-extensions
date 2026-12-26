//! Integration Test: 64-bit Index Stat, Large-File Streaming, Sidecar Corruption & Cache-Tree
//! File Path: tests/rust/test_large_file_streaming_and_cache.rs
//! Architecture Role: Verifies 64-bit `IndexEntry` preservation (>= 4 GiB), 12 MiB streaming stat
//!   refresh, `worktree.txw` fail-closed corruption recovery, and `TREE` cache-tree invalidation.
//! Domain Governance Rules: FGT-COR-001, FGT-IDX-001, FGT-STO-001.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/cli_harness.rs"]
mod cli_harness;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fg_core::models::{FileMode, IndexStage, Oid};
use fg_index::{IndexEntry, IndexFingerprintInput, WorktreeSidecarCache};
use fg_native::{IndexEntry as NativeIndexEntry, IndxSection, RepoDocument, StatCache};
use tempfile::TempDir;

struct IsolatedRepo {
    _scratch_root: TempDir,
    repo_dir: PathBuf,
    empty_cfg: PathBuf,
}

impl IsolatedRepo {
    fn new(prefix: &str) -> Self {
        let scratch_root = cli_harness::test_temp_dir(prefix);
        let empty_cfg = scratch_root.path().join("empty.gitconfig");
        fs::write(&empty_cfg, "").expect("write empty global gitconfig");
        let repo_dir = scratch_root.path().join("repo");
        fs::create_dir_all(&repo_dir).expect("create repo dir");
        let repo = Self {
            _scratch_root: scratch_root,
            repo_dir,
            empty_cfg,
        };
        repo.run_ok(&["init", "--mode", "normal"]);
        repo.run_ok(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn run_ok(&self, args: &[&str]) -> String {
        let mut cmd = cli_harness::taxis_cmd_in(&self.repo_dir, args);
        cmd.env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS");
        for idx in 0..8 {
            cmd.env_remove(format!("GIT_CONFIG_KEY_{idx}"))
                .env_remove(format!("GIT_CONFIG_VALUE_{idx}"));
        }
        let output = cmd
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.empty_cfg)
            .output()
            .expect("spawn isolated taxis");
        assert!(
            output.status.success(),
            "taxis {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn status_porcelain(&self) -> Vec<String> {
        self.run_ok(&["status", "--porcelain"])
            .lines()
            .map(str::to_string)
            .collect()
    }
}

fn write_file(root: &Path, rel_path: &str, payload: &[u8]) {
    let full_path = root.join(rel_path);
    if let Some(parent) = full_path.parent() {
        fs::create_dir_all(parent).expect("create parents");
    }
    fs::write(full_path, payload).expect("write test payload");
}

fn set_mtime_secs(path: &Path, unix_secs: u64) {
    File::options()
        .write(true)
        .open(path)
        .expect("open mtime")
        .set_modified(UNIX_EPOCH + Duration::from_secs(unix_secs))
        .expect("set mtime");
}

fn load_indx_entries(repo_dir: &Path) -> Vec<NativeIndexEntry> {
    RepoDocument::load(&repo_dir.join(".taxis/repo.txc"))
        .expect("load repo.txc")
        .indx
        .entries()
        .to_vec()
}

fn compute_doc_fingerprint(entries: &[NativeIndexEntry]) -> [u8; 32] {
    let inputs: Vec<IndexFingerprintInput<'_>> = entries
        .iter()
        .map(|entry| IndexFingerprintInput {
            path: entry.path.as_str(),
            mode: entry.mode.to_u32(),
            oid: entry.oid,
            size: entry.stat.size,
            mtime_secs: entry.stat.mtime_secs,
            mtime_nanos: entry.stat.mtime_nanos,
            ctime_secs: entry.stat.ctime_secs,
            ctime_nanos: entry.stat.ctime_nanos,
            dev: entry.stat.dev,
            ino: entry.stat.ino,
            flags: entry.flags,
        })
        .collect();
    WorktreeSidecarCache::compute_index_fingerprint(&inputs)
}

#[test]
fn test_64bit_index_entry_over_4gib_and_fingerprint() {
    let blob_oid = Oid::from_bytes([0x5Au8; 20]);
    let five_gib: u64 = 5_368_709_120;
    let entry = IndexEntry {
        path: "assets/checkpoint_5gib.bin".to_string(),
        mode: FileMode::RegularFile,
        oid: blob_oid,
        stage: IndexStage::Normal,
        size: five_gib,
        mtime_seconds: 1_750_000_000,
        mtime_nanos: 123_456_789,
        ctime_seconds: 1_750_000_001,
        ctime_nanos: 987_654_321,
        dev: 42,
        ino: 9_876_543_210,
        assume_valid: false,
        skip_worktree: false,
        intent_to_add: false,
    };

    let stat = entry.stat();
    assert_eq!(
        (stat.size, stat.mtime_seconds, stat.ctime_seconds),
        (five_gib, 1_750_000_000, 1_750_000_001)
    );
    assert_eq!((stat.dev, stat.ino), (42, 9_876_543_210));

    let mut native_entry = NativeIndexEntry::new(entry.path.clone(), entry.mode, entry.oid);
    native_entry.stat = StatCache {
        mtime_secs: entry.mtime_seconds,
        mtime_nanos: entry.mtime_nanos,
        ctime_secs: entry.ctime_seconds,
        ctime_nanos: entry.ctime_nanos,
        size: entry.size,
        dev: entry.dev,
        ino: entry.ino,
        uid: 0,
        gid: 0,
    };
    let encoded = IndxSection::from_entries(vec![native_entry])
        .expect("build indx")
        .encode()
        .expect("encode");
    let decoded = IndxSection::decode(&encoded).expect("decode indx");
    let persisted = &decoded.entries()[0].stat;
    assert_eq!(
        (persisted.size, persisted.ino, persisted.dev),
        (five_gib, 9_876_543_210, 42)
    );
    assert_eq!(
        (persisted.mtime_secs, persisted.ctime_secs),
        (1_750_000_000, 1_750_000_001)
    );

    let fp_for = |mode: u32, size: u64, mtime: i64| {
        WorktreeSidecarCache::compute_index_fingerprint(&[IndexFingerprintInput {
            path: entry.path.as_str(),
            mode,
            oid: entry.oid,
            size,
            mtime_secs: mtime,
            mtime_nanos: entry.mtime_nanos,
            ctime_secs: entry.ctime_seconds,
            ctime_nanos: entry.ctime_nanos,
            dev: entry.dev,
            ino: entry.ino,
            flags: 0,
        }])
    };
    let fp_base = fp_for(
        FileMode::RegularFile.to_u32(),
        entry.size,
        entry.mtime_seconds,
    );
    assert_eq!(
        fp_base,
        fp_for(
            FileMode::RegularFile.to_u32(),
            entry.size,
            entry.mtime_seconds
        )
    );
    assert_ne!(
        fp_base,
        fp_for(
            FileMode::ExecutableFile.to_u32(),
            entry.size,
            entry.mtime_seconds
        ),
        "fingerprint must change on mode 100644 -> 100755"
    );
    assert_ne!(
        fp_base,
        fp_for(
            FileMode::RegularFile.to_u32(),
            entry.size + 1,
            entry.mtime_seconds
        )
    );
    assert_ne!(
        fp_base,
        fp_for(
            FileMode::RegularFile.to_u32(),
            entry.size,
            entry.mtime_seconds + 1
        )
    );
}

#[test]
fn test_large_binary_streaming_and_indx_stat_refresh() {
    let repo = IsolatedRepo::new("lf_stream_");
    let blob_size: usize = 12 * 1024 * 1024;
    let mut blob_bytes = vec![0xA5u8; blob_size];
    blob_bytes[0] = 0x00;
    blob_bytes[1] = 0xFF;
    blob_bytes[blob_size - 1] = 0x5A;

    let blob_path = repo.repo_dir.join("big_blob.bin");
    write_file(&repo.repo_dir, "big_blob.bin", &blob_bytes);
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after epoch")
        .as_secs();
    let initial_secs = now_secs.saturating_sub(60);
    let bumped_secs = initial_secs + 5;
    set_mtime_secs(&blob_path, initial_secs);

    repo.run_ok(&["add", "big_blob.bin"]);
    let commit_msg = cli_harness::compliant_msg("feat(blob): commit 12 MiB binary", "big_blob.bin");
    repo.run_ok(&["commit", "-m", &commit_msg]);

    set_mtime_secs(&blob_path, bumped_secs);
    let run1 = repo.status_porcelain();
    assert!(run1.is_empty(), "Run 1 status must be clean: {run1:?}");

    let entries = load_indx_entries(&repo.repo_dir);
    let tracked = entries
        .iter()
        .find(|entry| entry.path == "big_blob.bin")
        .expect("big_blob.bin in INDX");
    assert_eq!(tracked.stat.size, blob_size as u64);
    assert_eq!(
        tracked.stat.mtime_secs, bumped_secs as i64,
        "INDX stat mtime must refresh"
    );

    let sidecar_path = repo.repo_dir.join(".taxis/cache/worktree.txw");
    assert!(
        sidecar_path.is_file(),
        "status must create .taxis/cache/worktree.txw"
    );
    let expected_fp = compute_doc_fingerprint(&entries);
    assert!(
        WorktreeSidecarCache::load_if_valid(&sidecar_path, &expected_fp).is_some(),
        "worktree.txw must pass load_if_valid"
    );

    let run2 = repo.status_porcelain();
    assert!(run2.is_empty(), "Run 2 status must stay clean: {run2:?}");
}

#[test]
fn test_worktree_txw_corruption_and_tamper_fail_closed_recovery() {
    let repo = IsolatedRepo::new("lf_corrupt_");
    write_file(&repo.repo_dir, "tracked.txt", b"original content\n");
    repo.run_ok(&["add", "tracked.txt"]);
    let commit_msg = cli_harness::compliant_msg("feat(cache): commit tracked file", "tracked.txt");
    repo.run_ok(&["commit", "-m", &commit_msg]);
    assert!(repo.status_porcelain().is_empty());

    let sidecar_path = repo.repo_dir.join(".taxis/cache/worktree.txw");
    assert!(
        sidecar_path.is_file(),
        "status must persist worktree.txw before tamper test"
    );
    let expected_fp = compute_doc_fingerprint(&load_indx_entries(&repo.repo_dir));
    let mut flipped = fs::read(&sidecar_path).expect("read existing worktree.txw");
    let mid = flipped.len() / 2;
    flipped[mid] ^= 0xFF;
    let truncated = b"TXWC\x02\x00\x00\x00trunc".to_vec();
    let mut bad_magic = vec![0u8; 64];
    bad_magic[..4].copy_from_slice(b"NOPE");

    write_file(&repo.repo_dir, "tracked.txt", b"modified after tamper\n");
    for corrupt_bytes in [flipped, truncated, bad_magic] {
        fs::write(&sidecar_path, &corrupt_bytes).expect("write corrupted worktree.txw");
        assert!(WorktreeSidecarCache::load_if_valid(&sidecar_path, &expected_fp).is_none());
        assert_eq!(repo.status_porcelain(), vec![" M tracked.txt"]);
    }
}

#[test]
fn test_cache_tree_invalidation_after_stage_and_modify() {
    let repo = IsolatedRepo::new("lf_tree_");
    write_file(&repo.repo_dir, "a/1.txt", b"a-v1\n");
    write_file(&repo.repo_dir, "b/2.txt", b"b-v1\n");
    repo.run_ok(&["add", "a/1.txt", "b/2.txt"]);
    let commit_msg = cli_harness::compliant_msg("feat(tree): seed multi-dir repo", "a/1.txt");
    repo.run_ok(&["commit", "-m", &commit_msg]);
    assert!(repo.status_porcelain().is_empty());

    let sidecar_path = repo.repo_dir.join(".taxis/cache/worktree.txw");
    assert!(sidecar_path.is_file(), "status must create worktree.txw");
    let fp_before = compute_doc_fingerprint(&load_indx_entries(&repo.repo_dir));
    let sidecar_before = WorktreeSidecarCache::load_if_valid(&sidecar_path, &fp_before)
        .expect("load valid worktree.txw before add");
    let tree_before = sidecar_before
        .cache_tree
        .expect("cache_tree persisted on disk");
    assert!(tree_before.is_valid());
    let old_a_oid = tree_before.lookup_dir("a").expect("dir a node").tree_oid;
    let old_b_oid = tree_before.lookup_dir("b").expect("dir b node").tree_oid;

    write_file(&repo.repo_dir, "a/1.txt", b"a-v2-staged\n");
    repo.run_ok(&["add", "a/1.txt"]);
    let fp_after = compute_doc_fingerprint(&load_indx_entries(&repo.repo_dir));
    assert!(
        WorktreeSidecarCache::load_if_valid(&sidecar_path, &fp_after).is_none(),
        "stale worktree.txw must fail closed after staging a/1.txt"
    );
    assert_eq!(repo.status_porcelain(), vec!["M  a/1.txt"]);

    let sidecar_after = WorktreeSidecarCache::load_if_valid(&sidecar_path, &fp_after)
        .expect("status must rebuild worktree.txw for new INDX fingerprint");
    let tree_after = sidecar_after
        .cache_tree
        .expect("rebuilt cache_tree present");
    assert_ne!(
        tree_after.lookup_dir("a").expect("dir a rebuilt").tree_oid,
        old_a_oid
    );
    assert_eq!(
        tree_after
            .lookup_dir("b")
            .expect("dir b preserved")
            .tree_oid,
        old_b_oid
    );
}
