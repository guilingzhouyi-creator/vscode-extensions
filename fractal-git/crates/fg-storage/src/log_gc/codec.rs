//! Module: fg-storage::log_gc::codec — 7-to-14-Day Progressive Lossy Compression Codec
//! File Path: crates/fg-storage/src/log_gc/codec.rs
//! Architecture Role: Folds aged normal operation logs into progressively sparser high-ratio
//!   summaries as segments approach the 14-day disk expiry horizon, compressed via `flate2` zlib.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::codec_wire::{
    fold_records_into_map, materialize_buckets, retain_for_stage, upsert_bucket, BucketAccum,
};
use super::{LogOutcome, StructuredOpLogRecord};

pub use super::codec_wire::{decode_lossy_archive, encode_lossy_archive};

/// 4-byte binary header magic for lossy compressed daily log archives (`.lzc`).
pub const LOSSY_ARCHIVE_MAGIC: [u8; 4] = *b"TXLG";
/// Hard ceiling on decompressed `.lzc` JSON payload size (4 MiB) to defeat zip bombs.
pub const MAX_LOSSY_ARCHIVE_BYTES: u64 = 4 * 1024 * 1024;

/// Progressive lossy compaction stage between `lossy_compress_after_days` (7d) and `expire_after_days` (14d).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum LossyStage {
    /// Early decay (days 7..10): folds routine operations per `(cmd, outcome)` bucket, keeps counts + sample.
    Stage1Folded = 1,
    /// Mid decay (days 10..12): drops read-only routine ops from disk, retaining only mutating ops + warnings.
    Stage2MutatingOnly = 2,
    /// Late decay (days 12..14): collapses entire day to minimal daily count skeleton before natural expiry.
    Stage3DailySkeleton = 3,
}

impl LossyStage {
    /// Resolves progressive decay stage from segment age and policy `[lossy_after, expire_after)`.
    #[must_use]
    pub fn for_age(age_days: i64, lossy_after: u16, expire_after: u16) -> Self {
        let span = i64::from(expire_after.saturating_sub(lossy_after)).max(1);
        let pct = age_days
            .saturating_sub(i64::from(lossy_after))
            .max(0)
            .saturating_mul(100)
            / span;
        match pct {
            70.. => Self::Stage3DailySkeleton,
            40..=69 => Self::Stage2MutatingOnly,
            _ => Self::Stage1Folded,
        }
    }

    /// Compact wire byte.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes wire byte fail-closed.
    #[must_use]
    pub const fn from_u8(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Stage1Folded),
            2 => Some(Self::Stage2MutatingOnly),
            3 => Some(Self::Stage3DailySkeleton),
            _ => None,
        }
    }

    /// Compact label for Agent timeline lines.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stage1Folded => "S1-FOLD",
            Self::Stage2MutatingOnly => "S2-MUT",
            Self::Stage3DailySkeleton => "S3-SKEL",
        }
    }
}

/// Aggregated bucket summarizing repetitive normal records of identical `(cmd, outcome, is_mutating)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LossyOpBucket {
    /// Command or phase name.
    pub cmd: String,
    /// Outcome tag.
    pub outcome: LogOutcome,
    /// Whether this bucket represents mutating operations.
    pub is_mutating: bool,
    /// Number of folded operations.
    pub count: u32,
    /// Earliest Unix timestamp observed in this bucket.
    pub first_ts: i64,
    /// Latest Unix timestamp observed in this bucket.
    pub last_ts: i64,
}

/// Lossy compacted daily summary archive stored on disk as `ops/YYYY-MM-DD.lzc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LossyDayArchive {
    /// Calendar day (`YYYY-MM-DD`).
    pub day: String,
    /// Current progressive compaction stage (`Stage1Folded` -> `Stage2MutatingOnly` -> `Stage3DailySkeleton`).
    pub stage: LossyStage,
    /// Total original normal operations folded.
    pub total_ops: u32,
    /// Mutating operations count.
    pub mutating_ops: u32,
    /// Warning operations count.
    pub warn_ops: u32,
    /// Original uncompressed byte size before compaction (for disk-reclamation telemetry).
    pub original_bytes: u64,
    /// Retained buckets (empty in `Stage3DailySkeleton`).
    pub buckets: Vec<LossyOpBucket>,
}

