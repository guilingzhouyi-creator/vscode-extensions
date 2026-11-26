//! Module: fg-core::models::file_taxonomy::treatments — Orthogonal Audit & Projection Treatments
//! File Path: crates/fg-core/src/models/file_taxonomy/treatments.rs
//! Architecture Role: Separates how a file is audited (审查) from how it is projected into
//!   Agent worktrees (投影) and which AST/text dialect inspects it.

use crate::error::{FractalError, FractalResult};

/// Orthogonal audit processing channel (审查通道) resolved from file taxonomy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum AuditTreatment {
    /// Exempt from content auditing (only Layer 0 path-jail applies).
    Exempt = 0,
    /// Binary or opaque artifact: enforce byte ceiling only, never UTF-8/AST scan.
    BinaryBounded = 1,
    /// Text config/manifest/script: conflict markers + secret scanning + byte ceiling.
    SecretAndConflict = 2,
    /// General source or docs: conflict + secrets + ELOC differential bounds.
    TextEloc = 3,
    /// Full native AST / TKCV structural audit + ELOC + secrets + conflict markers.
    AstDeep = 4,
}

impl AuditTreatment {
    /// Compact binary wire discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Bitmask value (`1 << discriminant`) for hook target filtering.
    #[must_use]
    pub const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    /// Decodes wire discriminant fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `value > 4`.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::Exempt),
            1 => Ok(Self::BinaryBounded),
            2 => Ok(Self::SecretAndConflict),
            3 => Ok(Self::TextEloc),
            4 => Ok(Self::AstDeep),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid audit treatment byte '{other}' in file taxonomy"
            ))),
        }
    }

    /// Canonical CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exempt => "exempt",
            Self::BinaryBounded => "binary",
            Self::SecretAndConflict => "secret",
            Self::TextEloc => "eloc",
            Self::AstDeep => "ast",
        }
    }

    /// Parses a CLI audit treatment label.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "exempt" | "none" | "skip" => Some(Self::Exempt),
            "binary" | "binary-bounded" | "bin" => Some(Self::BinaryBounded),
            "secret" | "secret-and-conflict" | "config" => Some(Self::SecretAndConflict),
            "eloc" | "text-eloc" | "text" => Some(Self::TextEloc),
            "ast" | "ast-deep" | "deep" => Some(Self::AstDeep),
            _ => None,
        }
    }
}

/// Orthogonal worktree projection channel (投影通道) resolved from file taxonomy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum ProjectionTreatment {
    /// Excluded from Agent worktree projection entirely (e.g., build garbage `.tmp`/`.exe`).
    Excluded = 0,
    /// Accessible only via virtual overlay / ODB view; never materialized physically on disk.
    VirtualOnly = 1,
    /// Materialized read-only/shared without consuming Agent writable file quota.
    SharedReadOnly = 2,
    /// Materialized writable within Agent scope and counted toward weighted writable quota.
    Writable = 3,
}

impl ProjectionTreatment {
    /// Compact binary wire discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Bitmask value (`1 << discriminant`) for hook target filtering.
    #[must_use]
    pub const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    /// Decodes wire discriminant fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `value > 3`.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::Excluded),
            1 => Ok(Self::VirtualOnly),
            2 => Ok(Self::SharedReadOnly),
            3 => Ok(Self::Writable),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid projection treatment byte '{other}' in file taxonomy"
            ))),
        }
    }

    /// Canonical CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Excluded => "excluded",
            Self::VirtualOnly => "virtual",
            Self::SharedReadOnly => "shared-ro",
            Self::Writable => "writable",
        }
    }

    /// Parses a CLI projection treatment label.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "excluded" | "exclude" | "forbid" | "none" => Some(Self::Excluded),
            "virtual" | "virtual-only" | "vfs" => Some(Self::VirtualOnly),
            "shared-ro" | "shared" | "readonly" | "ro" => Some(Self::SharedReadOnly),
            "writable" | "write" | "rw" => Some(Self::Writable),
            _ => None,
        }
    }
}

/// Language or structured-content analyzer dialect routed by file taxonomy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum AnalyzerDialect {
    /// No language-specific analyzer.
    #[default]
    None = 0,
    /// Rust (`syn` / TKCV AST).
    Rust = 1,
    /// TypeScript / TSX (`oxc` AST).
    TypeScript = 2,
    /// Python structural expert.
    Python = 3,
    /// GDScript structural expert.
    GdScript = 4,
    /// POSIX Shell taint/structural expert.
    Shell = 5,
    /// PowerShell taint/structural expert.
    PowerShell = 6,
    /// Go structural expert.
    Go = 7,
    /// Generic UTF-8 source or documentation text.
    GenericText = 8,
    /// Declarative configuration / secret-bearing manifest.
    ConfigManifest = 9,
}

impl AnalyzerDialect {
    /// Compact binary wire discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes wire discriminant fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `value > 9`.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Rust),
            2 => Ok(Self::TypeScript),
            3 => Ok(Self::Python),
            4 => Ok(Self::GdScript),
            5 => Ok(Self::Shell),
            6 => Ok(Self::PowerShell),
            7 => Ok(Self::Go),
            8 => Ok(Self::GenericText),
            9 => Ok(Self::ConfigManifest),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid analyzer dialect byte '{other}' in file taxonomy"
            ))),
        }
    }

    /// Canonical CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Rust => "rust",
            Self::TypeScript => "ts",
            Self::Python => "py",
            Self::GdScript => "gd",
            Self::Shell => "sh",
            Self::PowerShell => "ps1",
            Self::Go => "go",
            Self::GenericText => "text",
            Self::ConfigManifest => "config",
        }
    }

    /// Parses a CLI analyzer dialect name.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "rust" | "rs" => Some(Self::Rust),
            "ts" | "tsx" | "typescript" => Some(Self::TypeScript),
            "py" | "python" => Some(Self::Python),
            "gd" | "gdscript" => Some(Self::GdScript),
            "sh" | "bash" | "shell" => Some(Self::Shell),
            "ps1" | "pwsh" | "powershell" => Some(Self::PowerShell),
            "go" | "golang" => Some(Self::Go),
            "text" | "generic" | "generic-text" => Some(Self::GenericText),
            "config" | "manifest" | "config-manifest" => Some(Self::ConfigManifest),
            _ => None,
        }
    }
}
