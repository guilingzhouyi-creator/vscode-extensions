//! Module: fg-storage::log_gc::engine_gc — 7d/14d Retention Compaction & Hot-Cap Eviction
//! File Path: crates/fg-storage/src/log_gc/engine_gc.rs
//! Architecture Role: Executes segment age classification, progressive `.lzc` decay, `.ndjson`
//!   rollover, and `max_hot_disk_bytes` early compaction for `run_tiered_disk_gc`.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use fg_core::fs_atomic::write_file_atomic;
use fg_core::models::LogRetentionPolicy;

use super::codec::{decode_lossy_archive, encode_lossy_archive, LossyDayArchive, LossyStage};
use super::engine::{AnomalyWindow, LogGcReport};
use super::query::day_overlaps_windows;
use super::{
    collect_sorted_dir_entries, day_bounds_secs, parse_day_key, read_ndjson_records,
    SECONDS_PER_DAY,
};

struct HotSegment {
    seg_date: NaiveDate,
    path: PathBuf,
    file_bytes: u64,
}

pub(super) fn compact_ops_directory(
    ops_dir: &Path,
    policy: &LogRetentionPolicy,
    windows: &[AnomalyWindow],
    ctx: (i64, NaiveDate, bool),
    report: &mut LogGcReport,
) -> std::io::Result<()> {
    let (now_secs, today, dry_run) = ctx;
    let mut hot_segments: Vec<HotSegment> = Vec::new();
    let mut total_hot_bytes = 0u64;
    for path in collect_sorted_dir_entries(ops_dir)? {
        let Some((day_stem, is_lzc, seg_date)) = parse_ops_segment_name(&path) else {
            continue;
        };
        let age_days = full_closed_days(seg_date, now_secs);
        let file_bytes = fs::metadata(&path).map_or(0u64, |m| m.len());
        if age_days >= i64::from(policy.expire_after_days) {
            if !dry_run {
                let _ = fs::remove_file(&path);
            }
            report.expired_segments_deleted += 1;
            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(file_bytes);
        } else if age_days < i64::from(policy.lossy_compress_after_days) {
            report.hot_segments_kept += 1;
            if !is_lzc {
                total_hot_bytes = total_hot_bytes.saturating_add(file_bytes);
                hot_segments.push(HotSegment {
                    seg_date,
                    path,
                    file_bytes,
                });
            }
        } else {
            let stage = LossyStage::for_age(
                age_days,
                policy.lossy_compress_after_days,
                policy.expire_after_days,
            );
            let saved = if is_lzc {
                decay_existing_lzc(&path, stage, (file_bytes, dry_run))?
            } else {
                Some(roll_ndjson_to_lzc(
                    &path,
                    (day_stem, stage),
                    (file_bytes, dry_run),
                )?)
            };
            if let Some(reclaimed) = saved {
                report.lossy_compressed_segments += 1;
                report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(reclaimed);
            }
        }
    }

    enforce_hot_disk_cap(
        &hot_segments,
        windows,
        (policy.max_hot_disk_bytes, total_hot_bytes, today, dry_run),
        report,
    )
}

fn enforce_hot_disk_cap(
    hot_segments: &[HotSegment],
    windows: &[AnomalyWindow],
    ctx: (u64, u64, NaiveDate, bool),
    report: &mut LogGcReport,
) -> std::io::Result<()> {
    let (max_hot_bytes, mut total_hot_bytes, today, dry_run) = ctx;
    if total_hot_bytes <= max_hot_bytes {
        return Ok(());
    }
    for seg in hot_segments {
        if total_hot_bytes <= max_hot_bytes {
            break;
        }
        if seg.seg_date >= today || day_overlaps_windows(seg.seg_date, windows) {
            continue;
        }
        let Some((day_stem, _, _)) = parse_ops_segment_name(&seg.path) else {
            continue;
        };
        let saved = roll_ndjson_to_lzc(
            &seg.path,
            (day_stem, LossyStage::Stage1Folded),
            (seg.file_bytes, dry_run),
        )?;
        report.hot_segments_kept = report.hot_segments_kept.saturating_sub(1);
        report.lossy_compressed_segments += 1;
        total_hot_bytes = total_hot_bytes.saturating_sub(seg.file_bytes);
        report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(saved);
    }
    Ok(())
}

fn parse_ops_segment_name(path: &Path) -> Option<(&str, bool, NaiveDate)> {
    let name = path.file_name().and_then(|n| n.to_str())?;
    let (stem, is_lzc) = name
        .strip_suffix(".ndjson")
        .map(|s| (s, false))
        .or_else(|| name.strip_suffix(".lzc").map(|s| (s, true)))?;
    Some((stem, is_lzc, parse_day_key(stem)?))
}

fn full_closed_days(seg_date: NaiveDate, now_secs: i64) -> i64 {
    let Some((_, seg_end_secs)) = day_bounds_secs(seg_date) else {
        return 0;
    };
    if now_secs >= seg_end_secs {
        (now_secs - seg_end_secs) / SECONDS_PER_DAY
    } else {
        0
    }
}

fn decay_existing_lzc(
    path: &Path,
    target_stage: LossyStage,
    meta: (u64, bool),
) -> std::io::Result<Option<u64>> {
    let (file_bytes, dry_run) = meta;
    let Ok(existing) = fs::read(path).and_then(|raw| decode_lossy_archive(&raw)) else {
        return Ok(None);
    };
    if target_stage <= existing.stage {
        return Ok(None);
    }
    let encoded = encode_lossy_archive(&existing.decay_to_stage(target_stage))?;
    if !dry_run {
        write_file_atomic(path, &encoded, false)?;
    }
    Ok(Some(file_bytes.saturating_sub(encoded.len() as u64)))
}

fn roll_ndjson_to_lzc(
    ndjson_path: &Path,
    target: (&str, LossyStage),
    meta: (u64, bool),
) -> std::io::Result<u64> {
    let (day_stem, target_stage) = target;
    let (file_bytes, dry_run) = meta;
    let dest = ndjson_path.with_extension("lzc");
    let records = read_ndjson_records(ndjson_path);
    let prior = dest
        .is_file()
        .then(|| fs::read(&dest).ok())
        .flatten()
        .and_then(|raw| {
            decode_lossy_archive(&raw)
                .ok()
                .map(|arch| (arch, raw.len() as u64))
        });
    let (archive, prior_bytes) = match prior {
        Some((prev, prev_len)) => (
            prev.merge_with_records(target_stage, &records, file_bytes),
            prev_len,
        ),
        None => (
            LossyDayArchive::from_records(day_stem.to_owned(), target_stage, &records, file_bytes),
            0,
        ),
    };
    let encoded = encode_lossy_archive(&archive)?;
    if !dry_run {
        write_file_atomic(&dest, &encoded, false)?;
        let _ = fs::remove_file(ndjson_path);
    }
    Ok(file_bytes
        .saturating_add(prior_bytes)
        .saturating_sub(encoded.len() as u64))
}
