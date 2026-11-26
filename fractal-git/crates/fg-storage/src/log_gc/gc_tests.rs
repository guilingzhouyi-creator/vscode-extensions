//! Unit tests for dry-run `.lzc` pinning, UTF-8 agent line formatting, codec stage mismatch,
//! hot-disk caps, and timeline deduplication.

use fg_core::models::LogRetentionPolicy;
use tempfile::TempDir;

use super::tests::sample_op;
use super::*;

#[test]
fn utf8_op_id_stage_mismatch_merge_dry_run_lzc_pin_hot_cap_and_timeline_dedup() {
    let dir = TempDir::new().expect("temp dir");
    let git_dir = dir.path();
    let now_secs = 1_795_608_000i64;
    let day = SECONDS_PER_DAY;

    let utf8_rec = sample_op(
        now_secs,
        "测试操作标识符超长",
        "commit",
        LogOutcome::Ok,
        true,
    );
    let formatted = utf8_rec.format_agent_line(true);
    assert!(formatted.contains("测试操作标识符超"));

    let day_9 = unix_secs_to_day_key(now_secs - 9 * day);
    let r1 = sample_op(now_secs - 9 * day, "op-a", "commit", LogOutcome::Ok, true);
    let r2 = sample_op(
        now_secs - 9 * day + 5,
        "op-b",
        "status",
        LogOutcome::Warn,
        false,
    );
    let arch = LossyDayArchive::from_records(day_9, LossyStage::Stage1Folded, &[r1], 100);
    let merged = arch.merge_with_records(LossyStage::Stage1Folded, &[r2], 120);
    assert_eq!(merged.total_ops, 2);
    assert_eq!(merged.mutating_ops, 1);
    assert_eq!(merged.warn_ops, 1);
    assert_eq!(merged.original_bytes, 220);

    let mut encoded = encode_lossy_archive(&merged).expect("encode");
    encoded[4] = LossyStage::Stage2MutatingOnly.to_u8();
    assert!(decode_lossy_archive(&encoded).is_err());

    let policy = LogRetentionPolicy::default();
    let ops_dir = git_dir.join(NORMAL_OPS_LOG_SUBDIR);
    let anom_dir = git_dir.join(ANOMALY_TRACE_SUBDIR);
    std::fs::create_dir_all(&ops_dir).expect("ops");
    std::fs::create_dir_all(&anom_dir).expect("anom");

    let day_10 = unix_secs_to_day_key(now_secs - 10 * day);
    let lzc_arch = LossyDayArchive::from_records(
        day_10.clone(),
        LossyStage::Stage1Folded,
        &[sample_op(
            now_secs - 10 * day,
            "op-lzc",
            "status",
            LogOutcome::Ok,
            false,
        )],
        90,
    );
    std::fs::write(
        ops_dir.join(format!("{day_10}.lzc")),
        encode_lossy_archive(&lzc_arch).expect("enc"),
    )
    .expect("write lzc");
    let raw_day_8 = unix_secs_to_day_key(now_secs - 8 * day);
    let rec_8 = sample_op(now_secs - 8 * day, "op-8", "commit", LogOutcome::Ok, true);
    std::fs::write(
        ops_dir.join(format!("{raw_day_8}.ndjson")),
        format!("{}\n", serde_json::to_string(&rec_8).expect("json")),
    )
    .expect("write ndjson");
    let win = AnomalyWindow {
        anomaly_ts_secs: now_secs - 9 * day,
        start_ts_secs: now_secs - 11 * day,
        end_ts_secs: now_secs - 7 * day,
        anomaly_op_id: "anom-seed".to_owned(),
        rule_id: None,
    };
    std::fs::write(
        anom_dir.join(ANOMALY_WINDOWS_FILE),
        format!("{}\n", serde_json::to_string(&win).expect("win")),
    )
    .expect("write win");

    let dry = run_tiered_disk_gc(git_dir, &policy, now_secs, false, true).expect("dry gc");
    assert_eq!(dry.anomaly_context_pinned, 2);
    assert!(!anom_dir.join(format!("anom-{day_10}.lzc")).exists());

    let real = run_tiered_disk_gc(git_dir, &policy, now_secs, false, false).expect("real gc");
    assert_eq!(real.anomaly_context_pinned, 2);
    assert!(anom_dir.join(format!("anom-{day_10}.lzc")).is_file());
    assert!(real.anomaly_files_preserved >= 2);

    let anom_timeline = query_agent_log_timeline(git_dir, 20, true);
    assert!(anom_timeline.iter().any(
        |entry| matches!(entry, LogTimelineItem::LossySummary { archive, .. } if archive.day == day_10)
    ));

    let dir2 = TempDir::new().expect("temp dir 2");
    let cap_policy = LogRetentionPolicy {
        max_hot_disk_bytes: 64 * 1024,
        ..LogRetentionPolicy::default()
    };
    record_structured_op(
        dir2.path(),
        &cap_policy,
        sample_op(now_secs - 10, "same-id", "pre-commit", LogOutcome::Ok, true),
    )
    .expect("rec1");
    record_structured_op(
        dir2.path(),
        &cap_policy,
        sample_op(now_secs - 10, "same-id", "commit", LogOutcome::Ok, true),
    )
    .expect("rec2");
    let tl = query_agent_log_timeline(dir2.path(), 10, false);
    assert_eq!(tl.len(), 2);

    let old_hot_day = unix_secs_to_day_key(now_secs - 2 * day);
    let mut big_payload = String::new();
    for idx in 0..400 {
        let mut r = sample_op(
            now_secs - 2 * day + idx,
            &format!("hot-{idx}"),
            "status",
            LogOutcome::Ok,
            false,
        );
        r.summary = "x".repeat(200);
        big_payload.push_str(&serde_json::to_string(&r).expect("ser"));
        big_payload.push('\n');
    }
    let ops2 = dir2.path().join(NORMAL_OPS_LOG_SUBDIR);
    std::fs::write(ops2.join(format!("{old_hot_day}.ndjson")), big_payload).expect("write hot");
    let cap_rep =
        run_tiered_disk_gc(dir2.path(), &cap_policy, now_secs, false, false).expect("cap");
    assert_eq!(cap_rep.lossy_compressed_segments, 1);
    assert!(ops2.join(format!("{old_hot_day}.lzc")).is_file());
    assert!(!ops2.join(format!("{old_hot_day}.ndjson")).exists());
}
