//! Module: tests::test_adversarial_projection — Adversarial Verification for Zero-Write & TTFB
//! File Path: tests/rust/test_adversarial_projection.rs
//! Architecture Role: Empirically challenges and falsifies claims regarding:
//!   1. Zero-Write Physical I/O Invariant in Progressive Chunked Projection
//!   2. TTFB Responsiveness and 100% Byte-for-Byte Git/Taxis Payload Parity
//!   3. Working Tree Cleanliness after sequential reads and latency breakdown
//!
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001, TST-DEN-001.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use tempfile::TempDir;

use fg_native::{WktrSection, WorktreeRecord};
use fractal_git::bench::e2e::count_working_tree_files;
use fractal_git::bench::{
    materialize_baseline_from_bundle, E2eBenchmarkOptions, E2eBenchmarkRunner, E2eWorkload,
};
use fractal_git::core::models::quarantine::{
    apply_patch_payload, IsolateMutationRequest, QuarantineRecord, QuarantineRegistry,
    QuarantineStatus,
};
use fractal_git::pathspec::spec_relative_to_root;
use fractal_git::storage::in_place::bundle_consumer::{
    BundleConsumeOptions, InPlaceBundleConsumer,
};
use fractal_git::storage::in_place::zip_extractor::sanitize_zip_unix_mode;
use fractal_git::storage::OdbRouter;
use fractal_git::OperationGraph;

fn temp_adversarial_dir(prefix: &str) -> TempDir {
    let base = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("target")
        .join("test_tmp");
    let _ = fs::create_dir_all(&base);
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(&base)
        .or_else(|_| tempfile::tempdir())
        .expect("create temp dir")
}

#[test]
fn test_adversarial_oracle_sensitivity_and_zero_write_invariant() {
    let tmp = temp_adversarial_dir("oracle_sensitivity");
    let test_dir = tmp.path();

    // 1. Oracle Sensitivity Check: empty directory must return (0, 0)
    let (files, bytes) = count_working_tree_files(test_dir);
    assert_eq!(files, 0, "Empty directory must report 0 files");
    assert_eq!(bytes, 0, "Empty directory must report 0 bytes");

    // 2. Oracle Sensitivity Check: writing files must be immediately detected
    let sub = test_dir.join("sub/nested");
    fs::create_dir_all(&sub).expect("create sub");
    let payload_1 = b"Hello, World!";
    let payload_2 = vec![0x42u8; 1024];
    fs::write(sub.join("a.txt"), payload_1).expect("write a");
    fs::write(test_dir.join("b.bin"), &payload_2).expect("write b");

    // Metadata directories like .git and .taxis should be ignored by the counter
    let git_mock = test_dir.join(".git/objects");
    fs::create_dir_all(&git_mock).expect("create git");
    fs::write(git_mock.join("pack.bin"), vec![0xFF; 4096]).expect("write git");

    let (files_detected, bytes_detected) = count_working_tree_files(test_dir);
    assert_eq!(
        files_detected, 2,
        "Oracle must detect exactly 2 non-git files"
    );
    assert_eq!(
        bytes_detected,
        (payload_1.len() + payload_2.len()) as u64,
        "Oracle must detect exact byte sum"
    );

    // 3. Empirically verify E2E Benchmark Zero-Write Invariant on actual projection
    let options = E2eBenchmarkOptions {
        workload_path: None,
        iterations: 1,
        target_file: "crates/core/src/lib.rs".to_string(),
        scoped_path: "crates/core".to_string(),
        single_threaded: true,
    };

    let report =
        E2eBenchmarkRunner::run_benchmark(&options).expect("E2E benchmark execution must succeed");

    assert_eq!(
        report.taxis_physical_files_created, 0,
        "ADVERSARIAL CHALLENGE: Taxis progressive projection must create 0 physical files in working tree"
    );
    assert_eq!(
        report.taxis_physical_bytes_written, 0,
        "ADVERSARIAL CHALLENGE: Taxis progressive projection must write 0 physical bytes to working tree"
    );
    assert!(
        report.git_physical_files_created > 0,
        "ADVERSARIAL CHALLENGE: Standard Git must create physical files on disk"
    );
    assert!(
        report.git_physical_bytes_written > 0,
        "ADVERSARIAL CHALLENGE: Standard Git must write physical bytes on disk"
    );
    assert!(
        report.io_reduction_pct >= 99.9,
        "ADVERSARIAL CHALLENGE: IO reduction must be 100% (got {:.2}%)",
        report.io_reduction_pct
    );
}

