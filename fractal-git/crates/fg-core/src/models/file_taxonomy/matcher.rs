//! Module: fg-core::models::file_taxonomy::matcher — Zero-Alloc Path Classifier & Key Normalizer
//! File Path: crates/fg-core/src/models/file_taxonomy/matcher.rs
//! Architecture Role: Classifies paths deterministically without heap allocation and maintains
//!   sorted repository extension override tables.

use crate::constants::policy::MAX_CUSTOM_EXTENSION_RULES;
use crate::error::{FractalError, FractalResult};

use super::catalog::{DEFAULT_EXT_RULES, SPECIAL_FILENAME_RULES};
use super::{
    ExtensionRule, FileArtifactKind, FileTaxonomyPolicy, ResolvedFilePolicy, BASIS_POINTS_ONE,
    MAX_EXTENSION_KEY_LEN,
};

impl FileTaxonomyPolicy {
    /// Inserts or replaces an override rule while keeping `overrides` strictly sorted.
    ///
    /// # Errors
    ///
    /// Propagates validation errors or count ceiling overflow.
    pub fn upsert_override(&mut self, rule: ExtensionRule) -> FractalResult<()> {
        rule.validate()?;
        match self
            .overrides
            .binary_search_by(|existing| existing.extension.cmp(&rule.extension))
        {
            Ok(pos) => {
                self.overrides[pos] = rule;
                Ok(())
            }
            Err(pos) => {
                if self.overrides.len() >= MAX_CUSTOM_EXTENSION_RULES {
                    return Err(FractalError::PolicyViolation(format!(
                        "custom extension override count reached ceiling {MAX_CUSTOM_EXTENSION_RULES}"
                    )));
                }
                self.overrides.insert(pos, rule);
                Ok(())
            }
        }
    }

    /// Removes an override entry by extension key, returning `true` when present.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `raw_extension` is malformed.
    pub fn remove_override(&mut self, raw_extension: &str) -> FractalResult<bool> {
        let key = normalize_extension_key(raw_extension)?;
        if let Ok(pos) = self
            .overrides
            .binary_search_by(|existing| existing.extension.as_str().cmp(key.as_str()))
        {
            self.overrides.remove(pos);
            return Ok(true);
        }
        Ok(false)
    }

    /// Classifies `rel_path` without heap allocation, honoring overrides and binary sniffing.
    #[must_use]
    pub fn classify_path(&self, rel_path: &str, is_binary: bool) -> ResolvedFilePolicy {
        let file_name = rel_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(rel_path)
            .trim();
        let mut lower_buf = [0u8; MAX_EXTENSION_KEY_LEN];

        let base = if let Some(found) = self.lookup_key_slice(file_name, &mut lower_buf) {
            found
        } else if let Some(dot_idx) = file_name.rfind('.') {
            let suffix = &file_name[dot_idx..];
            if let Some(found) = self.lookup_key_slice(suffix, &mut lower_buf) {
                found
            } else {
                self.unknown_fallback()
            }
        } else {
            self.unknown_fallback()
        };

        if is_binary && base.kind != FileArtifactKind::InvalidOther && !base.has_explicit_override {
            return ResolvedFilePolicy {
                kind: FileArtifactKind::InvalidOther,
                matched_known: base.matched_known,
                has_explicit_override: false,
                allow_in_agent_projection: true,
                allow_commit_in_strict: false,
                enforce_ast_audit: false,
                enforce_density_guard: false,
                min_batch_turnover_exempt: true,
                projection_weight_bps: BASIS_POINTS_ONE,
                batch_add_weight_bps: 0,
                file_add_floor_tenths: 0,
                new_file_add_ceiling_tenths: 0,
                existing_add_ceiling_tenths: 0,
                refactor_add_ceiling_tenths: 0,
                file_del_ceiling_tenths: 0,
                max_file_bytes: 64 * 1024,
            };
        }

        base
    }

    fn lookup_key_slice(
        &self,
        candidate: &str,
        buf: &mut [u8; MAX_EXTENSION_KEY_LEN],
    ) -> Option<ResolvedFilePolicy> {
        let lower_key = lowercase_ascii_into(candidate, buf)?;
        if let Ok(pos) = self
            .overrides
            .binary_search_by(|entry| entry.extension.as_str().cmp(lower_key))
        {
            return Some(self.overrides[pos].to_resolved(true, true));
        }
        for rule in SPECIAL_FILENAME_RULES {
            if rule.key == lower_key {
                return Some(rule.policy);
            }
        }
        for rule in DEFAULT_EXT_RULES {
            if rule.key == lower_key {
                return Some(rule.policy);
            }
        }
        None
    }

    fn unknown_fallback(&self) -> ResolvedFilePolicy {
        ResolvedFilePolicy {
            kind: FileArtifactKind::InvalidOther,
            matched_known: false,
            has_explicit_override: false,
            allow_in_agent_projection: true,
            allow_commit_in_strict: !self.strict_reject_unknown_extensions,
            enforce_ast_audit: false,
            enforce_density_guard: false,
            min_batch_turnover_exempt: true,
            projection_weight_bps: BASIS_POINTS_ONE,
            batch_add_weight_bps: 0,
            file_add_floor_tenths: 0,
            new_file_add_ceiling_tenths: 0,
            existing_add_ceiling_tenths: 0,
            refactor_add_ceiling_tenths: 0,
            file_del_ceiling_tenths: 0,
            max_file_bytes: 64 * 1024,
        }
    }
}

/// Normalizes an extension or exact special filename key to ASCII lowercase (`".rs"` or `"cargo.lock"`).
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
    if trimmed.contains(['/', '\\', ':', '*', '?', '\0'])
        || trimmed.bytes().any(|b| b.is_ascii_whitespace())
    {
        return Err(FractalError::PolicyViolation(format!(
            "extension key '{trimmed}' contains invalid path or whitespace characters"
        )));
    }
    let lower = trimmed.to_ascii_lowercase();
    let is_special_exact = matches!(
        lower.as_str(),
        "cargo.lock"
            | "package-lock.json"
            | "makefile"
            | "dockerfile"
            | "cmakelists.txt"
            | "justfile"
    );
    let normalized = if lower.starts_with('.') || is_special_exact {
        lower
    } else {
        format!(".{lower}")
    };
    if normalized.len() > MAX_EXTENSION_KEY_LEN || normalized == "." {
        return Err(FractalError::PolicyViolation(format!(
            "normalized extension key '{normalized}' must be 2..={MAX_EXTENSION_KEY_LEN} bytes"
        )));
    }
    Ok(normalized)
}

fn lowercase_ascii_into<'a>(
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
