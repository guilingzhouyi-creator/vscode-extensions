//! Module: fg-core — Native Binary File Artifact Taxonomy & Dual-Track Audit/Projection Rules
//! File Path: crates/fg-core/src/models/file_taxonomy/mod.rs
//! Architecture Role: Pure-Rust compiled + binary-vault-configurable file extension classifier
//!   separating AuditTreatment (审查) and ProjectionTreatment (投影) with zero JSON config.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Differential bounds and admission governance
//! - `FGT-PRF-001`: Zero transient heap allocation in hot paths

mod catalog;
mod codec;
mod compiled_index;
mod matcher;
mod normalize;
mod rules;
mod treatments;
#[cfg(test)]
mod unit_tests;

use crate::error::{FractalError, FractalResult};

pub use self::compiled_index::CompiledTaxonomyIndex;
pub use self::normalize::normalize_extension_key;
pub use self::treatments::{AnalyzerDialect, AuditTreatment, ProjectionTreatment};

/// Maximum ASCII byte length of a normalized extension, compound extension, prefix, or exact filename key.
pub const MAX_EXTENSION_KEY_LEN: usize = 48;

/// Maximum basis-points multiplier permitted in taxonomy weights (`2.00x`).
pub const MAX_TAXONOMY_WEIGHT_BPS: u16 = 20_000;

/// Full 1.00x weight expressed in basis points.
pub const BASIS_POINTS_ONE: u16 = 10_000;

/// Top-level semantic classification of a repository file artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FileArtifactKind {
    /// Source code subject to 5D ELOC, density, and AST/structural verification.
    SourceCode = 0,
    /// Human documentation or declarative configuration manifest governed by line/byte limits.
    Documentation = 1,
    /// Build noise, disabled script dialect, lockfile, binary asset, or unrecognized extension.
    InvalidOther = 2,
}

impl FileArtifactKind {
    /// Returns the compact binary discriminant byte.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes a binary discriminant byte, rejecting unknown values fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `value` is outside `{0, 1, 2}`.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::SourceCode),
            1 => Ok(Self::Documentation),
            2 => Ok(Self::InvalidOther),
            other => Err(codec::err_invalid_kind_byte(other)),
        }
    }

    /// Canonical lowercase name for CLI diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SourceCode => "source",
            Self::Documentation => "doc",
            Self::InvalidOther => "invalid",
        }
    }

    /// Parses a CLI kind label (`source` | `doc` | `invalid`).
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "source" | "source_code" | "source-code" | "src" | "code" => Some(Self::SourceCode),
            "doc" | "docs" | "documentation" | "manifest" | "config" => Some(Self::Documentation),
            "invalid" | "invalid_other" | "invalid-other" | "other" | "binary" | "artifact" => {
                Some(Self::InvalidOther)
            }
            _ => None,
        }
    }
}

/// Binary-persistable per-extension, compound-extension, prefix, or exact-filename taxonomy rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionRule {
    /// Normalized key (`.rs`, `.d.ts`, `prefix:.env.`, `exact:my-file`, or special filename).
    pub extension: String,
    /// Semantic artifact class.
    pub kind: FileArtifactKind,
    /// Orthogonal audit processing channel (审查通道).
    pub audit_treatment: AuditTreatment,
    /// Orthogonal worktree projection channel (投影通道).
    pub projection_treatment: ProjectionTreatment,
    /// Language or manifest analyzer dialect.
    pub dialect: AnalyzerDialect,
    /// Whether this artifact may enter an Agent's writable projection scope.
    pub allow_in_agent_projection: bool,
    /// Whether this artifact may be committed under `Strict` enforcement.
    pub allow_commit_in_strict: bool,
    /// Whether source AST / TKCV deep structural verification applies.
    pub enforce_ast_audit: bool,
    /// Whether 5D substantive/TSPR code density checks apply.
    pub enforce_density_guard: bool,
    /// Whether batches containing solely these files are exempt from the ELOC turnover floor.
    pub min_batch_turnover_exempt: bool,
    /// Projection count weight in basis points (`10000 = 1.00x`).
    pub projection_weight_bps: u16,
    /// Batch addition weight in basis points (`10000 = 1.00x`).
    pub batch_add_weight_bps: u16,
    /// Minimum addition floor in tenths of units (`10 = 1.0`).
    pub file_add_floor_tenths: u32,
    /// New file addition ceiling in tenths of units (`2400 = 240.0`).
    pub new_file_add_ceiling_tenths: u32,
    /// Existing file addition ceiling in tenths of units (`1800 = 180.0`).
    pub existing_add_ceiling_tenths: u32,
    /// Refactor-witnessed file addition ceiling in tenths of units (`2600 = 260.0`).
    pub refactor_add_ceiling_tenths: u32,
    /// Single-file deletion ceiling in tenths of units (`1200 = 120.0`).
    pub file_del_ceiling_tenths: u32,
    /// Maximum per-file payload size in bytes (`0` means disallowed).
    pub max_file_bytes: u64,
}

