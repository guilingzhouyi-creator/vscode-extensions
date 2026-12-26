//! Module: fg-core::models::file_taxonomy::codec — Binary Wire Codec for Dual-Track Extension Rules
//! File Path: crates/fg-core/src/models/file_taxonomy/codec.rs
//! Architecture Role: Encodes and decodes compact little-endian `FileTaxonomyPolicy` frames inside
//!   authenticated `TXPF` v4 vaults with zero JSON dependence.

use crate::constants::policy::MAX_CUSTOM_EXTENSION_RULES;
use crate::error::{FractalError, FractalResult};
use crate::models::branch_policy::wire_decode::{
    read_bool, read_len_str, read_u16, read_u32, read_u64, read_u8,
};
use crate::models::branch_policy::wire_encode::{
    write_bool, write_len_str, write_u16, write_u32, write_u64, write_u8,
};

use super::{
    AnalyzerDialect, AuditTreatment, ExtensionRule, FileArtifactKind, FileTaxonomyPolicy,
    ProjectionTreatment,
};

const FLAG_ALLOW_PROJECT: u8 = 1 << 0;
const FLAG_ALLOW_COMMIT_STRICT: u8 = 1 << 1;
const FLAG_ENFORCE_AST: u8 = 1 << 2;
const FLAG_ENFORCE_DENSITY: u8 = 1 << 3;
const FLAG_TURNOVER_EXEMPT: u8 = 1 << 4;
const ALLOWED_FLAG_MASK: u8 = FLAG_ALLOW_PROJECT
    | FLAG_ALLOW_COMMIT_STRICT
    | FLAG_ENFORCE_AST
    | FLAG_ENFORCE_DENSITY
    | FLAG_TURNOVER_EXEMPT;

impl FileTaxonomyPolicy {
    /// Encodes the policy into compact little-endian binary bytes without JSON.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when override validation or ceiling checks fail.
    pub fn encode_binary(&self, out: &mut Vec<u8>) -> FractalResult<()> {
        if self.overrides.len() > MAX_CUSTOM_EXTENSION_RULES {
            return Err(FractalError::PolicyViolation(format!(
                "file taxonomy override count ({}) exceeds ceiling {MAX_CUSTOM_EXTENSION_RULES}",
                self.overrides.len()
            )));
        }
        write_bool(out, self.strict_reject_unknown_extensions);
        let count = u16::try_from(self.overrides.len()).map_err(|_| {
            FractalError::PolicyViolation("file taxonomy override count overflows u16".to_owned())
        })?;
        write_u16(out, count);

        let mut prev_key: Option<&str> = None;
        for rule in &self.overrides {
            rule.validate()?;
            if let Some(prev) = prev_key {
                if prev >= rule.extension.as_str() {
                    return Err(err_unsorted_override(&rule.extension));
                }
            }
            prev_key = Some(rule.extension.as_str());
            encode_single_rule(out, rule)?;
        }
        Ok(())
    }

    /// Decodes a compact binary `FileTaxonomyPolicy` from `payload` at `cursor`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on truncation, unsorted keys, invalid flags,
    /// or rule ceiling violations.
    pub fn decode_binary(payload: &[u8], cursor: &mut usize) -> FractalResult<Self> {
        let strict_reject_unknown_extensions =
            read_bool(payload, cursor, "strict_reject_unknown_extensions")?;
        let count = usize::from(read_u16(payload, cursor, "taxonomy_override_count")?);
        if count > MAX_CUSTOM_EXTENSION_RULES {
            return Err(FractalError::PolicyViolation(format!(
                "taxonomy override count {count} exceeds ceiling {MAX_CUSTOM_EXTENSION_RULES}"
            )));
        }
        let mut overrides = Vec::with_capacity(count);
        for _ in 0..count {
            let rule = decode_single_rule(payload, cursor)?;
            if let Some(previous) = overrides.last() {
                if previous_key_order_invalid(previous, &rule) {
                    return Err(err_unsorted_override(&rule.extension));
                }
            }
            overrides.push(rule);
        }
        Ok(Self {
            strict_reject_unknown_extensions,
            overrides,
        })
    }
}

