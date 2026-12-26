//! Module: fg-core::models::file_taxonomy::matcher — Zero-Alloc Binary-Search Path Classifier
//! File Path: crates/fg-core/src/models/file_taxonomy/matcher.rs
//! Architecture Role: Classifies paths in O(log K) without heap allocation using 4-level
//!   resolution (exact -> prefix -> compound ext -> single ext) and supports arbitrary developer-
//!   registered extensions, compound suffixes, prefixes (`prefix:`), and exact filenames (`exact:`).

use crate::constants::policy::MAX_CUSTOM_EXTENSION_RULES;
use crate::error::{FractalError, FractalResult};
use crate::models::hygiene_profile::HygieneCapabilities;

use super::catalog::{
    StaticRule, COMPOUND_EXT_RULES, DEFAULT_EXT_RULES, PREFIX_FILENAME_RULES,
    SPECIAL_FILENAME_RULES,
};
use super::normalize::{
    apply_hygiene_modulation, lowercase_ascii_into, normalize_extension_key,
    starts_with_ignore_ascii_case,
};
use super::{
    AnalyzerDialect, AuditTreatment, CompiledTaxonomyIndex, ExtensionRule, FileArtifactKind,
    FileTaxonomyPolicy, ProjectionTreatment, ResolvedFilePolicy, BASIS_POINTS_ONE,
    MAX_EXTENSION_KEY_LEN,
};

impl FileTaxonomyPolicy {
    /// Builds an O(1) [`CompiledTaxonomyIndex`] for high-cardinality batch classification.
    #[must_use]
    pub fn compile_index(&self) -> CompiledTaxonomyIndex {
        CompiledTaxonomyIndex::compile(self)
    }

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

    /// Removes an override entry by extension/prefix/exact key, returning `true` when present.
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
        let file_name = extract_file_name(rel_path);
        let mut lower_buf = [0u8; MAX_EXTENSION_KEY_LEN];

        let base = 'classify: {
            if let Some(lower_name) = lowercase_ascii_into(file_name, &mut lower_buf) {
                if let Some(exact) = self.lookup_exact_key(lower_name) {
                    break 'classify exact;
                }
            }
            if let Some(prefixed) = self.lookup_prefix_match(file_name) {
                break 'classify prefixed;
            }
            if let Some(compound) = compound_suffix_of(file_name)
                .and_then(|s| lowercase_ascii_into(s, &mut lower_buf))
                .and_then(|k| self.lookup_ext_key(k, true))
            {
                break 'classify compound;
            }
            if let Some(single) = single_suffix_of(file_name)
                .and_then(|s| lowercase_ascii_into(s, &mut lower_buf))
                .and_then(|k| self.lookup_ext_key(k, false))
            {
                break 'classify single;
            }
            unknown_fallback_policy(self.strict_reject_unknown_extensions)
        };

        apply_binary_downgrade(base, is_binary)
    }

    /// Classifies `rel_path` and modulates un-overridden rules by the active [`HygieneCapabilities`].
    #[must_use]
    pub fn classify_for_hygiene(
        &self,
        rel_path: &str,
        is_binary: bool,
        hygiene: HygieneCapabilities,
    ) -> ResolvedFilePolicy {
        let base = self.classify_path(rel_path, is_binary);
        apply_hygiene_modulation(rel_path, base, is_binary, hygiene)
    }

    fn lookup_exact_key(&self, lower_name: &str) -> Option<ResolvedFilePolicy> {
        if let Some(found) = self.lookup_prefixed_override("exact:", lower_name) {
            return Some(found);
        }
        if let Ok(pos) = self
            .overrides
            .binary_search_by(|entry| entry.extension.as_str().cmp(lower_name))
        {
            return Some(self.overrides[pos].to_resolved(true, true));
        }
        binary_search_static(SPECIAL_FILENAME_RULES, lower_name)
    }

    fn lookup_prefix_match(&self, file_name: &str) -> Option<ResolvedFilePolicy> {
        let mut best_override: Option<(usize, ResolvedFilePolicy)> = None;
        for entry in &self.overrides {
            if let Some(stem) = entry.extension.strip_prefix("prefix:") {
                if starts_with_ignore_ascii_case(file_name, stem)
                    && best_override.is_none_or(|(prev_len, _)| stem.len() > prev_len)
                {
                    best_override = Some((stem.len(), entry.to_resolved(true, true)));
                }
            }
        }
        if let Some((_, resolved)) = best_override {
            return Some(resolved);
        }
        let mut best_builtin: Option<(usize, ResolvedFilePolicy)> = None;
        for rule in PREFIX_FILENAME_RULES {
            if let Some(stem) = rule.key.strip_prefix("prefix:") {
                if starts_with_ignore_ascii_case(file_name, stem)
                    && best_builtin.is_none_or(|(prev_len, _)| stem.len() > prev_len)
                {
                    best_builtin = Some((stem.len(), rule.policy));
                }
            }
        }
        best_builtin.map(|(_, resolved)| resolved)
    }

    fn lookup_ext_key(&self, lower_ext: &str, is_compound: bool) -> Option<ResolvedFilePolicy> {
        if let Ok(pos) = self
            .overrides
            .binary_search_by(|entry| entry.extension.as_str().cmp(lower_ext))
        {
            return Some(self.overrides[pos].to_resolved(true, true));
        }
        if is_compound {
            binary_search_static(COMPOUND_EXT_RULES, lower_ext)
        } else {
            binary_search_static(DEFAULT_EXT_RULES, lower_ext)
        }
    }

    fn lookup_prefixed_override(&self, tag: &str, key: &str) -> Option<ResolvedFilePolicy> {
        let mut buf = [0u8; MAX_EXTENSION_KEY_LEN];
        let total = tag.len().checked_add(key.len())?;
        if total > MAX_EXTENSION_KEY_LEN {
            return None;
        }
        buf[..tag.len()].copy_from_slice(tag.as_bytes());
        buf[tag.len()..total].copy_from_slice(key.as_bytes());
        let needle = std::str::from_utf8(&buf[..total]).ok()?;
        let pos = self
            .overrides
            .binary_search_by(|entry| entry.extension.as_str().cmp(needle))
            .ok()?;
        Some(self.overrides[pos].to_resolved(true, true))
    }
}

