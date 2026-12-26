//! Module: tests::test_bounded_worktree — Bounded Worktree, Virtual Inodes & Elastic Quarantine
//! File Path: tests/rust/test_bounded_worktree.rs
//! Architecture Role: Integration suite validating invariant FileUid tracking across renames,
//!   asynchronous pre-declaration protocols, MutationBudget bounds, and elastic quarantine stashes.
//! Dependencies & Triggers: Runs under `cargo test --test test_bounded_worktree`.
//! Responsibilities: Confirm fail-closed bounds and verify zero data loss under permission breaches.
//! Exit Semantics & Design Rationale:
//!   - Rename operations preserve immutable FileUids with zero permission drift.
//!   - Quarantined modifications are persisted into patch stashes without polluting the commit tree.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Gate and violation boundary isolation guard

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use fg_core::error::FractalError;
use fg_core::models::FileUid;
use fg_index::quarantine::{IsolateMutationRequest, QuarantineRegistry, QuarantineStatus};
use fg_storage::reflink::{clone_file_cow, detach_for_write, is_readonly};
use fg_topology::worktree::ScopeProjection;

static DIR_LOCK: Mutex<()> = Mutex::new(());

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(prefix: &str) -> Self {
        let _guard = DIR_LOCK.lock().unwrap();
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let base = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("test_tmp");
        let _ = std::fs::create_dir_all(&base);
        let path = base.join(format!(
            "taxis_bounded_wt_test_{}_{}_{}",
            prefix, pid, count
        ));
        let _ = std::fs::remove_dir_all(&path);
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
fn test_quarantine_isolation_and_restoration_cycle() {
    let test_dir = TestDir::new("quar");
    let quar_dir = test_dir.path().join(".taxis").join("quarantine");

    let uid = FileUid::derive("WebGames", "agent-wg", "scripts/mod.gd", 500, 99);
    let patch_payload = "--- a/scripts/mod.gd\n+++ b/scripts/mod.gd\n@@ -1 +1 @@\n-old\n+new\n";

    // 1. Isolate
    let record = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &quar_dir,
        project_id: "WebGames",
        agent_id: "agent-wg",
        rel_path: "scripts/mod.gd",
        file_uid: Some(uid),
        patch_or_content: patch_payload,
        reason: "Unregistered FileUid mutation outside authorized slice",
        current_time: 1700000000,
        nonce: 42,
    })
    .expect("isolation succeeds");

    assert_eq!(record.status, QuarantineStatus::Isolated);
    assert_eq!(record.rel_path, "scripts/mod.gd");

    // 2. Query
    let active = QuarantineRegistry::list_active_isolated(&quar_dir).expect("list active");
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].quarantine_id, record.quarantine_id);

    // 3. Read content
    let retrieved_patch =
        QuarantineRegistry::read_patch_content(&quar_dir, &record).expect("read patch content");
    assert_eq!(retrieved_patch, patch_payload);

    // 4. Mark restored
    QuarantineRegistry::mark_restored(&quar_dir, &record.quarantine_id).expect("mark restored");
    let active_after = QuarantineRegistry::list_active_isolated(&quar_dir).expect("list after");
    assert_eq!(active_after.len(), 0);

    // 5. Audit history still preserves record in Restored status
    let found = QuarantineRegistry::find_by_id(&quar_dir, &record.quarantine_id)
        .expect("find by id")
        .expect("record exists");
    assert_eq!(found.status, QuarantineStatus::Restored);
}

#[test]
fn test_quarantine_workspace_restore_and_path_safety() {
    let test_dir = TestDir::new("quar_restore");
    let work_root = test_dir.path().join("work_root");
    let quar_dir = test_dir.path().join(".taxis").join("quarantine");
    std::fs::create_dir_all(&work_root).unwrap();

    let target_file = work_root.join("scripts/mod.gd");
    std::fs::create_dir_all(target_file.parent().unwrap()).unwrap();
    std::fs::write(&target_file, "old\n").unwrap();

    let patch_payload = "--- a/scripts/mod.gd\n+++ b/scripts/mod.gd\n@@ -1 +1 @@\n-old\n+new\n";

    let record = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &quar_dir,
        project_id: "WebGames",
        agent_id: "agent-wg",
        rel_path: "scripts/mod.gd",
        file_uid: None,
        patch_or_content: patch_payload,
        reason: "Unregistered mutation outside slice",
        current_time: 1700000000,
        nonce: 101,
    })
    .expect("isolation succeeds");

    // Replay restoration to workspace
    let restored =
        QuarantineRegistry::restore_to_workspace(&quar_dir, &record.quarantine_id, &work_root)
            .expect("restore succeeds");
    assert_eq!(restored.status, QuarantineStatus::Restored);

    let restored_file_content = std::fs::read_to_string(&target_file).unwrap();
    assert_eq!(restored_file_content, "new\n");

    // Path traversal breach must fail closed
    let traversal_record = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &quar_dir,
        project_id: "WebGames",
        agent_id: "agent-evil",
        rel_path: "../../../evil.txt",
        file_uid: None,
        patch_or_content: "malicious",
        reason: "Path traversal attempt",
        current_time: 1700000000,
        nonce: 102,
    })
    .expect("isolation succeeds");

    let err = QuarantineRegistry::restore_to_workspace(
        &quar_dir,
        &traversal_record.quarantine_id,
        &work_root,
    )
    .unwrap_err();
    match err {
        FractalError::PolicyViolation(msg) => {
            assert!(msg.contains("forbidden"));
        }
        other => panic!("Expected PolicyViolation, got: {:?}", other),
    }
}

