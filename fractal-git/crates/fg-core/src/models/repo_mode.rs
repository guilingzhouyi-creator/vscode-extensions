//! Module: fg-core — Immutable Repository Mode Specification
//! File Path: crates/fg-core/src/models/repo_mode.rs
//! Architecture Role: Defines [`RepoMode`], the immutable repository capability mode committed once
//!   during `taxis init` (`Normal` Git-equivalent mode vs `Strict` full Taxis governance mode).
//! Dependencies & Triggers: Zero internal dependencies; embedded in `fg_native::MetaSection`.
//! Responsibilities: Represent valid repository modes, parse CLI flags/config spellings, and
//!   round-trip single-byte TAXC `META` discriminants fail-closed.
//! Exit Semantics & Design Rationale: Runtime switching is prohibited across the entire engine;
//!   separating `Normal` from `Strict` at init ensures Git-equivalent workflows pay zero governance
//!   ceremony while strict repositories remain fail-closed.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Immutable capability mode chosen when a Taxis repository is initialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoMode {
    /// Git-equivalent mode: standard Git workflow commands on `.taxis/repo.txc`, without strict
    /// 5-tier governance gates, policy vault ceremony, or strict-only Agent-OS features.
    Normal = 0,
    /// Full Taxis mode: enables the entire 5-tier topology, encrypted policy vault, Ring 0 audit,
    /// overlay VFS, checkpoints, blackboard, promotion, and quarantine stack.
    #[default]
    Strict = 1,
}

impl RepoMode {
    /// Returns the single-byte TAXC `META` discriminant.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Decodes a TAXC `META` discriminant byte, rejecting unknown values fail-closed.
    ///
    /// # Errors
    ///
    /// Returns the offending byte when `value` is neither `0` (`Normal`) nor `1` (`Strict`).
    pub const fn from_u8(value: u8) -> Result<Self, u8> {
        match value {
            0 => Ok(Self::Normal),
            1 => Ok(Self::Strict),
            other => Err(other),
        }
    }

    /// Returns the canonical lowercase CLI and JSON representation (`"normal"` or `"strict"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Strict => "strict",
        }
    }

    /// Parses human/CLI spellings case-insensitively (`normal|standard|git` or `strict|full|taxis`).
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "normal" | "standard" | "git" | "git-equivalent" => Some(Self::Normal),
            "strict" | "full" | "taxis" => Some(Self::Strict),
            _ => None,
        }
    }

    /// Returns `true` when this repository runs with full Taxis strict capabilities.
    #[must_use]
    pub const fn is_strict(self) -> bool {
        matches!(self, Self::Strict)
    }

    /// Returns `true` when this repository runs in Git-equivalent normal mode.
    #[must_use]
    pub const fn is_normal(self) -> bool {
        matches!(self, Self::Normal)
    }
}

impl fmt::Display for RepoMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::RepoMode;

    #[test]
    fn repo_mode_round_trips_discriminants_and_rejects_unknown() {
        for mode in [RepoMode::Normal, RepoMode::Strict] {
            assert_eq!(RepoMode::from_u8(mode.as_u8()), Ok(mode));
        }
        assert_eq!(RepoMode::from_u8(2), Err(2));
        assert_eq!(RepoMode::from_u8(255), Err(255));
    }

    #[test]
    fn repo_mode_parses_canonical_and_alias_names() {
        assert_eq!(RepoMode::parse_str("normal"), Some(RepoMode::Normal));
        assert_eq!(RepoMode::parse_str("Standard"), Some(RepoMode::Normal));
        assert_eq!(RepoMode::parse_str("git"), Some(RepoMode::Normal));
        assert_eq!(RepoMode::parse_str("strict"), Some(RepoMode::Strict));
        assert_eq!(RepoMode::parse_str("FULL"), Some(RepoMode::Strict));
        assert_eq!(RepoMode::parse_str("unknown"), None);
    }
}
