//! Module: fg-core::models::quarantine_tests — Quarantine Security & Registry Tests
//! File Path: crates/fg-core/src/models/quarantine_tests.rs
//! Architecture Role: Unit test suite for `fg_core::models::quarantine` verifying nonce collision
//!   resistance, patch validation, non-UTF-8 fail-closed handling, metadata case/dot traversal
//!   blocks, and symlink/junction containment.
//! Dependencies & Triggers: Included via `#[path = "quarantine_tests.rs"]` in `quarantine.rs`.
//! Responsibilities: Regression and security containment tests for quarantine operations.
//! Exit Semantics & Design Rationale: Panic-free unit assertions with temporary directory cleanup.

use super::*;

fn test_temp_dir(prefix: &str) -> PathBuf {
    let base = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("target")
        .join("test_tmp");
    let _ = fs::create_dir_all(&base);
    base.join(format!("{prefix}_{}", std::process::id()))
}

#[test]
fn duplicate_same_second_isolations_never_collide() {
    let test_dir = test_temp_dir("fg_core_quarantine");
    let _ = fs::remove_dir_all(&test_dir);

    let first = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &test_dir,
        project_id: "proj",
        agent_id: "a1",
        rel_path: "src/a.rs",
        file_uid: None,
        patch_or_content: "patch-a",
        reason: "reason-a",
        current_time: 5000,
        nonce: 0,
    })
    .expect("first isolate");

    let second = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &test_dir,
        project_id: "proj",
        agent_id: "a2",
        rel_path: "src/b.rs",
        file_uid: None,
        patch_or_content: "patch-b",
        reason: "reason-b",
        current_time: 5000,
        nonce: 0,
    })
    .expect("second isolate");

    assert_ne!(first.quarantine_id, second.quarantine_id);
    let active = QuarantineRegistry::list_active_isolated(&test_dir).expect("list");
    assert_eq!(active.len(), 2);

    let _ = fs::remove_dir_all(&test_dir);
}

#[test]
fn patch_filename_and_discarded_and_non_utf8_and_mismatch_fail_closed() {
    let test_dir = test_temp_dir("fg_core_quarantine_hardening");
    let _ = fs::remove_dir_all(&test_dir);
    let quar_dir = test_dir.join(".taxis/quarantine");
    let work_root = test_dir.join("work");
    fs::create_dir_all(&work_root).expect("mkdir work");

    for bad in [
        "",
        ".",
        "..",
        "../a.patch",
        "sub/a.patch",
        "a\\b.patch",
        "quarantine_registry.json",
    ] {
        assert!(
            validate_patch_filename(bad).is_err(),
            "patch filename '{bad}' must be rejected"
        );
    }

    // Discarded record must refuse restoration
    let mk_req = |rel: &'static str, payload: &'static str, nonce: u64| IsolateMutationRequest {
        quarantine_dir: &quar_dir,
        project_id: "proj",
        agent_id: "a1",
        rel_path: rel,
        file_uid: None,
        patch_or_content: payload,
        reason: "test",
        current_time: 6000,
        nonce,
    };
    let rec = QuarantineRegistry::isolate_mutation(mk_req("src/a.txt", "new", 1)).expect("isolate");
    QuarantineRegistry::mark_discarded(&quar_dir, &rec.quarantine_id).expect("discard");
    let discarded_err =
        QuarantineRegistry::restore_to_workspace(&quar_dir, &rec.quarantine_id, &work_root)
            .expect_err("discarded record must not restore");
    assert!(matches!(discarded_err, FractalError::StateTransition(_)));

    // Non-UTF-8 target file must fail with typed Io error rather than silently defaulting to empty
    fs::create_dir_all(work_root.join("src")).expect("mkdir src");
    fs::write(work_root.join("src/bin.dat"), [0xFF, 0xFE, 0x00, 0x80]).expect("write non-utf8");
    let rec_bin = QuarantineRegistry::isolate_mutation(mk_req(
        "src/bin.dat",
        "--- a/src/bin.dat\n+++ b/src/bin.dat\n@@ -1 +1 @@\n-x\n+y\n",
        2,
    ))
    .expect("isolate bin");
    let bin_err =
        QuarantineRegistry::restore_to_workspace(&quar_dir, &rec_bin.quarantine_id, &work_root)
            .expect_err("non-utf8 target must fail");
    assert!(matches!(bin_err, FractalError::Io(_)));

    // Context mismatch, deletion mismatch, out-of-order / overlapping hunks must fail
    assert!(apply_patch_payload(
        "actual\n",
        "--- a/f\n+++ b/f\n@@ -1 +1 @@\n wrong context\n+x\n"
    )
    .is_err());
    assert!(apply_patch_payload(
        "actual\n",
        "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-wrong delete\n+x\n"
    )
    .is_err());
    assert!(apply_patch_payload(
        "l1\nl2\nl3\n",
        "--- a/f\n+++ b/f\n@@ -2,1 +2,1 @@\n-l2\n+L2\n@@ -1,1 +1,1 @@\n-l1\n+L1\n"
    )
    .is_err());
    assert!(apply_patch_payload(
        "l1\nl2\nl3\n",
        "--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n l1\n-l2\n+L2\n@@ -2,1 +2,1 @@\n-l2\n+X\n"
    )
    .is_err());

    let _ = fs::remove_dir_all(&test_dir);
}