impl LossyDayArchive {
    /// Builds a lossy summary from raw normal daily records at `stage`.
    #[must_use]
    pub fn from_records(
        day: String,
        stage: LossyStage,
        records: &[StructuredOpLogRecord],
        original_bytes: u64,
    ) -> Self {
        let mut counts = (0u32, 0u32, 0u32);
        let mut map: BTreeMap<(&str, u8, bool), BucketAccum> = BTreeMap::new();
        fold_records_into_map(stage, records, &mut counts, &mut map);
        Self {
            day,
            stage,
            total_ops: counts.0,
            mutating_ops: counts.1,
            warn_ops: counts.2,
            original_bytes,
            buckets: materialize_buckets(stage, map),
        }
    }

    /// Merges late-arriving normal records into an existing archive at `stage` without data loss.
    #[must_use]
    pub fn merge_with_records(
        &self,
        stage: LossyStage,
        records: &[StructuredOpLogRecord],
        extra_bytes: u64,
    ) -> Self {
        let effective = stage.max(self.stage);
        let mut counts = (self.total_ops, self.mutating_ops, self.warn_ops);
        let mut map: BTreeMap<(&str, u8, bool), BucketAccum> = BTreeMap::new();
        for existing in &self.buckets {
            if retain_for_stage(effective, existing.is_mutating, existing.outcome) {
                let sample = BucketAccum {
                    outcome: existing.outcome,
                    is_mutating: existing.is_mutating,
                    count: existing.count,
                    first_ts: existing.first_ts,
                    last_ts: existing.last_ts,
                };
                upsert_bucket(&mut map, existing.cmd.as_str(), sample);
            }
        }
        fold_records_into_map(effective, records, &mut counts, &mut map);
        Self {
            day: self.day.clone(),
            stage: effective,
            total_ops: counts.0,
            mutating_ops: counts.1,
            warn_ops: counts.2,
            original_bytes: self.original_bytes.saturating_add(extra_bytes),
            buckets: materialize_buckets(effective, map),
        }
    }

    /// Progressively decays an already-compressed archive to a stricter `next_stage`.
    #[must_use]
    pub fn decay_to_stage(&self, next_stage: LossyStage) -> Self {
        if next_stage <= self.stage {
            return self.clone();
        }
        let buckets = match next_stage {
            LossyStage::Stage1Folded => self.buckets.clone(),
            LossyStage::Stage2MutatingOnly => self
                .buckets
                .iter()
                .filter(|b| retain_for_stage(next_stage, b.is_mutating, b.outcome))
                .cloned()
                .collect(),
            LossyStage::Stage3DailySkeleton => Vec::new(),
        };
        Self {
            day: self.day.clone(),
            stage: next_stage,
            total_ops: self.total_ops,
            mutating_ops: self.mutating_ops,
            warn_ops: self.warn_ops,
            original_bytes: self.original_bytes,
            buckets,
        }
    }

    /// Renders one token-lean Agent timeline line describing this lossy archived day.
    #[must_use]
    pub fn format_agent_line(&self, compressed_bytes: u64) -> String {
        let ratio = self
            .original_bytes
            .checked_sub(0)
            .filter(|&b| b > 0)
            .map_or(0, |orig| {
                orig.saturating_sub(compressed_bytes).saturating_mul(100) / orig
            });
        let mut line = format!(
            "~ {} [LOSSY {} -{}%disk] ops={} mut={} warn={}",
            self.day,
            self.stage.as_str(),
            ratio,
            self.total_ops,
            self.mutating_ops,
            self.warn_ops
        );
        if !self.buckets.is_empty() {
            line.push_str(" |");
            for bucket in self.buckets.iter().take(4) {
                let _ = write!(
                    line,
                    " {}:{}x{}",
                    bucket.cmd,
                    bucket.outcome.compact_tag(),
                    bucket.count
                );
            }
        }
        line
    }
}
