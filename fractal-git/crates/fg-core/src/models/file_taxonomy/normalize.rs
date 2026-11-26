//! Module: fg-core::models::file_taxonomy::normalize — Key Normalization & Hygiene Modulation
//! File Path: crates/fg-core/src/models/file_taxonomy/normalize.rs
//! Architecture Role: Validates/normalizes taxonomy rule keys (`.ext`, `.d.ts`, `prefix:`, `exact:`)
//!   and modulates un-overridden classifications against active [`HygieneCapabilities`].

use crate::error::{FractalError, FractalResult};
use crate::models::hygiene_profile::HygieneCapabilities;

use super::matcher::{extract_file_name, single_suffix_of};
use super::{
    AnalyzerDialect, AuditTreatment, FileArtifactKind, ProjectionTreatment, ResolvedFilePolicy,
    BASIS_POINTS_ONE, MAX_EXTENSION_KEY_LEN,
};

/// Normalizes an extension, compound extension, prefix (`prefix:<stem>`), or exact filename key.
///
/// Packaged-binary developers can register arbitrary extensions (e.g. `.proto`, `.wgsl`, `.d.ts`,
/// `prefix:.env.`, `exact:customfile`) without recompiling Taxis.
///
/// # Errors
///
/// Returns [`FractalError::PolicyViolation`] on empty, oversized, non-ASCII, or unsafe tokens.
pub fn normalize_extension_key(raw: &str) -> FractalResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(FractalError::PolicyViolation(
            "extension key cannot be empty".to_owned(),
        ));
    }
    if !trimmed.is_ascii() {
        return Err(FractalError::PolicyViolation(format!(
            "extension key '{trimmed}' must be pure ASCII"
        )));
    }
    if trimmed.contains(['/', '\\', '*', '?', '\0'])
        || trimmed.bytes().any(|b| b.is_ascii_whitespace())
    {
        return Err(FractalError::PolicyViolation(format!(
            "extension key '{trimmed}' contains invalid path or whitespace characters"
        )));
    }
    let lower = trimmed.to_ascii_lowercase();
    let normalized = if let Some(stem) = lower.strip_prefix("prefix:") {
        if stem.is_empty() || stem.contains(':') {
            return Err(FractalError::PolicyViolation(format!(
                "invalid prefix taxonomy key '{trimmed}'"
            )));
        }
        format!("prefix:{stem}")
    } else if let Some(exact) = lower.strip_prefix("exact:") {
        if exact.is_empty() || exact.contains(':') {
            return Err(FractalError::PolicyViolation(format!(
                "invalid exact filename taxonomy key '{trimmed}'"
            )));
        }
        format!("exact:{exact}")
    } else {
        if lower.contains(':') {
            return Err(FractalError::PolicyViolation(format!(
                "extension key '{trimmed}' contains unexpected ':' (use prefix:<stem> or exact:<name>)"
            )));
        }
        let is_special_exact = matches!(
            lower.as_str(),
            "cargo.lock"
                | "package-lock.json"
                | "makefile"
                | "dockerfile"
                | "cmakelists.txt"
                | "justfile"
        );
        if lower.starts_with('.') || is_special_exact {
            lower
        } else {
            format!(".{lower}")
        }
    };
    if normalized.len() > MAX_EXTENSION_KEY_LEN || normalized == "." || normalized.ends_with("..") {
        return Err(FractalError::PolicyViolation(format!(
            "normalized extension key '{normalized}' must be 2..={MAX_EXTENSION_KEY_LEN} bytes"
        )));
    }
    Ok(normalized)
}

pub(super) fn apply_hygiene_modulation(
    rel_path: &str,
    mut resolved: ResolvedFilePolicy,
    is_binary: bool,
    hygiene: HygieneCapabilities,
) -> ResolvedFilePolicy {
    resolved.enforce_density_guard &= hygiene.density_guard();
    if resolved.has_explicit_override || is_binary {
        return resolved;
    }
    if !hygiene.strict_no_js() && is_js_family_path(rel_path) {
        resolved.kind = FileArtifactKind::SourceCode;
        resolved.projection_treatment = ProjectionTreatment::Writable;
        resolved.dialect = AnalyzerDialect::GenericText;
        resolved.allow_in_agent_projection = true;
        resolved.allow_commit_in_strict = true;
        resolved.max_file_bytes = 256 * 1024;
        if hygiene.eloc_bounds() {
            resolved.audit_treatment = AuditTreatment::TextEloc;
            resolved.new_file_add_ceiling_tenths = 2400;
            resolved.existing_add_ceiling_tenths = 1800;
            resolved.refactor_add_ceiling_tenths = 2600;
            resolved.file_del_ceiling_tenths = 1200;
            resolved.batch_add_weight_bps = BASIS_POINTS_ONE;
            resolved.min_batch_turnover_exempt = false;
        } else {
            resolved.audit_treatment = AuditTreatment::SecretAndConflict;
        }
        return resolved;
    }
    if !resolved.matched_known && !hygiene.strict_unknown_ext() {
        resolved.audit_treatment = AuditTreatment::SecretAndConflict;
        resolved.projection_treatment = ProjectionTreatment::Writable;
        resolved.dialect = AnalyzerDialect::GenericText;
        resolved.allow_in_agent_projection = true;
        resolved.allow_commit_in_strict = true;
        resolved.max_file_bytes = 256 * 1024;
    }
    resolved
}

fn is_js_family_path(rel_path: &str) -> bool {
    let lower_ext = single_suffix_of(extract_file_name(rel_path));
    matches!(
        lower_ext,
        Some(ext)
            if ext.eq_ignore_ascii_case(".js")
                || ext.eq_ignore_ascii_case(".jsx")
                || ext.eq_ignore_ascii_case(".mjs")
                || ext.eq_ignore_ascii_case(".cjs")
    )
}

pub(super) fn lowercase_ascii_into<'a>(
    input: &str,
    buf: &'a mut [u8; MAX_EXTENSION_KEY_LEN],
) -> Option<&'a str> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_EXTENSION_KEY_LEN || !input.is_ascii() {
        return None;
    }
    let mut idx = 0usize;
    while idx < bytes.len() {
        buf[idx] = bytes[idx].to_ascii_lowercase();
        idx += 1;
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

pub(super) fn starts_with_ignore_ascii_case(haystack: &str, lower_ascii_prefix: &str) -> bool {
    let prefix_bytes = lower_ascii_prefix.as_bytes();
    let hay_bytes = haystack.as_bytes();
    if hay_bytes.len() < prefix_bytes.len() {
        return false;
    }
    hay_bytes[..prefix_bytes.len()].eq_ignore_ascii_case(prefix_bytes)
}