fn binary_search_static(table: &[StaticRule], needle: &str) -> Option<ResolvedFilePolicy> {
    table
        .binary_search_by(|entry| entry.key.cmp(needle))
        .ok()
        .map(|idx| table[idx].policy)
}

pub(super) fn extract_file_name(rel_path: &str) -> &str {
    rel_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(rel_path)
        .trim()
}

pub(super) fn single_suffix_of(file_name: &str) -> Option<&str> {
    let dot_idx = file_name.rfind('.')?;
    (dot_idx > 0 && dot_idx + 1 < file_name.len()).then_some(&file_name[dot_idx..])
}

pub(super) fn compound_suffix_of(file_name: &str) -> Option<&str> {
    let last_dot = file_name.rfind('.')?;
    if last_dot == 0 || last_dot + 1 >= file_name.len() {
        return None;
    }
    let prefix = &file_name[..last_dot];
    let prev_dot = prefix.rfind('.')?;
    (prev_dot > 0 && prev_dot + 1 < last_dot).then_some(&file_name[prev_dot..])
}

pub(super) fn unknown_fallback_policy(strict_reject_unknown: bool) -> ResolvedFilePolicy {
    ResolvedFilePolicy {
        kind: FileArtifactKind::InvalidOther,
        audit_treatment: AuditTreatment::BinaryBounded,
        projection_treatment: ProjectionTreatment::Writable,
        dialect: AnalyzerDialect::None,
        matched_known: false,
        has_explicit_override: false,
        allow_in_agent_projection: true,
        allow_commit_in_strict: !strict_reject_unknown,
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

pub(super) fn apply_binary_downgrade(
    base: ResolvedFilePolicy,
    is_binary: bool,
) -> ResolvedFilePolicy {
    if is_binary && base.kind != FileArtifactKind::InvalidOther && !base.has_explicit_override {
        return ResolvedFilePolicy {
            kind: FileArtifactKind::InvalidOther,
            audit_treatment: AuditTreatment::BinaryBounded,
            projection_treatment: ProjectionTreatment::Writable,
            dialect: AnalyzerDialect::None,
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
