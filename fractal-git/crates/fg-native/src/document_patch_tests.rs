//! Module: fg-native — Single-Lock Transaction Unit Tests
//! File Path: crates/fg-native/src/document_patch_tests.rs
//! Architecture Role: Verifies `SectionTxn`, `MutationOutcome`, zero-disk-write guarantees, and
//!   `load_{wkfl,prom}_section` / `update_{wkfl,prom}_atomic`.

use fg_core::models::Oid;

use crate::document::RepoDocument;
use crate::document_patch::MutationOutcome;
use crate::error::NativeError;
use crate::sections::meta::{LayoutMode, MetaSection};
use crate::sections::prom::{PromotionRecord, PromotionStatus, CHALLENGE_NONCE_LEN};
use crate::sections::HeadState;

fn sample_doc() -> RepoDocument {
    let meta = MetaSection::new([0x33; 16], 1_700_000_000_000, LayoutMode::Dev);
    RepoDocument::new(
        meta,
        HeadState::Symbolic {
            target: "refs/heads/main".to_owned(),
        },
    )
}

#[test]
fn unchanged_clean_and_error_outcomes_perform_zero_disk_writes() {
    let path = crate::test_support::scratch_path("txn-zero-write.txc");
    sample_doc().save_atomic(&path).expect("save");
    let before_bytes = std::fs::read(&path).expect("read");
    let before_mtime = std::fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");

    std::thread::sleep(std::time::Duration::from_millis(25));

    // 1. Read-only access (zero dirty sections) -> Commit returns value, zero disk write.
    let target = RepoDocument::mutate_sections_atomic(&path, |txn| {
        assert!(!txn.has_dirty_sections());
        let sym = txn.head()?.symbolic_target().unwrap_or_default().to_owned();
        assert!(!txn.has_dirty_sections());
        Ok(MutationOutcome::Commit(sym))
    })
    .expect("read-only commit");
    assert_eq!(target, "refs/heads/main");
    assert_eq!(
        std::fs::metadata(&path)
            .expect("meta")
            .modified()
            .expect("mtime"),
        before_mtime
    );

    // 2. Dirty section + Unchanged outcome -> zero disk write.
    let aborted = RepoDocument::mutate_sections_atomic(&path, |txn| {
        txn.wkfl_mut()?.merge_msg = Some("transient".to_owned());
        assert!(txn.has_dirty_sections());
        Ok(MutationOutcome::Unchanged(42usize))
    })
    .expect("unchanged");
    assert_eq!(aborted, 42);
    assert_eq!(std::fs::read(&path).expect("read"), before_bytes);

    // 3. Dirty section + Err outcome -> zero disk write.
    let err = RepoDocument::mutate_sections_atomic::<_, ()>(&path, |txn| {
        txn.conf_mut()?.set("user", None, "name", "Ignored")?;
        Err(NativeError::OpLogCycle)
    })
    .expect_err("err");
    assert!(matches!(err, NativeError::OpLogCycle));
    assert_eq!(std::fs::read(&path).expect("read"), before_bytes);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn wkfl_and_prom_atomic_helpers_and_multi_section_commit_round_trip() {
    let path = crate::test_support::scratch_path("txn-multi.txc");
    sample_doc().save_atomic(&path).expect("save");

    assert!(RepoDocument::load_wkfl_section(&path)
        .expect("load wkfl")
        .is_empty());
    assert!(RepoDocument::load_prom_section(&path)
        .expect("load prom")
        .active()
        .is_none());

    RepoDocument::update_wkfl_atomic(&path, |wkfl| {
        wkfl.merge_heads.push(Oid::from_bytes([0x12; 20]));
        wkfl.merge_msg = Some("Merge branch 'x'".to_owned());
        Ok(())
    })
    .expect("update wkfl");

    RepoDocument::update_prom_atomic(&path, |prom| {
        prom.set_active(PromotionRecord {
            request_id: "req-1".to_owned(),
            candidate_oid: Oid::from_bytes([0x34; 20]),
            source_ref: "refs/fractal/trunk".to_owned(),
            target_ref: "refs/heads/main".to_owned(),
            composite_score: 96.0,
            cai_index: 92.0,
            credible_interval_lower: 88.0,
            anti_gaming_passed: true,
            status: PromotionStatus::Pending,
            created_at_ms: 1000,
            expires_at_ms: 2000,
            challenge_nonce: [0x11; CHALLENGE_NONCE_LEN],
            agent_uid: "agent".to_owned(),
            summary: "ok".to_owned(),
        });
        Ok(())
    })
    .expect("update prom");

    assert_eq!(
        RepoDocument::load_wkfl_section(&path)
            .expect("reload wkfl")
            .merge_msg
            .as_deref(),
        Some("Merge branch 'x'")
    );
    assert_eq!(
        RepoDocument::load_prom_section(&path)
            .expect("reload prom")
            .active()
            .map(|r| r.request_id.as_str()),
        Some("req-1")
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn try_mutate_sections_atomic_skips_when_locked_and_commits_when_uncontended() {
    use crate::container::ContainerFileLock;

    let path = crate::test_support::scratch_path("txn-try-mutate.txc");
    let lock_path = path.with_extension("txc.lock");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&lock_path);
    sample_doc().save_atomic(&path).expect("save");

    // 1. Contended lock -> returns Ok(None) immediately without running closure.
    let held_lock = ContainerFileLock::acquire(&lock_path, 500).expect("hold lock");
    let start = std::time::Instant::now();
    let contended = RepoDocument::try_mutate_sections_atomic(&path, |txn| {
        txn.wkfl_mut()?.merge_msg = Some("should-not-run".to_owned());
        Ok(MutationOutcome::Commit(99usize))
    })
    .expect("contended try_mutate");
    assert_eq!(contended, None);
    assert!(
        start.elapsed() < std::time::Duration::from_millis(250),
        "non-blocking try_mutate must not sleep/retry on contention"
    );
    drop(held_lock);

    // 2. Uncontended (even with existing .txc.lock file on disk) -> commits and returns Ok(Some).
    let committed = RepoDocument::try_mutate_sections_atomic(&path, |txn| {
        txn.wkfl_mut()?.merge_msg = Some("non-blocking-ok".to_owned());
        Ok(MutationOutcome::Commit(77usize))
    })
    .expect("uncontended try_mutate");
    assert_eq!(committed, Some(77));
    assert_eq!(
        RepoDocument::load_wkfl_section(&path)
            .expect("reload wkfl")
            .merge_msg
            .as_deref(),
        Some("non-blocking-ok")
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&lock_path);
}
