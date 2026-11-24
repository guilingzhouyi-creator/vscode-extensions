//! Module: fg-native — WKTR Record Extension Codec & Scope Matchers
//! File Path: crates/fg-native/src/sections/worktree_record_ext.rs
//! Architecture Role: Encodes and decodes v1 `WKTR` trailing fractal metadata (`fractal_ref`,
//!   `projection_tier`, `exclude_patterns`, materialized counts/bytes) and provides exclude-aware
//!   `ProjectionScope` construction helpers.

use fg_core::models::{ProjectionScope, ProjectionTier};

use crate::codec::{FieldReader, FieldWriter};
use crate::error::{NativeError, NativeResult};

use super::WorktreeRecord;

/// Base extension payload version (v1) preserving byte-for-byte unlocked layout.
const WKTR_EXT_VERSION_V1: u8 = 1;
/// Extended payload version (v2) carrying administrative `locked` & `lock_reason`.
const WKTR_EXT_VERSION_V2: u8 = 2;
/// Sentinel byte encoding `None` for `projection_tier`.
const PROJECTION_TIER_NONE: u8 = 0xFF;

#[derive(Default)]
pub(super) struct DecodedWorktreeExt {
    pub(super) fractal_ref: Option<String>,
    pub(super) projection_tier: Option<ProjectionTier>,
    pub(super) exclude_patterns: Vec<String>,
    pub(super) writable_file_count: u32,
    pub(super) materialized_file_count: u32,
    pub(super) materialized_bytes: u64,
    pub(super) locked: bool,
    pub(super) lock_reason: Option<String>,
}

pub(super) fn to_projection_scope(record: &WorktreeRecord) -> ProjectionScope {
    let tier = record.projection_tier.unwrap_or(if record.is_full {
        ProjectionTier::SystemTrunk
    } else {
        ProjectionTier::SubAgent
    });
    let include_patterns = if record.is_full {
        Vec::new()
    } else {
        record
            .scopes
            .iter()
            .map(|scope| normalize_scope_for_projection(scope))
            .collect()
    };
    let exclude_patterns = record
        .exclude_patterns
        .iter()
        .map(|excl| normalize_exclude_for_projection(excl))
        .collect();
    ProjectionScope {
        tier,
        include_patterns,
        exclude_patterns,
    }
}

pub(super) fn encode_record_extensions(
    writer: &mut FieldWriter,
    record: &WorktreeRecord,
) -> NativeResult<()> {
    let is_v2 = record.locked || record.lock_reason.is_some();
    writer.write_u8(if is_v2 {
        WKTR_EXT_VERSION_V2
    } else {
        WKTR_EXT_VERSION_V1
    });
    match record.fractal_ref.as_deref() {
        Some(fractal_ref) => {
            writer.write_u8(1);
            writer.write_string("worktree_fractal_ref", fractal_ref)?;
        }
        None => writer.write_u8(0),
    }
    writer.write_u8(projection_tier_to_u8(record.projection_tier));
    let excl_count =
        u16::try_from(record.exclude_patterns.len()).map_err(|_| NativeError::CountExceeded {
            field: "worktree_excludes",
            declared: record.exclude_patterns.len(),
            ceiling: u16::MAX as usize,
        })?;
    writer.write_u16(excl_count);
    for excl in &record.exclude_patterns {
        writer.write_string("worktree_exclude", excl)?;
    }
    writer.write_u32(record.writable_file_count);
    writer.write_u32(record.materialized_file_count);
    writer.write_u64(record.materialized_bytes);
    if is_v2 {
        writer.write_u8(u8::from(record.locked));
        match record.lock_reason.as_deref() {
            Some(reason) => {
                writer.write_u8(1);
                writer.write_string("worktree_lock_reason", reason)?;
            }
            None => writer.write_u8(0),
        }
    }
    Ok(())
}

fn read_flag_byte(reader: &mut FieldReader<'_>, field: &'static str) -> NativeResult<bool> {
    match reader.read_u8(field)? {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(NativeError::UnknownDiscriminant {
            field,
            value: other,
        }),
    }
}