#[test]
fn metadata_paths_trailing_dots_and_symlinks_are_rejected() {
    let test_dir = test_temp_dir("fg_core_quarantine_symlinks");
    let _ = fs::remove_dir_all(&test_dir);
    let quar_dir = test_dir.join("quarantine");
    let work_root = test_dir.join("work");
    let outside = test_dir.join("outside");
    fs::create_dir_all(&quar_dir).expect("mkdir quar");
    fs::create_dir_all(&work_root).expect("mkdir work");
    fs::create_dir_all(&outside).expect("mkdir outside");

    for forbidden in [
        ".git/config",
        ".GIT/HEAD",
        ".git./config",
        ".taxis/repo.txc",
        ".TaXiS/policy",
        ".taxis./repo.txc",
        "nested/.Git/index",
        "src/file.",
        ".",
    ] {
        assert!(
            validate_safe_rel_path(&work_root, forbidden).is_err(),
            "path '{forbidden}' must be rejected"
        );
    }

    // Intermediate directory symlink/junction under work_root must be rejected.
    let sub_link = work_root.join("sub");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &sub_link).expect("symlink dir");
    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(&outside, &sub_link).is_err() {
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &sub_link.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .output()
            .expect("mklink /J");
        assert!(status.status.success(), "mklink /J failed");
    }

    let rec_parent = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
        quarantine_dir: &quar_dir,
        project_id: "proj",
        agent_id: "a1",
        rel_path: "sub/escape.txt",
        file_uid: None,
        patch_or_content: "pwned",
        reason: "test",
        current_time: 7000,
        nonce: 1,
    })
    .expect("isolate parent");
    let err_parent =
        QuarantineRegistry::restore_to_workspace(&quar_dir, &rec_parent.quarantine_id, &work_root)
            .expect_err("restore through symlinked parent dir must fail");
    assert!(matches!(err_parent, FractalError::PolicyViolation(_)));
    assert!(!outside.join("escape.txt").exists());

    // Leaf file symlink and symlinked patch file (when file symlinks are permitted by OS).
    let secret_outside = outside.join("secret.txt");
    fs::write(&secret_outside, "secret\n").expect("write outside");
    let leaf_link = work_root.join("leaf.txt");
    #[cfg(unix)]
    let file_symlink_ok = std::os::unix::fs::symlink(&secret_outside, &leaf_link).is_ok();
    #[cfg(windows)]
    let file_symlink_ok = std::os::windows::fs::symlink_file(&secret_outside, &leaf_link).is_ok();
    if file_symlink_ok {
        let rec_leaf = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
            quarantine_dir: &quar_dir,
            project_id: "proj",
            agent_id: "a1",
            rel_path: "leaf.txt",
            file_uid: None,
            patch_or_content: "overwritten",
            reason: "test",
            current_time: 7000,
            nonce: 2,
        })
        .expect("isolate leaf");
        let err_leaf = QuarantineRegistry::restore_to_workspace(
            &quar_dir,
            &rec_leaf.quarantine_id,
            &work_root,
        )
        .expect_err("restore over leaf symlink must fail");
        assert!(matches!(err_leaf, FractalError::PolicyViolation(_)));

        let sym_patch_name = "sym.patch";
        let sym_patch_path = quar_dir.join(sym_patch_name);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret_outside, &sym_patch_path).expect("symlink patch");
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&secret_outside, &sym_patch_path)
            .expect("symlink patch");
        let mut forged_rec = rec_leaf;
        forged_rec.patch_file = sym_patch_name.to_string();
        let err_patch = QuarantineRegistry::read_patch_content(&quar_dir, &forged_rec)
            .expect_err("reading symlinked patch file must fail");
        assert!(matches!(err_patch, FractalError::PolicyViolation(_)));
    }

    let _ = fs::remove_dir_all(&test_dir);
}

#[test]
fn concurrent_isolations_and_status_updates_do_not_lose_records() {
    let test_dir = test_temp_dir("fg_core_quarantine_concurrent");
    let _ = fs::remove_dir_all(&test_dir);
    let quar_dir = std::sync::Arc::new(test_dir.join("quarantine"));

    let mut handles = Vec::new();
    for _worker in 0..4usize {
        let dir_ref = std::sync::Arc::clone(&quar_dir);
        handles.push(std::thread::spawn(move || {
            let mut ids = Vec::new();
            for step in 0..5usize {
                let rec = QuarantineRegistry::isolate_mutation(IsolateMutationRequest {
                    quarantine_dir: &dir_ref,
                    project_id: "proj",
                    agent_id: "agent",
                    rel_path: "src/shared.rs",
                    file_uid: None,
                    patch_or_content: "payload",
                    reason: "concurrent",
                    current_time: 8000,
                    nonce: 0,
                })
                .expect("concurrent isolate");
                if step % 2 == 0 {
                    QuarantineRegistry::mark_discarded(&dir_ref, &rec.quarantine_id)
                        .expect("concurrent discard");
                }
                ids.push(rec.quarantine_id);
            }
            ids
        }));
    }
    let mut all_ids = std::collections::HashSet::new();
    for handle in handles {
        for id in handle.join().expect("join worker") {
            assert!(all_ids.insert(id), "quarantine_id must be unique");
        }
    }
    let ledger = QuarantineRegistry::load_from_dir(&quar_dir).expect("load ledger");
    assert_eq!(ledger.records.len(), 20);
    assert!(!quar_dir.join(".quarantine.lock").exists());

    let _ = fs::remove_dir_all(&test_dir);
}