fn encode_single_rule(out: &mut Vec<u8>, rule: &ExtensionRule) -> FractalResult<()> {
    write_len_str(out, &rule.extension)?;
    write_u8(out, rule.kind.to_u8());
    write_u8(out, rule.audit_treatment.to_u8());
    write_u8(out, rule.projection_treatment.to_u8());
    write_u8(out, rule.dialect.to_u8());
    let mut flags = 0u8;
    if rule.allow_in_agent_projection {
        flags |= FLAG_ALLOW_PROJECT;
    }
    if rule.allow_commit_in_strict {
        flags |= FLAG_ALLOW_COMMIT_STRICT;
    }
    if rule.enforce_ast_audit {
        flags |= FLAG_ENFORCE_AST;
    }
    if rule.enforce_density_guard {
        flags |= FLAG_ENFORCE_DENSITY;
    }
    if rule.min_batch_turnover_exempt {
        flags |= FLAG_TURNOVER_EXEMPT;
    }
    write_u8(out, flags);
    write_u16(out, rule.projection_weight_bps);
    write_u16(out, rule.batch_add_weight_bps);
    write_u32(out, rule.file_add_floor_tenths);
    write_u32(out, rule.new_file_add_ceiling_tenths);
    write_u32(out, rule.existing_add_ceiling_tenths);
    write_u32(out, rule.refactor_add_ceiling_tenths);
    write_u32(out, rule.file_del_ceiling_tenths);
    write_u64(out, rule.max_file_bytes);
    Ok(())
}

fn decode_single_rule(payload: &[u8], cursor: &mut usize) -> FractalResult<ExtensionRule> {
    let extension = read_len_str(payload, cursor, "taxonomy_extension")?;
    let kind = FileArtifactKind::from_u8(read_u8(payload, cursor, "taxonomy_kind")?)?;
    let audit_treatment =
        AuditTreatment::from_u8(read_u8(payload, cursor, "taxonomy_audit_treatment")?)?;
    let projection_treatment =
        ProjectionTreatment::from_u8(read_u8(payload, cursor, "taxonomy_projection_treatment")?)?;
    let dialect = AnalyzerDialect::from_u8(read_u8(payload, cursor, "taxonomy_dialect")?)?;
    let flags = read_u8(payload, cursor, "taxonomy_flags")?;
    if flags & !ALLOWED_FLAG_MASK != 0 {
        return Err(err_reserved_flags(flags));
    }
    let projection_weight_bps = read_u16(payload, cursor, "projection_weight_bps")?;
    let batch_add_weight_bps = read_u16(payload, cursor, "batch_add_weight_bps")?;
    let file_add_floor_tenths = read_u32(payload, cursor, "file_add_floor_tenths")?;
    let new_file_add_ceiling_tenths = read_u32(payload, cursor, "new_file_add_ceiling_tenths")?;
    let existing_add_ceiling_tenths = read_u32(payload, cursor, "existing_add_ceiling_tenths")?;
    let refactor_add_ceiling_tenths = read_u32(payload, cursor, "refactor_add_ceiling_tenths")?;
    let file_del_ceiling_tenths = read_u32(payload, cursor, "file_del_ceiling_tenths")?;
    let max_file_bytes = read_u64(payload, cursor, "max_file_bytes")?;

    let rule = ExtensionRule {
        extension,
        kind,
        audit_treatment,
        projection_treatment,
        dialect,
        allow_in_agent_projection: (flags & FLAG_ALLOW_PROJECT) != 0,
        allow_commit_in_strict: (flags & FLAG_ALLOW_COMMIT_STRICT) != 0,
        enforce_ast_audit: (flags & FLAG_ENFORCE_AST) != 0,
        enforce_density_guard: (flags & FLAG_ENFORCE_DENSITY) != 0,
        min_batch_turnover_exempt: (flags & FLAG_TURNOVER_EXEMPT) != 0,
        projection_weight_bps,
        batch_add_weight_bps,
        file_add_floor_tenths,
        new_file_add_ceiling_tenths,
        existing_add_ceiling_tenths,
        refactor_add_ceiling_tenths,
        file_del_ceiling_tenths,
        max_file_bytes,
    };
    rule.validate()?;
    Ok(rule)
}

fn previous_key_order_invalid(previous: &ExtensionRule, current: &ExtensionRule) -> bool {
    previous.extension.as_str() >= current.extension.as_str()
}

#[cold]
pub(super) fn err_invalid_kind_byte(value: u8) -> FractalError {
    FractalError::PolicyViolation(format!(
        "invalid file artifact kind byte '{value}' in policy payload"
    ))
}

#[cold]
fn err_reserved_flags(flags: u8) -> FractalError {
    FractalError::PolicyViolation(format!(
        "reserved flag bits set in file taxonomy rule (0x{flags:02X})"
    ))
}

#[cold]
fn err_unsorted_override(ext: &str) -> FractalError {
    FractalError::PolicyViolation(format!(
        "file taxonomy overrides are not strictly ascending at '{ext}'"
    ))
}