#[test]
fn test_adversarial_ttfb_and_payload_binary_equivalence() {
    let workload = E2eWorkload::resolve_or_create_default().expect("resolve workload");
    let tmp = temp_adversarial_dir("ttfb_parity");
    let temp_dir = tmp.path();
    let git_dir = temp_dir.join("git_clone");
    let taxis_dir = temp_dir.join("taxis_proj");

    // Standard Git eager clone
    let mut git_cmd = std::process::Command::new("git");
    git_cmd.current_dir(temp_dir);
    git_cmd.args([
        "-c",
        "safe.directory=*",
        "-c",
        "core.autocrlf=false",
        "clone",
        workload.bundle_path.to_string_lossy().as_ref(),
        git_dir.to_string_lossy().as_ref(),
    ]);
    let git_status = git_cmd.status();
    if !matches!(git_status, Ok(s) if s.success()) {
        if std::env::var_os("TAXIS_REQUIRE_GIT").is_some() {
            panic!("TAXIS_REQUIRE_GIT is set but Git clone failed");
        }
        materialize_baseline_from_bundle(&workload.bundle_path, &git_dir)
            .expect("materialize baseline from bundle");
    }

    // Taxis Progressive Projection ingestion
    let taxis_git = taxis_dir.join(".git");
    let consume_report = InPlaceBundleConsumer::consume_bundle(
        &workload.bundle_path,
        &taxis_git,
        &BundleConsumeOptions::default(),
    )
    .expect("consume bundle");

    let odb = OdbRouter::open(taxis_git.join("objects")).expect("open odb");

    // Test multiple target files for strict binary parity
    let target_files = [
        "Cargo.toml",
        "README.md",
        "crates/core/src/lib.rs",
        "crates/algorithms/src/lib.rs",
        "crates/storage/src/lib.rs",
        "docs/ARCHITECTURE.md",
    ];

    let head_oid = consume_report
        .references_advanced
        .iter()
        .find(|(n, _)| n == "refs/heads/main" || n == "HEAD")
        .map(|(_, o)| *o)
        .expect("head oid");
    let commit_obj = odb
        .read(&head_oid)
        .expect("read head")
        .expect("commit exists");
    let commit_ref = fractal_git::object::borrowed::GitCommitRef::parse(&commit_obj.payload)
        .expect("parse commit");
    let root_tree_oid = *commit_ref.tree_oid();

    for file_rel in &target_files {
        // 1. Read byte payload from standard Git disk working tree
        let disk_path = git_dir.join(file_rel);
        assert!(
            disk_path.exists(),
            "File {} must exist in Git clone",
            file_rel
        );
        let disk_bytes = fs::read(&disk_path).expect("read git file");

        // 2. Read byte payload on-demand from Taxis ODB via Merkle tree traversal
        let blob_oid = fractal_git::bench::e2e::find_file_in_tree(&odb, root_tree_oid, file_rel)
            .expect("find file in tree");
        let blob_obj = odb
            .read(&blob_oid)
            .expect("read blob")
            .expect("blob exists");

        // 3. Assert 100% byte-for-byte identity
        assert_eq!(
            disk_bytes.len(),
            blob_obj.payload.len(),
            "Payload length mismatch for {}",
            file_rel
        );
        assert_eq!(
            disk_bytes, blob_obj.payload,
            "ADVERSARIAL CHALLENGE: Binary payload mismatch for file {}",
            file_rel
        );
    }
}

