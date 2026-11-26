//! Module: fg-core::models::file_taxonomy::rules — Template & Effective Rule Overlay Builders
//! File Path: crates/fg-core/src/models/file_taxonomy/rules.rs
//! Architecture Role: Provides `FileTaxonomyPolicy::template_rule` and `effective_rules` without
//!   crowding the compile-time extension catalog.

use crate::error::FractalResult;

use super::catalog::{
    controlled_asset_rule, doc_rule, source_rule, StaticRule, COMPOUND_EXT_RULES,
    DEFAULT_EXT_RULES, PREFIX_FILENAME_RULES, SPECIAL_FILENAME_RULES,
};
use super::normalize::normalize_extension_key;
use super::{AnalyzerDialect, ExtensionRule, FileArtifactKind, FileTaxonomyPolicy};

impl FileTaxonomyPolicy {
    /// Builds a default rule template for `kind` anchored to `raw_extension`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `raw_extension` is malformed.
    pub fn template_rule(
        raw_extension: &str,
        kind: FileArtifactKind,
    ) -> FractalResult<ExtensionRule> {
        let key = normalize_extension_key(raw_extension)?;
        let base = match kind {
            FileArtifactKind::SourceCode => {
                source_rule("", true, AnalyzerDialect::GenericText).policy
            }
            FileArtifactKind::Documentation => doc_rule("", 600, 400).policy,
            FileArtifactKind::InvalidOther => controlled_asset_rule("", true, 64 * 1024).policy,
        };
        Ok(ExtensionRule {
            extension: key,
            kind,
            audit_treatment: base.audit_treatment,
            projection_treatment: base.projection_treatment,
            dialect: base.dialect,
            allow_in_agent_projection: base.allow_in_agent_projection,
            allow_commit_in_strict: base.allow_commit_in_strict,
            enforce_ast_audit: base.enforce_ast_audit,
            enforce_density_guard: base.enforce_density_guard,
            min_batch_turnover_exempt: base.min_batch_turnover_exempt,
            projection_weight_bps: base.projection_weight_bps,
            batch_add_weight_bps: base.batch_add_weight_bps,
            file_add_floor_tenths: base.file_add_floor_tenths,
            new_file_add_ceiling_tenths: base.new_file_add_ceiling_tenths,
            existing_add_ceiling_tenths: base.existing_add_ceiling_tenths,
            refactor_add_ceiling_tenths: base.refactor_add_ceiling_tenths,
            file_del_ceiling_tenths: base.file_del_ceiling_tenths,
            max_file_bytes: base.max_file_bytes,
        })
    }

    /// Returns the combined built-in rules overlaid with repository overrides.
    #[must_use]
    pub fn effective_rules(&self) -> Vec<ExtensionRule> {
        let total = SPECIAL_FILENAME_RULES.len()
            + PREFIX_FILENAME_RULES.len()
            + COMPOUND_EXT_RULES.len()
            + DEFAULT_EXT_RULES.len()
            + self.overrides.len();
        let mut combined: Vec<ExtensionRule> = Vec::with_capacity(total);
        for static_rule in SPECIAL_FILENAME_RULES
            .iter()
            .chain(PREFIX_FILENAME_RULES.iter())
            .chain(COMPOUND_EXT_RULES.iter())
            .chain(DEFAULT_EXT_RULES.iter())
        {
            combined.push(static_to_extension_rule(static_rule));
        }
        for custom in &self.overrides {
            if let Some(slot) = combined
                .iter_mut()
                .find(|entry| entry.extension == custom.extension)
            {
                *slot = custom.clone();
            } else {
                combined.push(custom.clone());
            }
        }
        combined.sort_by(|left, right| left.extension.cmp(&right.extension));
        combined
    }
}

fn static_to_extension_rule(static_rule: &StaticRule) -> ExtensionRule {
    let p = &static_rule.policy;
    ExtensionRule {
        extension: static_rule.key.to_owned(),
        kind: p.kind,
        audit_treatment: p.audit_treatment,
        projection_treatment: p.projection_treatment,
        dialect: p.dialect,
        allow_in_agent_projection: p.allow_in_agent_projection,
        allow_commit_in_strict: p.allow_commit_in_strict,
        enforce_ast_audit: p.enforce_ast_audit,
        enforce_density_guard: p.enforce_density_guard,
        min_batch_turnover_exempt: p.min_batch_turnover_exempt,
        projection_weight_bps: p.projection_weight_bps,
        batch_add_weight_bps: p.batch_add_weight_bps,
        file_add_floor_tenths: p.file_add_floor_tenths,
        new_file_add_ceiling_tenths: p.new_file_add_ceiling_tenths,
        existing_add_ceiling_tenths: p.existing_add_ceiling_tenths,
        refactor_add_ceiling_tenths: p.refactor_add_ceiling_tenths,
        file_del_ceiling_tenths: p.file_del_ceiling_tenths,
        max_file_bytes: p.max_file_bytes,
    }
}