pub(super) fn decode_record_extensions(
    reader: &mut FieldReader<'_>,
) -> NativeResult<DecodedWorktreeExt> {
    let ext_ver = reader.read_u8("worktree_ext_version")?;
    if ext_ver != WKTR_EXT_VERSION_V1 && ext_ver != WKTR_EXT_VERSION_V2 {
        return Err(NativeError::UnknownDiscriminant {
            field: "worktree_ext_version",
            value: ext_ver,
        });
    }
    let has_ref = read_flag_byte(reader, "worktree_has_fractal_ref")?;
    let fractal_ref = if has_ref {
        Some(reader.read_string("worktree_fractal_ref")?)
    } else {
        None
    };
    let projection_tier = projection_tier_from_u8(reader.read_u8("worktree_projection_tier")?)?;
    let excl_count = reader.read_u16("worktree_exclude_count")? as usize;
    let mut exclude_patterns = Vec::with_capacity(excl_count.min(64));
    for _ in 0..excl_count {
        exclude_patterns.push(reader.read_string("worktree_exclude")?);
    }
    let writable_file_count = reader.read_u32("worktree_writable_file_count")?;
    let materialized_file_count = reader.read_u32("worktree_materialized_file_count")?;
    let materialized_bytes = reader.read_u64("worktree_materialized_bytes")?;
    let (locked, lock_reason) = if ext_ver == WKTR_EXT_VERSION_V2 {
        let is_locked = read_flag_byte(reader, "worktree_locked")?;
        let has_reason = read_flag_byte(reader, "worktree_has_lock_reason")?;
        let reason_text = if has_reason {
            Some(reader.read_string("worktree_lock_reason")?)
        } else {
            None
        };
        (is_locked, reason_text)
    } else {
        (false, None)
    };
    Ok(DecodedWorktreeExt {
        fractal_ref,
        projection_tier,
        exclude_patterns,
        writable_file_count,
        materialized_file_count,
        materialized_bytes,
        locked,
        lock_reason,
    })
}

pub(super) fn matches_exclude_pattern(relative_path: &str, pattern: &str) -> bool {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed == "*" || trimmed == "**" {
        return !relative_path.is_empty();
    }
    if let Some(ext_suffix) = trimmed.strip_prefix("*.") {
        return relative_path.rsplit_once('.').is_some_and(|(_, ext)| {
            !ext.contains(['/', '\\']) && ext.eq_ignore_ascii_case(ext_suffix)
        });
    }
    fg_core::path_matches_scope(relative_path, trimmed)
}

fn projection_tier_to_u8(tier: Option<ProjectionTier>) -> u8 {
    match tier {
        None => PROJECTION_TIER_NONE,
        Some(ProjectionTier::SystemTrunk) => 0,
        Some(ProjectionTier::IntegrationCell) => 1,
        Some(ProjectionTier::AgentCard) => 2,
        Some(ProjectionTier::SubAgent) => 3,
    }
}

fn projection_tier_from_u8(value: u8) -> NativeResult<Option<ProjectionTier>> {
    match value {
        PROJECTION_TIER_NONE => Ok(None),
        0 => Ok(Some(ProjectionTier::SystemTrunk)),
        1 => Ok(Some(ProjectionTier::IntegrationCell)),
        2 => Ok(Some(ProjectionTier::AgentCard)),
        3 => Ok(Some(ProjectionTier::SubAgent)),
        other => Err(NativeError::UnknownDiscriminant {
            field: "worktree_projection_tier",
            value: other,
        }),
    }
}

fn normalize_scope_for_projection(raw: &str) -> String {
    let trimmed = raw.trim_matches(['/', '\\']);
    if trimmed == "*" || trimmed == "**" {
        return String::from("**");
    }
    if trimmed.starts_with("*.") || trimmed.ends_with("/**") {
        return String::from(trimmed);
    }
    let mut out = String::with_capacity(trimmed.len() + 3);
    out.push_str(trimmed);
    out.push_str("/**");
    out
}

fn normalize_exclude_for_projection(raw: &str) -> String {
    normalize_scope_for_projection(raw)
}
