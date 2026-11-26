//! Module: fg-core::models::hygiene_profile — Project-Configurable Hygiene Strictness
//! File Path: crates/fg-core/src/models/hygiene_profile.rs
//! Architecture Role: Decouples code-hygiene enforcement strictness from branch/commit tiers so
//!   heterogeneous external projects can opt into Minimal, Relaxed, Standard, or Strict hygiene.
//! Dependencies & Triggers: Embedded inside TXPF v4 `SealedPolicyPayload`; consumed by `fg-gate`.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-POL-001`: Encrypted binary policy vault governance

use crate::error::{FractalError, FractalResult};
use crate::models::branch_policy::wire_decode::{read_u16, read_u8};
use crate::models::branch_policy::wire_encode::{write_u16, write_u8};

/// Named hygiene strictness profile decoupling code checks from commit/branch tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum HygieneProfile {
    /// Layer 0 kernel invariants only (path jail, worktree scope, vault integrity).
    Minimal = 0,
    /// Conflict markers, secret scanning, and byte ceiling; permits JS and unknown text files.
    Relaxed = 1,
    /// General production hygiene: conflict, secrets, ELOC, byte ceiling, and syntax AST.
    Standard = 2,
    /// Full Taxis self-hosting workspace strictness with all structural and density guards.
    #[default]
    Strict = 3,
}

impl HygieneProfile {
    /// Compact binary wire discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes a binary discriminant byte fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `value` is outside `0..=3`.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::Minimal),
            1 => Ok(Self::Relaxed),
            2 => Ok(Self::Standard),
            3 => Ok(Self::Strict),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid hygiene profile byte '{other}' in policy payload"
            ))),
        }
    }

    /// Canonical lowercase CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Relaxed => "relaxed",
            Self::Standard => "standard",
            Self::Strict => "strict",
        }
    }

    /// Parses a CLI profile name (`minimal` | `relaxed` | `standard` | `strict`).
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimal" | "min" | "native" | "none" => Some(Self::Minimal),
            "relaxed" | "relax" | "light" => Some(Self::Relaxed),
            "standard" | "std" | "default" | "general" => Some(Self::Standard),
            "strict" | "workspace" | "workspace-strict" => Some(Self::Strict),
            _ => None,
        }
    }

    /// Returns the baseline [`HygieneCapabilities`] bitset implied by this profile.
    #[must_use]
    pub const fn default_capabilities(self) -> HygieneCapabilities {
        match self {
            Self::Minimal => HygieneCapabilities::EMPTY,
            Self::Relaxed => HygieneCapabilities(
                HygieneCapabilities::CONFLICT_MARKERS | HygieneCapabilities::SECRET_SCAN,
            ),
            Self::Standard => HygieneCapabilities(
                HygieneCapabilities::CONFLICT_MARKERS
                    | HygieneCapabilities::SECRET_SCAN
                    | HygieneCapabilities::ELOC_BOUNDS
                    | HygieneCapabilities::AST_DEEP_AUDIT,
            ),
            Self::Strict => HygieneCapabilities(HygieneCapabilities::ALL_BITS),
        }
    }
}

/// Fine-grained 16-bit capability mask controlling individual kernel hygiene checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct HygieneCapabilities(pub u16);

impl HygieneCapabilities {
    /// Empty mask (only Layer 0 kernel invariants remain active).
    pub const EMPTY: Self = Self(0);
    /// Detect unresolved Git conflict markers in staged text slices.
    pub const CONFLICT_MARKERS: u16 = 1 << 0;
    /// Scan staged source/config slices for hardcoded secrets and credentials.
    pub const SECRET_SCAN: u16 = 1 << 1;
    /// Enforce differential ELOC / batch-size governance bounds.
    pub const ELOC_BOUNDS: u16 = 1 << 2;
    /// Enforce 5D substantive / TSPR code density checks.
    pub const DENSITY_GUARD: u16 = 1 << 3;
    /// Execute native AST / TKCV structural verification on AST-capable dialects.
    pub const AST_DEEP_AUDIT: u16 = 1 << 4;
    /// Enforce strict trampoline-wrapper detection (`HYG-WRAP-002`).
    pub const TRAMPOLINE_GUARD: u16 = 1 << 5;
    /// Enforce strict loop transient-allocation detection (`FGT-PRF-001`).
    pub const LOOP_ALLOC_GUARD: u16 = 1 << 6;
    /// Reject unknown unrecognized extensions under strict commits.
    pub const STRICT_UNKNOWN_EXT: u16 = 1 << 7;
    /// Reject un-overridden `.js/.jsx/.mjs/.cjs` files under strict commits.
    pub const STRICT_NO_JS: u16 = 1 << 8;
    /// Enforce empirical turnover admission floor on commits.
    pub const ADMISSION_FLOOR: u16 = 1 << 9;
    /// Bitmask of all currently defined capability bits.
    pub const ALL_BITS: u16 = (1 << 10) - 1;