impl ExtensionRule {
    /// Synchronizes convenience booleans from orthogonal `audit_treatment` and `projection_treatment`.
    pub fn sync_flags_from_treatments(&mut self) {
        self.allow_in_agent_projection =
            matches!(self.projection_treatment, ProjectionTreatment::Writable);
        self.enforce_ast_audit = matches!(self.audit_treatment, AuditTreatment::AstDeep);
    }

    /// Converts this rule into a zero-allocation copyable [`ResolvedFilePolicy`].
    #[must_use]
    pub const fn to_resolved(
        &self,
        matched_known: bool,
        has_explicit_override: bool,
    ) -> ResolvedFilePolicy {
        ResolvedFilePolicy {
            kind: self.kind,
            audit_treatment: self.audit_treatment,
            projection_treatment: self.projection_treatment,
            dialect: self.dialect,
            matched_known,
            has_explicit_override,
            allow_in_agent_projection: self.allow_in_agent_projection,
            allow_commit_in_strict: self.allow_commit_in_strict,
            enforce_ast_audit: self.enforce_ast_audit,
            enforce_density_guard: self.enforce_density_guard,
            min_batch_turnover_exempt: self.min_batch_turnover_exempt,
            projection_weight_bps: self.projection_weight_bps,
            batch_add_weight_bps: self.batch_add_weight_bps,
            file_add_floor_tenths: self.file_add_floor_tenths,
            new_file_add_ceiling_tenths: self.new_file_add_ceiling_tenths,
            existing_add_ceiling_tenths: self.existing_add_ceiling_tenths,
            refactor_add_ceiling_tenths: self.refactor_add_ceiling_tenths,
            file_del_ceiling_tenths: self.file_del_ceiling_tenths,
            max_file_bytes: self.max_file_bytes,
        }
    }

    /// Validates numeric invariants and key format for this rule.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on malformed key, inverted bounds, or weight overflow.
    pub fn validate(&self) -> FractalResult<()> {
        let normalized = normalize_extension_key(&self.extension)?;
        if normalized != self.extension {
            return Err(FractalError::PolicyViolation(format!(
                "extension key '{}' is not normalized (expected '{normalized}')",
                self.extension
            )));
        }
        if self.projection_weight_bps > MAX_TAXONOMY_WEIGHT_BPS {
            return Err(FractalError::PolicyViolation(format!(
                "projection_weight_bps {} exceeds ceiling {MAX_TAXONOMY_WEIGHT_BPS}",
                self.projection_weight_bps
            )));
        }
        if self.batch_add_weight_bps > MAX_TAXONOMY_WEIGHT_BPS {
            return Err(FractalError::PolicyViolation(format!(
                "batch_add_weight_bps {} exceeds ceiling {MAX_TAXONOMY_WEIGHT_BPS}",
                self.batch_add_weight_bps
            )));
        }
        if self.file_add_floor_tenths > self.existing_add_ceiling_tenths {
            return Err(FractalError::PolicyViolation(format!(
                "extension '{}': file_add_floor_tenths ({}) exceeds existing_add_ceiling_tenths ({})",
                self.extension, self.file_add_floor_tenths, self.existing_add_ceiling_tenths
            )));
        }
        if self.new_file_add_ceiling_tenths > 0
            && self.file_add_floor_tenths > self.new_file_add_ceiling_tenths
        {
            return Err(FractalError::PolicyViolation(format!(
                "extension '{}': file_add_floor_tenths ({}) exceeds new_file_add_ceiling_tenths ({})",
                self.extension, self.file_add_floor_tenths, self.new_file_add_ceiling_tenths
            )));
        }
        if self.existing_add_ceiling_tenths > self.refactor_add_ceiling_tenths
            || self.new_file_add_ceiling_tenths > self.refactor_add_ceiling_tenths
        {
            return Err(FractalError::PolicyViolation(format!(
                "extension '{}': refactor_add_ceiling_tenths ({}) must be >= new ({}) and existing ({}) ceilings",
                self.extension,
                self.refactor_add_ceiling_tenths,
                self.new_file_add_ceiling_tenths,
                self.existing_add_ceiling_tenths
            )));
        }
        Ok(())
    }
}

