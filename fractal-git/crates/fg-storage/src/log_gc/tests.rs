//! Unit tests for JJ-style structured agent logging, ±3d anomaly pinning, 7d lossy compression,
//! and 14d progressive disk reclamation.

use fg_core::models::LogRetentionPolicy;
use tempfile::TempDir;

use super::*;

pub(super) fn sample_op(
    ts_secs: i64,
    op_id: &str,
    cmd: &str,
    outcome: LogOutcome,
    is_mut: bool,
) -> StructuredOpLogRecord {
    StructuredOpLogRecord {
        ts_secs,
        op_id: op_id.to_owned(),
        cmd: cmd.to_owned(),
        outcome,
        is_mutating: is_mut,
        rule_id: (outcome == LogOutcome::Anomaly).then(|| "FGT-SEC-HOOK-TAMPER".to_owned()),
        ref_name: Some("refs/fractal/cell/core/main".to_owned()),
        summary: format!("{cmd} operation payload details for {op_id}"),
        class: LogRecordClass::Normal,
    }
}

#[test]
fn anomaly_pins_plus_minus_three_days_and_stays_immune_to_7d_and_14d_disk_gc() {
    let dir = TempDir::new().expect("temp dir");
    let git_dir = dir.path();
    let policy = LogRetentionPolicy::default(); // auto_gc=true, ±3d, 7d lossy, 14d expire

    // Base "now": 2026-11-25T12:00:00Z
    let now_secs = 1_795_608_000i64;
    let day = SECONDS_PER_DAY;

    // Full-closed-day semantics: D-15 has 14 full closed days (expired), while D-14 has 13 (retained).
    let ts_unrelated_expired = now_secs - 22 * day;
    let ts_before_anom = now_secs - 19 * day;
    let ts_anom = now_secs - 17 * day;
    let ts_after_anom = now_secs - 15 * day;
    // Aged normal ops at -9d (full_closed_days=8 -> Stage1Folded) and -13d (full_closed_days=12 -> Stage3DailySkeleton).
    let ts_aged_9d = now_secs - 9 * day;
    let ts_aged_13d = now_secs - 13 * day;
    // Boundary: D-14 has full_closed_days=13 (< 14), so it decays to Stage3 rather than expiring early.
    let ts_boundary_14d = now_secs - 14 * day;
    // Hot normal op at -1d (stays uncompressed).
    let ts_hot_1d = now_secs - day;

    record_structured_op(
        git_dir,
        &policy,
        sample_op(
            ts_unrelated_expired,
            "op-old-22",
            "status",
            LogOutcome::Ok,
            false,
        ),
    )
    .expect("rec -22d");
    record_structured_op(
        git_dir,
        &policy,
        sample_op(
            ts_before_anom,
            "op-pre-anom",
            "commit",
            LogOutcome::Ok,
            true,
        ),
    )
    .expect("rec -19d");
    record_structured_op(
        git_dir,
        &policy,
        sample_op(
            ts_anom,
            "op-anom-01",
            "pre-commit",
            LogOutcome::Anomaly,
            true,
        ),
    )
    .expect("rec anomaly");
    record_structured_op(
        git_dir,
        &policy,
        sample_op(ts_after_anom, "op-post-anom", "reset", LogOutcome::Ok, true),
    )
    .expect("rec +2d after anomaly");
    record_structured_op(
        git_dir,
        &policy,
        sample_op(
            ts_boundary_14d,
            "op-bound-14",
            "status",
            LogOutcome::Ok,
            false,
        ),
    )
    .expect("rec -14d boundary");

    for idx in 0..12 {
        record_structured_op(
            git_dir,
            &policy,
            sample_op(
                ts_aged_9d + idx,
                &format!("op-9d-{idx}"),
                if idx % 3 == 0 { "commit" } else { "status" },
                LogOutcome::Ok,
                idx % 3 == 0,
            ),
        )
        .expect("rec 9d");
        record_structured_op(
            git_dir,
            &policy,
            sample_op(
                ts_aged_13d + idx,
                &format!("op-13d-{idx}"),
                "status",
                LogOutcome::Ok,
                false,
            ),
        )
        .expect("rec 13d");
    }
    record_structured_op(
        git_dir,
        &policy,
        sample_op(ts_hot_1d, "op-hot-01", "commit", LogOutcome::Ok, true),
    )
    .expect("rec hot");

    let report = run_tiered_disk_gc(git_dir, &policy, now_secs, false, false).expect("gc");
    assert!(!report.skipped_disabled);
    assert_eq!(report.hot_segments_kept, 1);
    assert_eq!(report.lossy_compressed_segments, 3); // -9d, -13d, -14d
    assert_eq!(report.expired_segments_deleted, 3); // -22d, -19d, -15d normal copies expired
    assert!(report.reclaimed_bytes > 0);
    assert!(report.anomaly_files_preserved >= 3);

    let ops_dir = git_dir.join(NORMAL_OPS_LOG_SUBDIR);
    let day_9 = unix_secs_to_day_key(ts_aged_9d);
    let day_13 = unix_secs_to_day_key(ts_aged_13d);
    let day_14 = unix_secs_to_day_key(ts_boundary_14d);
    let day_22 = unix_secs_to_day_key(ts_unrelated_expired);
    assert!(!ops_dir.join(format!("{day_9}.ndjson")).exists());
    assert!(ops_dir.join(format!("{day_9}.lzc")).is_file());
    assert!(ops_dir.join(format!("{day_13}.lzc")).is_file());
    assert!(ops_dir.join(format!("{day_14}.lzc")).is_file());
    assert!(!ops_dir.join(format!("{day_22}.ndjson")).exists());
    assert!(!ops_dir.join(format!("{day_22}.lzc")).exists());

    let arch_13 =
        decode_lossy_archive(&std::fs::read(ops_dir.join(format!("{day_13}.lzc"))).unwrap())
            .unwrap();
    assert_eq!(arch_13.stage, LossyStage::Stage3DailySkeleton);
    assert!(arch_13.buckets.is_empty());

    let pinned = list_anomaly_traces(git_dir, 20);
    let ids: Vec<&str> = pinned.iter().map(|r| r.op_id.as_str()).collect();
    assert!(ids.contains(&"op-anom-01"), "anomaly itself must survive");
    assert!(
        ids.contains(&"op-pre-anom"),
        "past ±3d neighbor must survive"
    );
    assert!(
        ids.contains(&"op-post-anom"),
        "post ±3d neighbor must survive"
    );
    assert!(
        !ids.contains(&"op-old-22"),
        "unrelated -22d normal log must NOT be pinned"
    );
}

#[test]
fn auto_gc_toggle_disabled_skips_automatic_gc_until_forced() {
    let dir = TempDir::new().expect("temp dir");
    let policy = LogRetentionPolicy {
        auto_gc_enabled: false,
        ..LogRetentionPolicy::default()
    };
    let now_secs = 1_795_608_000i64;
    record_structured_op(
        dir.path(),
        &policy,
        sample_op(
            now_secs - 20 * SECONDS_PER_DAY,
            "op-20d",
            "status",
            LogOutcome::Ok,
            false,
        ),
    )
    .expect("record");

    let skipped = run_tiered_disk_gc(dir.path(), &policy, now_secs, false, false).expect("gc");
    assert!(skipped.skipped_disabled);
    assert_eq!(skipped.expired_segments_deleted, 0);

    let forced = run_tiered_disk_gc(dir.path(), &policy, now_secs, true, false).expect("forced gc");
    assert!(!forced.skipped_disabled);
    assert_eq!(forced.expired_segments_deleted, 1);
}