    /// Returns raw bitmask representation.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Returns true when every bit in `flag` is set.
    #[must_use]
    pub const fn contains(self, flag: u16) -> bool {
        (self.0 & flag) == flag
    }

    /// True when conflict marker scanning is active.
    #[must_use]
    pub const fn conflict_markers(self) -> bool {
        self.contains(Self::CONFLICT_MARKERS)
    }

    /// True when secret scanning is active.
    #[must_use]
    pub const fn secret_scan(self) -> bool {
        self.contains(Self::SECRET_SCAN)
    }

    /// True when ELOC differential bounds are active.
    #[must_use]
    pub const fn eloc_bounds(self) -> bool {
        self.contains(Self::ELOC_BOUNDS)
    }

    /// True when 5D code density checks are active.
    #[must_use]
    pub const fn density_guard(self) -> bool {
        self.contains(Self::DENSITY_GUARD)
    }

    /// True when AST structural audit is active.
    #[must_use]
    pub const fn ast_deep_audit(self) -> bool {
        self.contains(Self::AST_DEEP_AUDIT)
    }

    /// True when trampoline wrapper detection is active.
    #[must_use]
    pub const fn trampoline_guard(self) -> bool {
        self.contains(Self::TRAMPOLINE_GUARD)
    }

    /// True when loop transient-allocation auditing is active.
    #[must_use]
    pub const fn loop_alloc_guard(self) -> bool {
        self.contains(Self::LOOP_ALLOC_GUARD)
    }

    /// True when unknown extensions without overrides are rejected in strict commits.
    #[must_use]
    pub const fn strict_unknown_ext(self) -> bool {
        self.contains(Self::STRICT_UNKNOWN_EXT)
    }

    /// True when un-overridden JS extensions are rejected in strict commits.
    #[must_use]
    pub const fn strict_no_js(self) -> bool {
        self.contains(Self::STRICT_NO_JS)
    }

    /// True when admission turnover floor applies.
    #[must_use]
    pub const fn admission_floor(self) -> bool {
        self.contains(Self::ADMISSION_FLOOR)
    }

    /// Resolves a CLI capability flag name to its single bitmask value.
    #[must_use]
    pub fn parse_flag_bit(name: &str) -> Option<u16> {
        match name.trim().to_ascii_lowercase().as_str() {
            "conflict" | "conflict-markers" | "conflicts" => Some(Self::CONFLICT_MARKERS),
            "secret" | "secrets" | "secret-scan" => Some(Self::SECRET_SCAN),
            "eloc" | "eloc-bounds" | "diff-bounds" => Some(Self::ELOC_BOUNDS),
            "density" | "density-guard" => Some(Self::DENSITY_GUARD),
            "ast" | "ast-deep" | "ast-audit" => Some(Self::AST_DEEP_AUDIT),
            "trampoline" | "trampoline-guard" => Some(Self::TRAMPOLINE_GUARD),
            "loop-alloc" | "loop-alloc-guard" => Some(Self::LOOP_ALLOC_GUARD),
            "strict-unknown-ext" | "unknown-ext" => Some(Self::STRICT_UNKNOWN_EXT),
            "strict-no-js" | "no-js" => Some(Self::STRICT_NO_JS),
            "admission-floor" | "admission" => Some(Self::ADMISSION_FLOOR),
            _ => None,
        }
    }

