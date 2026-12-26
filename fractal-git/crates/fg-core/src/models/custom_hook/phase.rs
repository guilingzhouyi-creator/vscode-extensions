//! Module: fg-core::models::custom_hook::phase — Fine-Grained Kernel Lifecycle Phases
//! File Path: crates/fg-core/src/models/custom_hook/phase.rs
//! Architecture Role: Declares 16 fine-grained lifecycle hook phases orthogonal to fractal
//!   promotion tiers (`HookTier`) plus optional tier filter and failure mode enums.

use crate::error::{FractalError, FractalResult};

/// Fine-grained kernel lifecycle phase orthogonal to fractal promotion tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum HookPhase {
    /// Before staging files into the native index (`add`/`stage`).
    PreStage = 0,
    /// After index staging completes (advisory telemetry only).
    PostStage = 1,
    /// Before materializing a commit tree/object (`commit`).
    PreCommit = 2,
    /// Commit message grammar and trailer validation (`commit`/`amend`).
    CommitMsg = 3,
    /// After durable commit persistence (advisory telemetry only).
    PostCommit = 4,
    /// Before materializing a scoped worktree projection (`worktree add/reslice`).
    PreWorktreeProject = 5,
    /// After worktree projection finishes (advisory telemetry only).
    PostWorktreeProject = 6,
    /// Before mutating the working tree via `checkout`/`switch`/`restore`.
    PreCheckout = 7,
    /// Before executing a three-way merge (`merge`).
    PreMerge = 8,
    /// When a conflict is detected before algebraic/manual resolution.
    OnConflict = 9,
    /// After merge commit creation completes (advisory telemetry only).
    PostMerge = 10,
    /// Before replaying commits via `rebase`/`cherry-pick`/`revert`.
    PreRebase = 11,
    /// Before updating, deleting, or force-moving any reference (`branch`/`update-ref`).
    PreRefUpdate = 12,
    /// Before promoting a VFS overlay or checkpoint into durable state.
    PreCheckpointPromote = 13,
    /// During cross-tier fractal promotion (`SubToCard`/`CardToCell`/`CellToTrunk`).
    PrePromotion = 14,
    /// Before cross-boundary exchange (`bundle create`/`push`/`unarchive`).
    PreExchange = 15,
}

impl HookPhase {
    /// All 16 lifecycle phases in canonical order.
    pub const ALL: [Self; 16] = [
        Self::PreStage,
        Self::PostStage,
        Self::PreCommit,
        Self::CommitMsg,
        Self::PostCommit,
        Self::PreWorktreeProject,
        Self::PostWorktreeProject,
        Self::PreCheckout,
        Self::PreMerge,
        Self::OnConflict,
        Self::PostMerge,
        Self::PreRebase,
        Self::PreRefUpdate,
        Self::PreCheckpointPromote,
        Self::PrePromotion,
        Self::PreExchange,
    ];

    /// Compact binary wire discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes a binary discriminant byte fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] when `value > 15`.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        Self::ALL.get(usize::from(value)).copied().ok_or_else(|| {
            FractalError::PolicyViolation(format!(
                "invalid hook phase byte '{value}' in policy payload"
            ))
        })
    }

    /// Canonical kebab-case CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PreStage => "pre-stage",
            Self::PostStage => "post-stage",
            Self::PreCommit => "pre-commit",
            Self::CommitMsg => "commit-msg",
            Self::PostCommit => "post-commit",
            Self::PreWorktreeProject => "pre-worktree-project",
            Self::PostWorktreeProject => "post-worktree-project",
            Self::PreCheckout => "pre-checkout",
            Self::PreMerge => "pre-merge",
            Self::OnConflict => "on-conflict",
            Self::PostMerge => "post-merge",
            Self::PreRebase => "pre-rebase",
            Self::PreRefUpdate => "pre-ref-update",
            Self::PreCheckpointPromote => "pre-checkpoint-promote",
            Self::PrePromotion => "pre-promotion",
            Self::PreExchange => "pre-exchange",
        }
    }

    /// Parses a CLI phase identifier.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase().replace('_', "-");
        Self::ALL
            .iter()
            .copied()
            .find(|phase| phase.as_str() == normalized)
    }

    /// True when a `Block` verdict in this phase halts the triggering operation.
    #[must_use]
    pub const fn is_blocking_phase(self) -> bool {
        !matches!(
            self,
            Self::PostStage | Self::PostCommit | Self::PostWorktreeProject | Self::PostMerge
        )
    }

    /// True when the kernel enforces an anti-mutation seal on `.taxis/repo.txc` around execution.
    #[must_use]
    pub const fn requires_anti_mutation_seal(self) -> bool {
        self.is_blocking_phase()
    }
}

/// Optional fractal tier filter scoping a custom hook to one promotion boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum HookTierFilter {
    /// Fires regardless of fractal promotion tier (works in non-fractal repos too).
    #[default]
    Any = 0,
    /// Fires only on `SubAgent -> Card` transitions.
    SubToCard = 1,
    /// Fires only on `Card -> Cell` transitions.
    CardToCell = 2,
    /// Fires only on `Cell -> Trunk` transitions.
    CellToTrunk = 3,
}

impl HookTierFilter {
    /// Compact binary discriminant byte.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes binary discriminant fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on unknown discriminant.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::Any),
            1 => Ok(Self::SubToCard),
            2 => Ok(Self::CardToCell),
            3 => Ok(Self::CellToTrunk),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid hook tier filter byte '{other}'"
            ))),
        }
    }

    /// Canonical lowercase CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::SubToCard => "sub-to-card",
            Self::CardToCell => "card-to-cell",
            Self::CellToTrunk => "cell-to-trunk",
        }
    }

    /// Parses a CLI tier filter (`any` | `sub-to-card` | `card-to-cell` | `cell-to-trunk`).
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "any" | "*" | "all" => Some(Self::Any),
            "sub-to-card" | "sub" | "l1" => Some(Self::SubToCard),
            "card-to-cell" | "card" | "l2" => Some(Self::CardToCell),
            "cell-to-trunk" | "trunk" | "l3" => Some(Self::CellToTrunk),
            _ => None,
        }
    }
}

/// Failure handling strategy for a custom hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CustomHookFailureMode {
    /// Halt triggering operation on Block, non-zero exit, timeout, or tamper.
    #[default]
    FailClosed = 0,
    /// Emit structured warning and telemetry without blocking operation.
    AdvisoryWarn = 1,
    /// Block triggering operation and tag offending slice for quarantine.
    QuarantineAndBlock = 2,
}

impl CustomHookFailureMode {
    /// Compact binary discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes binary discriminant fail-closed.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on unknown discriminant.
    pub fn from_u8(value: u8) -> FractalResult<Self> {
        match value {
            0 => Ok(Self::FailClosed),
            1 => Ok(Self::AdvisoryWarn),
            2 => Ok(Self::QuarantineAndBlock),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid custom hook failure mode byte '{other}'"
            ))),
        }
    }

    /// Canonical CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FailClosed => "fail-closed",
            Self::AdvisoryWarn => "advisory-warn",
            Self::QuarantineAndBlock => "quarantine-and-block",
        }
    }

    /// Parses CLI failure mode name.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fail-closed" | "block" => Some(Self::FailClosed),
            "advisory-warn" | "warn" | "advisory" => Some(Self::AdvisoryWarn),
            "quarantine-and-block" | "quarantine" => Some(Self::QuarantineAndBlock),
            _ => None,
        }
    }
}