/// Zero-allocation resolved dual-track policy snapshot returned by [`FileTaxonomyPolicy::classify_path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedFilePolicy {
    /// Classified artifact category.
    pub kind: FileArtifactKind,
    /// Orthogonal audit processing channel (审查通道).
    pub audit_treatment: AuditTreatment,
    /// Orthogonal worktree projection channel (投影通道).
    pub projection_treatment: ProjectionTreatment,
    /// Language or manifest analyzer dialect.
    pub dialect: AnalyzerDialect,
    /// True when matched against overrides or built-in default rules.
    pub matched_known: bool,
    /// True when matched against an explicit vault override.
    pub has_explicit_override: bool,
    /// Permitted in Agent writable projection.
    pub allow_in_agent_projection: bool,
    /// Permitted in `Strict` commits.
    pub allow_commit_in_strict: bool,
    /// Requires AST / TKCV structural verification.
    pub enforce_ast_audit: bool,
    /// Requires 5D code density checks.
    pub enforce_density_guard: bool,
    /// Exempts pure batches of this kind from ELOC turnover floor.
    pub min_batch_turnover_exempt: bool,
    /// Projection count weight in basis points (`10000 = 1.00x`).
    pub projection_weight_bps: u16,
    /// Batch addition weight in basis points (`10000 = 1.00x`).
    pub batch_add_weight_bps: u16,
    /// Single-file addition floor in tenths of units.
    pub file_add_floor_tenths: u32,
    /// Single-file new-file ceiling in tenths of units.
    pub new_file_add_ceiling_tenths: u32,
    /// Single-file existing-file ceiling in tenths of units.
    pub existing_add_ceiling_tenths: u32,
    /// Single-file refactor ceiling in tenths of units.
    pub refactor_add_ceiling_tenths: u32,
    /// Single-file deletion ceiling in tenths of units.
    pub file_del_ceiling_tenths: u32,
    /// Per-file byte ceiling.
    pub max_file_bytes: u64,
}

impl ResolvedFilePolicy {
    /// Converts tenths-encoded unit count to floating-point units (`2400 -> 240.0`).
    #[must_use]
    pub fn tenths_to_f64(tenths: u32) -> f64 {
        f64::from(tenths) / 10.0
    }
}

/// Compiled defaults overlaid by binary vault custom extension rules (`TXPF` v4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTaxonomyPolicy {
    /// When true, unrecognized extensions without overrides fail closed in `Strict` commits.
    pub strict_reject_unknown_extensions: bool,
    /// Sorted list of custom extension, compound-extension, prefix, or exact-filename overrides.
    pub overrides: Vec<ExtensionRule>,
}

impl Default for FileTaxonomyPolicy {
    fn default() -> Self {
        Self {
            strict_reject_unknown_extensions: true,
            overrides: Vec::new(),
        }
    }
}