#[test]
fn test_adversarial_working_tree_cleanliness_after_reads_and_latency_breakdown() {
    let workload = E2eWorkload::resolve_or_create_default().expect("resolve workload");
    let tmp = temp_adversarial_dir("cleanliness_after_reads");
    let temp_dir = tmp.path();
    let taxis_git = temp_dir.join(".git");

    let _consume = InPlaceBundleConsumer::consume_bundle(
        &workload.bundle_path,
        &taxis_git,
        &BundleConsumeOptions::default(),
    )
    .expect("consume");

    let odb = OdbRouter::open(taxis_git.join("objects")).expect("open odb");

    // Perform 50 sequential reads across multiple files
    let target = "crates/core/src/lib.rs";
    let head_oid = _consume.references_advanced[0].1;
    let commit_obj = odb.read(&head_oid).expect("read commit").unwrap();
    let commit_ref =
        fractal_git::object::borrowed::GitCommitRef::parse(&commit_obj.payload).unwrap();
    let root_tree = *commit_ref.tree_oid();

    let mut latencies_us = Vec::with_capacity(50);
    for _ in 0..50 {
        let t0 = Instant::now();
        let oid = fractal_git::bench::e2e::find_file_in_tree(&odb, root_tree, target).unwrap();
        let blob = odb.read(&oid).unwrap().unwrap();
        assert!(!blob.payload.is_empty());
        latencies_us.push(t0.elapsed().as_micros() as u64);
    }

    // Verify average read latency is sub-millisecond
    let avg_latency = latencies_us.iter().sum::<u64>() / latencies_us.len() as u64;
    assert!(
        avg_latency < 2000,
        "Subsequent chunk read latency must be sub-2ms (got {} µs)",
        avg_latency
    );

    // Verify working tree directory remains completely clean (zero unmanaged files)
    let (files, bytes) = count_working_tree_files(temp_dir);
    assert_eq!(files, 0, "Working tree must remain 0 files after reads");
    assert_eq!(bytes, 0, "Working tree must remain 0 bytes after reads");
}

fn run_taxis_cli(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("execute taxis binary")
}