    /// Lists human-readable names of all active capability bits.
    #[must_use]
    pub fn active_names(self) -> Vec<&'static str> {
        const TABLE: &[(u16, &str)] = &[
            (HygieneCapabilities::CONFLICT_MARKERS, "conflict-markers"),
            (HygieneCapabilities::SECRET_SCAN, "secret-scan"),
            (HygieneCapabilities::ELOC_BOUNDS, "eloc-bounds"),
            (HygieneCapabilities::DENSITY_GUARD, "density-guard"),
            (HygieneCapabilities::AST_DEEP_AUDIT, "ast-deep"),
            (HygieneCapabilities::TRAMPOLINE_GUARD, "trampoline-guard"),
            (HygieneCapabilities::LOOP_ALLOC_GUARD, "loop-alloc-guard"),
            (
                HygieneCapabilities::STRICT_UNKNOWN_EXT,
                "strict-unknown-ext",
            ),
            (HygieneCapabilities::STRICT_NO_JS, "strict-no-js"),
            (HygieneCapabilities::ADMISSION_FLOOR, "admission-floor"),
        ];
        let mut names = Vec::with_capacity(TABLE.len());
        for &(bit, label) in TABLE {
            if self.contains(bit) {
                names.push(label);
            }
        }
        names
    }
}

/// Sealed hygiene configuration combining a named profile with optional capability overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HygienePolicy {
    /// Named baseline profile.
    pub profile: HygieneProfile,
    /// Additional capability bits explicitly enabled on top of `profile`.
    pub enable_mask: u16,
    /// Capability bits explicitly disabled relative to `profile`.
    pub disable_mask: u16,
}

impl HygienePolicy {
    /// Creates a policy anchored to `profile` with zero override masks.
    #[must_use]
    pub const fn from_profile(profile: HygieneProfile) -> Self {
        Self {
            profile,
            enable_mask: 0,
            disable_mask: 0,
        }
    }

    /// Computes effective capabilities `(profile | enable_mask) & !disable_mask`.
    #[must_use]
    pub const fn effective_capabilities(self) -> HygieneCapabilities {
        let base = self.profile.default_capabilities().0;
        let combined = (base | (self.enable_mask & HygieneCapabilities::ALL_BITS))
            & !(self.disable_mask & HygieneCapabilities::ALL_BITS);
        HygieneCapabilities(combined)
    }

    /// Validates that no undefined or conflicting capability bits are set.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on reserved or overlapping mask bits.
    pub fn validate(&self) -> FractalResult<()> {
        let reserved = !HygieneCapabilities::ALL_BITS;
        if (self.enable_mask & reserved) != 0 || (self.disable_mask & reserved) != 0 {
            return Err(FractalError::PolicyViolation(format!(
                "reserved hygiene capability bits set (enable=0x{:04X}, disable=0x{:04X})",
                self.enable_mask, self.disable_mask
            )));
        }
        let overlap = self.enable_mask & self.disable_mask;
        if overlap != 0 {
            return Err(FractalError::PolicyViolation(format!(
                "conflicting hygiene capability bits in both enable and disable masks (overlap=0x{overlap:04X})"
            )));
        }
        Ok(())
    }

    /// Encodes `HygienePolicy` into 5 little-endian binary bytes.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::validate`] errors.
    pub fn encode_binary(&self, out: &mut Vec<u8>) -> FractalResult<()> {
        self.validate()?;
        write_u8(out, self.profile.to_u8());
        write_u16(out, self.enable_mask);
        write_u16(out, self.disable_mask);
        Ok(())
    }

    /// Decodes `HygienePolicy` from `payload` at `cursor`.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on truncation, invalid profile, or reserved bits.
    pub fn decode_binary(payload: &[u8], cursor: &mut usize) -> FractalResult<Self> {
        let profile = HygieneProfile::from_u8(read_u8(payload, cursor, "hygiene_profile")?)?;
        let enable_mask = read_u16(payload, cursor, "hygiene_enable_mask")?;
        let disable_mask = read_u16(payload, cursor, "hygiene_disable_mask")?;
        let policy = Self {
            profile,
            enable_mask,
            disable_mask,
        };
        policy.validate()?;
        Ok(policy)
    }
}

#[cfg(test)]
#[path = "hygiene_profile_tests.rs"]
mod tests;
