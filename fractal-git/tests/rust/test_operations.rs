//! Module: test_operations — fg-topology Operation DAG & Time-Travel Undo Test Suite
//! File Path: tests/rust/test_operations.rs
//! Architecture Role: Integration and unit verification for Jujutsu-style operation logging.
//! Dependencies & Triggers: Executed via `cargo test --test test_operations`.
//! Responsibilities: Tests operation creation, SHA-1 IDs, undo rollbacks, and disk persistence.
//! Exit Semantics & Design Rationale: Verifies zero data loss during repo state mutations.

use fractal_git::core::models::Oid;
use fractal_git::fractal::operation::{OperationGraph, RepoViewSnapshot};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let base = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("test_tmp");
        let _ = std::fs::create_dir_all(&base);
        let path = base.join(format!("fg_test_op_{}_{}_{}", prefix, pid, count));
        std::fs::create_dir_all(&path).expect("Failed to create test directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn test_operation_graph_creation_and_hash_id() {
    let mut graph = OperationGraph::in_memory();
    assert!(graph.current_head.is_none());

    let mut branches_one = BTreeMap::new();
    let oid_one = Oid::from_bytes([1u8; 20]);
    branches_one.insert("refs/heads/main".to_string(), oid_one);

    let view_one = RepoViewSnapshot {
        head_oid: Some(oid_one),
        head_target: Some("refs/heads/main".to_string()),
        branches: branches_one,
        staged_promotions: Vec::new(),
        timestamp_ms: 1000,
    };

    let op_one_id = graph
        .record_operation(
            view_one,
            "Agent-Architect",
            "commit",
            "Initial root commit",
            1000,
        )
        .expect("Record op succeeds");

    assert_eq!(graph.current_head, Some(op_one_id));
    let op_one = graph.operations.get(&op_one_id).expect("Op 1 exists");
    assert!(op_one.parent_ids.is_empty());
    assert_eq!(op_one.metadata.command, "commit");

    // Record second operation
    let mut branches_two = BTreeMap::new();
    let oid_two = Oid::from_bytes([2u8; 20]);
    branches_two.insert("refs/heads/main".to_string(), oid_two);

    let view_two = RepoViewSnapshot {
        head_oid: Some(oid_two),
        head_target: Some("refs/heads/main".to_string()),
        branches: branches_two,
        staged_promotions: Vec::new(),
        timestamp_ms: 2000,
    };

    let op_two_id = graph
        .record_operation(
            view_two,
            "SubAgent-01",
            "merge",
            "Merge feature branch into main",
            2000,
        )
        .expect("Record op succeeds");

    assert_eq!(graph.current_head, Some(op_two_id));
    let op_two = graph.operations.get(&op_two_id).expect("Op 2 exists");
    assert_eq!(op_two.parent_ids, vec![op_one_id]);
}

#[test]
fn test_operation_graph_time_travel_undo() {
    let mut graph = OperationGraph::in_memory();

    let oid_initial = Oid::from_bytes([10u8; 20]);
    let oid_second = Oid::from_bytes([20u8; 20]);

    let mut branches_init = BTreeMap::new();
    branches_init.insert("refs/heads/main".to_string(), oid_initial);
    let view_init = RepoViewSnapshot {
        head_oid: Some(oid_initial),
        head_target: Some("refs/heads/main".to_string()),
        branches: branches_init,
        staged_promotions: Vec::new(),
        timestamp_ms: 1000,
    };

    let op_init_id = graph
        .record_operation(view_init, "Human", "commit", "Baseline", 1000)
        .unwrap();

    let mut branches_sec = BTreeMap::new();
    branches_sec.insert("refs/heads/main".to_string(), oid_second);
    let view_sec = RepoViewSnapshot {
        head_oid: Some(oid_second),
        head_target: Some("refs/heads/main".to_string()),
        branches: branches_sec,
        staged_promotions: Vec::new(),
        timestamp_ms: 2000,
    };

    let _op_sec_id = graph
        .record_operation(view_sec, "SubAgent", "refactor", "Accidental change", 2000)
        .unwrap();

    // Perform time-travel undo
    let restored_op = graph.undo().expect("Undo succeeds").expect("Has parent");
    assert_eq!(graph.current_head, Some(op_init_id));
    assert_eq!(restored_op.op_id, op_init_id);
    assert_eq!(restored_op.view.head_oid, Some(oid_initial));

    // Second undo at root should return None
    let root_undo = graph.undo().expect("Undo at root succeeds");
    assert!(root_undo.is_none());
    assert_eq!(graph.current_head, Some(op_init_id));
}

#[test]
fn test_operation_graph_disk_persistence_roundtrip() {
    let dir = TestDir::new("persist");
    let git_dir = dir.path().join(".git");

    // The operation log is a section of the repository container, so a container must exist before
    // anything can be persisted. `load_or_init` returns an empty graph when the file is absent, and
    // `persist_to_disk` refuses to invent one: an operation log without a repository has nowhere to
    // record which repository it belongs to.
    //
    // The path comes from `fg_native::container_path`, never from a locally rebuilt join. This
    // fixture previously spelled out `<git_dir>/fractal/repo.txc` and passed only because it
    // matched a reader that had itself drifted away from the writer; once the writer and reader were
    // reconciled onto one definition, a hand-built path here would silently reintroduce the split.
    let container_path = fg_native::container_path(&git_dir);
    std::fs::create_dir_all(&git_dir).expect("Create repository directory");
    let document = fg_native::RepoDocument::for_new_repository(fg_native::LayoutMode::Dev)
        .expect("Build repository document");
    document
        .publish_new(&container_path)
        .expect("Publish repository container");

    let op_id = {
        let mut graph = OperationGraph::load_or_init(&git_dir).expect("Init graph");
        let view = RepoViewSnapshot {
            head_oid: Some(Oid::from_bytes([5u8; 20])),
            head_target: None,
            branches: BTreeMap::new(),
            staged_promotions: vec!["prop-001".to_string()],
            timestamp_ms: 12345,
        };
        graph
            .record_operation(view, "Agent", "stage-promotion", "UAC proposal", 12345)
            .expect("Record succeeds")
    };

    // Reload from disk
    let reloaded = OperationGraph::load_or_init(&git_dir).expect("Reload graph");
    assert_eq!(reloaded.current_head, Some(op_id));
    let op = reloaded.operations.get(&op_id).expect("Op persists");
    assert_eq!(op.metadata.command, "stage-promotion");
    assert_eq!(op.view.staged_promotions, vec!["prop-001".to_string()]);
}

#[test]
fn test_operation_graph_refuses_to_persist_without_a_container() {
    let dir = TestDir::new("no-container");
    let git_dir = dir.path().join(".git");

    // An empty graph loads without a container, because nothing has been recorded yet.
    let mut graph = OperationGraph::load_or_init(&git_dir).expect("Init graph");
    let view = RepoViewSnapshot {
        head_oid: None,
        head_target: None,
        branches: BTreeMap::new(),
        staged_promotions: Vec::new(),
        timestamp_ms: 1,
    };

    // Recording does not. `taxis init` creates the container that gives the section a home, and
    // silently creating one here would leave a repository whose identity nobody chose.
    let recorded = graph.record_operation(view, "Agent", "noop", "no container", 1);
    assert!(
        recorded.is_err(),
        "recording without a container must be refused, got {recorded:?}"
    );
}