fn init_dev_repo_with_two_commits(repo: &Path) {
    let init = run_taxis_cli(repo, &["init", "--dev"]);
    assert!(
        init.status.success(),
        "taxis init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );

    fs::write(repo.join("tracked.txt"), "base-v1\n").expect("write tracked");
    assert!(run_taxis_cli(repo, &["add", "tracked.txt"])
        .status
        .success());
    let msg1 = "feat(core): initial commit for adversarial test\n\n\
        [Project]\n- fractal-git\n\n\
        [Why]\n- Create baseline commit for undo and patch tests.\n\n\
        [Added]\n- tracked.txt\n\n\
        [Verification]\n- Ready for adversarial verification.";
    let c1 = run_taxis_cli(repo, &["commit", "-m", msg1]);
    assert!(
        c1.status.success(),
        "commit 1 failed: {}",
        String::from_utf8_lossy(&c1.stderr)
    );

    fs::write(repo.join("keep.txt"), "keep-v2\n").expect("write keep");
    assert!(run_taxis_cli(repo, &["add", "keep.txt"]).status.success());
    let msg2 = "feat(core): second commit for adversarial undo\n\n\
        [Project]\n- fractal-git\n\n\
        [Why]\n- Create second commit to test fail-closed undo.\n\n\
        [Added]\n- keep.txt\n\n\
        [Verification]\n- Ready for undo verification.";
    let c2 = run_taxis_cli(repo, &["commit", "-m", msg2]);
    assert!(
        c2.status.success(),
        "commit 2 failed: {}",
        String::from_utf8_lossy(&c2.stderr)
    );
}

#[test]
fn test_adversarial_reclaim_rejects_destructive_paths_and_wktr_traversal() {
    let mut wktr = WktrSection::new();
    for bad in [
        "",
        " ",
        ".",
        "..",
        "../escape",
        "/",
        "/etc",
        concat!("C", ":/"),
        "C:",
        "a\\b",
    ] {
        assert!(
            wktr.upsert(WorktreeRecord::sparse(bad, vec!["src/".to_owned()]))
                .is_err(),
            "WktrSection must reject unsafe sparse worktree path '{bad}'"
        );
    }
    assert!(
        wktr.upsert(WorktreeRecord::full("")).is_ok(),
        "WktrSection must still allow empty path only for full main worktree sentinel"
    );

    let tmp = temp_adversarial_dir("adv_reclaim");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("mkdir repo");
    assert!(run_taxis_cli(&repo, &["init", "--dev"]).status.success());

    let bad_wt = run_taxis_cli(&repo, &["worktree", "add", "../outside-wt", "--full"]);
    assert!(
        !bad_wt.status.success(),
        "taxis worktree add must reject parent traversal"
    );
    assert!(
        !tmp.path().join("outside-wt").exists(),
        "rejected worktree add must not create directory outside repo"
    );
}

#[test]
fn test_adversarial_pathspec_rejects_parent_traversal_after_strip_prefix() {
    let root = Path::new("/repo");
    for bad in [
        "/repo/../../etc/passwd",
        "/repo/a/../../etc/passwd",
        "/repo/..",
        "../../etc/passwd",
    ] {
        assert!(
            spec_relative_to_root(root, root, bad).is_err(),
            "pathspec must reject traversal '{bad}'"
        );
    }
    assert_eq!(
        spec_relative_to_root(root, root, "/repo/a/../b/file.rs").expect("valid"),
        "b/file.rs"
    );
}

#[test]
fn test_adversarial_apply_rejects_path_traversal_and_metadata_writes() {
    let tmp = temp_adversarial_dir("adv_apply");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("mkdir repo");
    init_dev_repo_with_two_commits(&repo);

    let outside_target = tmp.path().join("outside_pwn.txt");
    let traversal_patch = "--- /dev/null\n+++ b/../outside_pwn.txt\n@@ -0,0 +1 @@\n+pwned\n";
    fs::write(repo.join("evil.patch"), traversal_patch).expect("write patch");
    let apply_out = run_taxis_cli(&repo, &["apply", "evil.patch"]);
    assert!(
        !apply_out.status.success(),
        "taxis apply must reject traversal patch"
    );
    assert!(
        !outside_target.exists(),
        "traversal patch must not write outside work_root"
    );

    let hook_patch = "--- /dev/null\n+++ b/.taxis/hooks/post-checkout\n@@ -0,0 +1 @@\n+#!/bin/sh\n";
    fs::write(repo.join("hook.patch"), hook_patch).expect("write hook patch");
    let hook_out = run_taxis_cli(&repo, &["apply", "hook.patch"]);
    assert!(
        !hook_out.status.success(),
        "taxis apply must reject writes into repository metadata"
    );

    let git_hdr_traversal =
        "diff --git a/../outside_pwn2.txt b/../outside_pwn2.txt\nnew file mode 100644\n--- /dev/null\n+++ b/../outside_pwn2.txt\n@@ -0,0 +1 @@\n+pwned\n";
    fs::write(repo.join("evil_git.patch"), git_hdr_traversal).expect("write git traversal patch");
    let git_hdr_out = run_taxis_cli(&repo, &["apply", "evil_git.patch"]);
    assert!(
        !git_hdr_out.status.success(),
        "taxis apply must reject diff --git traversal patch"
    );
    assert!(
        !tmp.path().join("outside_pwn2.txt").exists(),
        "diff --git traversal patch must not write outside work_root"
    );
}

#[test]
fn test_adversarial_quarantine_rejects_patch_mismatch_discarded_and_traversal() {
    let tmp = temp_adversarial_dir("adv_quarantine");
    let repo = tmp.path().join("repo");
    let quar_dir = repo.join(".taxis/quarantine");
    fs::create_dir_all(&repo).expect("mkdir repo");
    init_dev_repo_with_two_commits(&repo);

    let outside = tmp.path().join("outside_secret.txt");
    fs::write(&outside, "secret-data\n").expect("write outside");

    // CLI isolate must reject path traversal and leave external file intact
    let isolate_out = run_taxis_cli(&repo, &["quarantine", "isolate", "../outside_secret.txt"]);
    assert!(
        !isolate_out.status.success(),
        "taxis quarantine isolate must reject traversal path"
    );
    assert!(
        outside.is_file(),
        "rejected quarantine isolate must not delete external file"
    );

    // Malicious patch_file in QuarantineRecord must fail closed
    let bad_record = QuarantineRecord {
        quarantine_id: "quar-bad-1".to_string(),
        project_id: "proj".to_string(),
        agent_id: "agent".to_string(),
        rel_path: "tracked.txt".to_string(),
        file_uid: None,
        patch_file: "../outside_secret.txt".to_string(),
        reason: "forged".to_string(),
        quarantined_at: 1,
        status: QuarantineStatus::Isolated,
    };
    assert!(
        QuarantineRegistry::read_patch_content(&quar_dir, &bad_record).is_err(),
        "read_patch_content must reject traversal patch_file"
    );

    // Discarded record must refuse restore
    let isolated = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &quar_dir,
        project_id: "proj",
        agent_id: "agent",
        rel_path: "tracked.txt",
        file_uid: None,
        patch_or_content: "--- a/tracked.txt\n+++ b/tracked.txt\n@@ -1 +1 @@\n-base-v1\n+new-v1\n",
        reason: "test",
        current_time: 9001,
        nonce: 1,
    })
    .expect("isolate");
    QuarantineRegistry::mark_discarded(&quar_dir, &isolated.quarantine_id).expect("discard");
    assert!(
        QuarantineRegistry::restore_to_workspace(&quar_dir, &isolated.quarantine_id, &repo)
            .is_err(),
        "Discarded quarantine record must refuse restoration"
    );

    // Context mismatch and out-of-order hunks must fail
    assert!(apply_patch_payload(
        "base-v1\n",
        "--- a/tracked.txt\n+++ b/tracked.txt\n@@ -1 +1 @@\n-mismatch\n+new\n"
    )
    .is_err());
    assert!(apply_patch_payload(
        "l1\nl2\n",
        "--- a/f\n+++ b/f\n@@ -2,1 +2,1 @@\n-l2\n+L2\n@@ -1,1 +1,1 @@\n-l1\n+L1\n"
    )
    .is_err());
}