#[test]
fn test_cow_worktree_materialization_and_path_jail_isolation() {
    let test_dir = TestDir::new("cow_isolation");
    let trunk_root = test_dir.path().join("trunk");
    let agent_root = test_dir.path().join("agent_worktree");

    std::fs::create_dir_all(trunk_root.join("src/allowed")).unwrap();
    std::fs::create_dir_all(trunk_root.join("src/restricted")).unwrap();

    let manifest = trunk_root.join("Cargo.toml");
    let allowed_file = trunk_root.join("src/allowed/worker.rs");
    let restricted_file = trunk_root.join("src/restricted/core.rs");

    std::fs::write(&manifest, "[package]\nname = \"test\"\n").unwrap();
    std::fs::write(&allowed_file, "pub fn do_work() { 1 }\n").unwrap();
    std::fs::write(&restricted_file, "pub fn core_secret() { 999 }\n").unwrap();

    let projection = ScopeProjection::scoped(vec!["src/allowed/".to_string()]);

    // Materialize into agent_root using CoW clone
    let dst_manifest = agent_root.join("Cargo.toml");
    let dst_allowed = agent_root.join("src/allowed/worker.rs");
    let dst_restricted = agent_root.join("src/restricted/core.rs");

    clone_file_cow(&manifest, &dst_manifest).unwrap();
    clone_file_cow(&allowed_file, &dst_allowed).unwrap();
    clone_file_cow(&restricted_file, &dst_restricted).unwrap();

    // Restricted file outside scope must be set read-only
    if !projection.contains_path("src/restricted/core.rs") {
        let _ = fg_storage::reflink::set_readonly(&dst_restricted, true);
    }

    assert!(dst_manifest.exists());
    assert!(dst_allowed.exists());
    assert!(dst_restricted.exists());
    assert!(
        is_readonly(&dst_restricted),
        "restricted file must be read-only"
    );

    // Agent modifies allowed file (detach if needed, write)
    let _ = detach_for_write(&dst_allowed);
    std::fs::write(&dst_allowed, "pub fn do_work() { 2 }\n").unwrap();

    // Verify trunk file is completely untouched
    assert_eq!(
        std::fs::read_to_string(&allowed_file).unwrap(),
        "pub fn do_work() { 1 }\n",
        "trunk file must remain unchanged after agent modification"
    );
    assert_eq!(
        std::fs::read_to_string(&dst_allowed).unwrap(),
        "pub fn do_work() { 2 }\n",
        "agent file must reflect modification"
    );
}

