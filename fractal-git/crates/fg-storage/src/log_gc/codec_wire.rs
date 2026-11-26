//! Module: fg-storage::log_gc::codec_wire — `.lzc` Zlib Wire Encoding & Bucket Folding
//! File Path: crates/fg-storage/src/log_gc/codec_wire.rs
//! Architecture Role: Handles binary `[TXLG][stage][zlib payload]` serialization/deserialization
//!   with 4 MiB zip-bomb bounds and deterministic `(cmd, outcome, is_mutating)` bucket folding.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::codec::{
    LossyDayArchive, LossyOpBucket, LossyStage, LOSSY_ARCHIVE_MAGIC, MAX_LOSSY_ARCHIVE_BYTES,
};
use super::{LogOutcome, StructuredOpLogRecord};

#[derive(Clone, Copy)]
pub(super) struct BucketAccum {
    pub(super) outcome: LogOutcome,
    pub(super) is_mutating: bool,
    pub(super) count: u32,
    pub(super) first_ts: i64,
    pub(super) last_ts: i64,
}

/// Compresses a [`LossyDayArchive`] into binary `[TXLG][stage][zlib payload]`.
///
/// # Errors
///
/// Returns `std::io::Error` on serialization or zlib compression failure.
pub fn encode_lossy_archive(archive: &LossyDayArchive) -> io::Result<Vec<u8>> {
    let json = serde_json::to_vec(archive).map_err(io::Error::other)?;
    let mut encoder =
        ZlibEncoder::new(Vec::with_capacity(json.len() / 2 + 16), Compression::best());
    encoder.write_all(&json)?;
    let compressed = encoder.finish()?;
    let mut out = Vec::with_capacity(5 + compressed.len());
    out.extend_from_slice(&LOSSY_ARCHIVE_MAGIC);
    out.push(archive.stage.to_u8());
    out.extend_from_slice(&compressed);
    Ok(out)
}

/// Decompresses a binary `.lzc` archive written by [`encode_lossy_archive`].
///
/// # Errors
///
/// Returns `std::io::Error` on invalid magic, stage mismatch, decompression overflow, or bad JSON.
pub fn decode_lossy_archive(raw: &[u8]) -> io::Result<LossyDayArchive> {
    if raw.len() < 6 || raw[..4] != LOSSY_ARCHIVE_MAGIC {
        return Err(invalid_data("invalid TXLG lossy log archive header"));
    }
    let header_stage =
        LossyStage::from_u8(raw[4]).ok_or_else(|| invalid_data("unknown TXLG lossy stage byte"))?;
    let mut limited = ZlibDecoder::new(&raw[5..]).take(MAX_LOSSY_ARCHIVE_BYTES + 1);
    let mut inflated = Vec::new();
    limited.read_to_end(&mut inflated)?;
    if inflated.len() as u64 > MAX_LOSSY_ARCHIVE_BYTES {
        return Err(invalid_data(
            "TXLG lossy archive exceeds 4 MiB decompression ceiling",
        ));
    }
    let decoded: LossyDayArchive = serde_json::from_slice(&inflated).map_err(io::Error::other)?;
    if decoded.stage != header_stage {
        return Err(invalid_data(
            "TXLG header stage disagrees with decoded archive stage",
        ));
    }
    Ok(decoded)
}

fn invalid_data(msg: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, msg)
}

pub(super) fn upsert_bucket<'a>(
    map: &mut BTreeMap<(&'a str, u8, bool), BucketAccum>,
    cmd: &'a str,
    sample: BucketAccum,
) {
    let key = (cmd, outcome_rank(sample.outcome), sample.is_mutating);
    map.entry(key)
        .and_modify(|accum| {
            accum.count = accum.count.saturating_add(sample.count);
            accum.first_ts = accum.first_ts.min(sample.first_ts);
            accum.last_ts = accum.last_ts.max(sample.last_ts);
        })
        .or_insert(sample);
}

pub(super) fn fold_records_into_map<'a>(
    stage: LossyStage,
    records: &'a [StructuredOpLogRecord],
    counts: &mut (u32, u32, u32),
    map: &mut BTreeMap<(&'a str, u8, bool), BucketAccum>,
) {
    for rec in records {
        counts.0 = counts.0.saturating_add(1);
        if rec.is_mutating {
            counts.1 = counts.1.saturating_add(1);
        }
        if rec.outcome == LogOutcome::Warn {
            counts.2 = counts.2.saturating_add(1);
        }
        if retain_for_stage(stage, rec.is_mutating, rec.outcome) {
            let sample = BucketAccum {
                outcome: rec.outcome,
                is_mutating: rec.is_mutating,
                count: 1,
                first_ts: rec.ts_secs,
                last_ts: rec.ts_secs,
            };
            upsert_bucket(map, rec.cmd.as_str(), sample);
        }
    }
}

pub(super) fn materialize_buckets(
    stage: LossyStage,
    map: BTreeMap<(&str, u8, bool), BucketAccum>,
) -> Vec<LossyOpBucket> {
    if stage == LossyStage::Stage3DailySkeleton {
        return Vec::new();
    }
    map.into_iter()
        .map(|((cmd, _, _), accum)| LossyOpBucket {
            cmd: cmd.to_owned(),
            outcome: accum.outcome,
            is_mutating: accum.is_mutating,
            count: accum.count,
            first_ts: accum.first_ts,
            last_ts: accum.last_ts,
        })
        .collect()
}

pub(super) const fn retain_for_stage(
    stage: LossyStage,
    is_mutating: bool,
    outcome: LogOutcome,
) -> bool {
    match stage {
        LossyStage::Stage1Folded => true,
        LossyStage::Stage2MutatingOnly => is_mutating || matches!(outcome, LogOutcome::Warn),
        LossyStage::Stage3DailySkeleton => false,
    }
}

const fn outcome_rank(outcome: LogOutcome) -> u8 {
    match outcome {
        LogOutcome::Ok => 0,
        LogOutcome::Warn => 1,
        LogOutcome::Blocked => 2,
        LogOutcome::Anomaly => 3,
    }
}