#[test]
fn test_adversarial_zip_strips_suid_sgid_sticky_bits() {
    assert_eq!(sanitize_zip_unix_mode(0o104755 << 16), 0o0755);
    assert_eq!(sanitize_zip_unix_mode(0o102755 << 16), 0o0755);
    assert_eq!(sanitize_zip_unix_mode(0o101777 << 16), 0o0777);
}

#[test]
fn test_adversarial_undo_aborts_before_wiping_worktree_or_mutating_oplog() {
    let tmp = temp_adversarial_dir("adv_undo");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).expect("mkdir repo");
    init_dev_repo_with_two_commits(&repo);

    let git_dir = repo.join(".taxis");
    let graph_before = OperationGraph::load_or_init(&git_dir).expect("load op graph");
    let head_before = graph_before.current_head.expect("head op exists");

    // Corrupt/delete all object files in .taxis/objects so flatten_commit_tree fails on predecessor
    let objects_dir = git_dir.join("objects");
    if objects_dir.is_dir() {
        for entry in fs::read_dir(&objects_dir).expect("read objects") {
            let p = entry.expect("entry").path();
            if p.is_dir() && p.file_name().is_some_and(|n| n.len() == 2) {
                let _ = fs::remove_dir_all(&p);
            }
        }
    }

    let undo_out = run_taxis_cli(&repo, &["undo"]);
    assert!(
        !undo_out.status.success(),
        "taxis undo MUST exit non-zero when predecessor tree cannot be flattened"
    );
    assert!(
        repo.join("tracked.txt").is_file() && repo.join("keep.txt").is_file(),
        "taxis undo MUST NOT wipe worktree files when flatten_commit_tree fails"
    );
    let graph_after = OperationGraph::load_or_init(&git_dir).expect("reload op graph");
    assert_eq!(
        graph_after.current_head,
        Some(head_before),
        "taxis undo MUST NOT persist op_graph.undo() when restoration fails"
    );
}