fn run_taxis_cli_ok(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_taxis"))
        .current_dir(cwd)
        .args(args)
        .env("TAXIS_NO_DAEMON", "1")
        .env("GIT_AUTHOR_NAME", "Taxis Harness")
        .env("GIT_AUTHOR_EMAIL", "harness@taxis.local")
        .env("GIT_COMMITTER_NAME", "Taxis Harness")
        .env("GIT_COMMITTER_EMAIL", "harness@taxis.local")
        .output()
        .expect("spawn taxis binary");
    assert!(
        out.status.success(),
        "taxis {:?} failed (exit {:?})\nstdout:\n{}\nstderr:\n{}",
        args,
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn worktree_add_sparse_cow_and_virtual_preserve_trunk_writability_and_isolation() {
    let test_dir = TestDir::new("wt_cli_modes");
    let repo = test_dir.path();

    run_taxis_cli_ok(repo, &["init", "--dev"]);
    std::fs::create_dir_all(repo.join("mod_a")).expect("mkdir mod_a");
    std::fs::create_dir_all(repo.join("mod_b")).expect("mkdir mod_b");
    std::fs::write(repo.join("Cargo.toml"), "[package]\nname = \"wt-test\"\n").expect("manifest");
    std::fs::write(repo.join("mod_a/a1.rs"), "pub fn alpha() -> u32 { 1 }\n").expect("a1");
    std::fs::write(repo.join("mod_b/b1.rs"), "pub fn beta() -> u32 { 2 }\n").expect("b1");

    run_taxis_cli_ok(repo, &["add", "."]);
    let seed_msg = concat!(
        "feat(core): seed trunk files for bounded worktree tests\n\n",
        "[Project]\nfractal-git\n\n",
        "[Why]\nCreate initial source and manifest files to verify worktree projection isolation.\n\n",
        "[Added]\n- Added Cargo.toml, mod_a/a1.rs (`alpha`), and mod_b/b1.rs (`beta`) fixtures.\n\n",
        "[Changed]\n- Seeded initial repository snapshot with `alpha` and `beta`.\n\n",
        "[Verification]\n- Verified `alpha` and `beta` fixtures via cargo test integration_governance.\n"
    );
    run_taxis_cli_ok(repo, &["commit", "-m", seed_msg]);

    // 1. Sparse workspace projection: trunk and worktree in-scope stay writable and isolated.
    run_taxis_cli_ok(
        repo,
        &[
            "worktree",
            "add",
            "wt-sparse",
            "--scope",
            "mod_a",
            "--mode",
            "sparse",
            "--workspace",
        ],
    );
    assert!(
        !is_readonly(&repo.join("mod_a/a1.rs")),
        "trunk mod_a/a1.rs must remain writable after sparse workspace worktree add"
    );
    let sparse_a1 = repo.join("wt-sparse/mod_a/a1.rs");
    assert!(sparse_a1.is_file(), "wt-sparse in-scope file must exist");
    assert!(
        !is_readonly(&sparse_a1),
        "wt-sparse in-scope file must be writable"
    );
    assert!(
        is_readonly(&repo.join("wt-sparse/Cargo.toml")),
        "wt-sparse root shared file must be read-only"
    );
    assert!(
        !repo.join("wt-sparse/mod_b/b1.rs").exists(),
        "wt-sparse must not materialize out-of-scope subdirectory files"
    );
    std::fs::write(&sparse_a1, "pub fn alpha() -> u32 { 42 }\n").expect("edit sparse in-scope");
    assert_eq!(
        std::fs::read_to_string(repo.join("mod_a/a1.rs")).expect("read trunk"),
        "pub fn alpha() -> u32 { 1 }\n"
    );

    // 2. CoW workspace projection: trunk in-scope stays writable; out-of-scope wt copy is read-only.
    run_taxis_cli_ok(
        repo,
        &[
            "worktree",
            "add",
            "wt-cow",
            "--scope",
            "mod_a",
            "--mode",
            "cow",
            "--workspace",
        ],
    );
    assert!(
        !is_readonly(&repo.join("mod_a/a1.rs")),
        "trunk mod_a/a1.rs must remain writable after cow workspace worktree add"
    );
    let cow_a1 = repo.join("wt-cow/mod_a/a1.rs");
    assert!(
        cow_a1.is_file() && !is_readonly(&cow_a1),
        "wt-cow in-scope file must exist and be writable"
    );
    assert!(
        repo.join("wt-cow/mod_b/b1.rs").is_file() && is_readonly(&repo.join("wt-cow/mod_b/b1.rs")),
        "wt-cow out-of-scope shared file must exist and be read-only"
    );
    std::fs::write(&cow_a1, "pub fn alpha() -> u32 { 99 }\n").expect("edit cow in-scope");
    assert_eq!(
        std::fs::read_to_string(repo.join("mod_a/a1.rs")).expect("read trunk"),
        "pub fn alpha() -> u32 { 1 }\n"
    );

    // 3. ODB Virtual projection: zero materialized files, clean linked worktree index status.
    run_taxis_cli_ok(
        repo,
        &[
            "worktree",
            "add",
            "wt-virt",
            "--scope",
            "mod_a",
            "--mode",
            "virtual",
            "--commit",
            "refs/fractal/cell/cell-default/main",
        ],
    );
    assert!(repo.join("wt-virt/.taxis").is_file());
    assert!(!repo.join("wt-virt/mod_a/a1.rs").exists());
    let virt_status = run_taxis_cli_ok(&repo.join("wt-virt"), &["status", "--short"]);
    assert!(
        !virt_status.contains("mod_b/b1.rs"),
        "virtual worktree linked index must mark out-of-scope files skip-worktree: {virt_status}"
    );
}
