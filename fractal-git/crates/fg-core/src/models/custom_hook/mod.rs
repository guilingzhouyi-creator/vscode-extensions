//! Module: fg-core::models::custom_hook — Kernel-Controlled Custom Hook Registry
//! File Path: crates/fg-core/src/models/custom_hook/mod.rs
//! Architecture Role: Defines authenticated `CustomHookSpec` entries and `CustomHookRegistry`
//!   sealed inside `.taxis-policy.txp` (TXPF v4) with strict runtime security validation.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-POL-001`: Zero-JSON encrypted binary vault governance
//! - `FGT-GAT-001`: Kernel-controlled hook execution security boundary

mod codec;
#[cfg(test)]
mod codec_tests;
mod phase;
#[cfg(test)]
mod tests;
mod validate;

pub use self::phase::{CustomHookFailureMode, HookPhase, HookTierFilter};
pub use self::validate::{is_forbidden_env_key, is_forbidden_shell_program};

use crate::constants::branch::is_valid_kebab_segment;
use crate::error::{FractalError, FractalResult};
use crate::models::file_taxonomy::normalize_extension_key;

use self::validate::validate_runtime;

/// Hard ceiling on registered custom hooks inside one policy vault.
pub const MAX_CUSTOM_HOOKS: usize = 32;
/// Minimum wall-clock timeout accepted for a custom hook in milliseconds.
pub const MIN_CUSTOM_HOOK_TIMEOUT_MS: u32 = 50;
/// Maximum wall-clock timeout accepted for a custom hook in milliseconds (30 seconds).
pub const MAX_CUSTOM_HOOK_TIMEOUT_MS: u32 = 30_000;
/// Default wall-clock timeout for a custom hook in milliseconds (5 seconds).
pub const DEFAULT_CUSTOM_HOOK_TIMEOUT_MS: u32 = 5_000;
/// Hard ceiling on captured stdout/stderr bytes from a custom hook (64 KiB).
pub const MAX_CUSTOM_HOOK_OUTPUT_BYTES: u32 = 64 * 1024;
/// Maximum argument count permitted in a `ConstrainedCommand` hook.
pub const MAX_CUSTOM_HOOK_ARGS: usize = 32;
/// Maximum forwarded environment variable names permitted per hook.
pub const MAX_CUSTOM_HOOK_ENV_KEYS: usize = 16;
/// Valid bitmask ceiling for `target_audit_mask` (5 audit treatment bits).
pub const MAX_TARGET_AUDIT_MASK: u8 = 0x1F;
/// Valid bitmask ceiling for `target_projection_mask` (4 projection treatment bits).
pub const MAX_TARGET_PROJECTION_MASK: u8 = 0x0F;

/// Zero-subprocess in-process declarative hook rule kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DeclarativeRuleKind {
    /// Rejects any touched path starting with `pattern`.
    ForbidPathPrefix = 0,
    /// Rejects any touched path ending with `pattern`.
    ForbidPathSuffix = 1,
    /// Rejects any UTF-8 staged blob containing `pattern`.
    ForbidContentSubstring = 2,
    /// Requires commit message to contain trailer key `pattern` (e.g., `"Signed-off-by:"`).
    RequireCommitTrailer = 3,
    /// Rejects any staged file whose byte size exceeds `limit`.
    MaxFileBytes = 4,
}

impl DeclarativeRuleKind {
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
            0 => Ok(Self::ForbidPathPrefix),
            1 => Ok(Self::ForbidPathSuffix),
            2 => Ok(Self::ForbidContentSubstring),
            3 => Ok(Self::RequireCommitTrailer),
            4 => Ok(Self::MaxFileBytes),
            other => Err(FractalError::PolicyViolation(format!(
                "invalid declarative rule kind byte '{other}'"
            ))),
        }
    }

    /// Canonical CLI name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ForbidPathPrefix => "forbid-path-prefix",
            Self::ForbidPathSuffix => "forbid-path-suffix",
            Self::ForbidContentSubstring => "forbid-content",
            Self::RequireCommitTrailer => "require-trailer",
            Self::MaxFileBytes => "max-file-bytes",
        }
    }

    /// Parses a CLI declarative rule kind.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "forbid-path-prefix" => Some(Self::ForbidPathPrefix),
            "forbid-path-suffix" => Some(Self::ForbidPathSuffix),
            "forbid-content" | "forbid-content-substring" => Some(Self::ForbidContentSubstring),
            "require-trailer" | "require-commit-trailer" => Some(Self::RequireCommitTrailer),
            "max-file-bytes" => Some(Self::MaxFileBytes),
            _ => None,
        }
    }
}

/// Strictly kernel-constrained execution runtime for one custom hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomHookRuntime {
    /// Zero-subprocess in-process declarative matcher.
    InProcessDeclarative {
        /// Rule kind evaluated directly inside `fg-gate`.
        kind: DeclarativeRuleKind,
        /// Literal prefix, suffix, content substring, or required trailer key.
        pattern: String,
        /// Numeric ceiling for rules such as `MaxFileBytes`.
        limit: u64,
    },
    /// Constrained direct subprocess (`Command::new(program).args(args)`, zero shell expansion).
    ConstrainedCommand {
        /// Executable name or repo-relative path (no shell metacharacters).
        program: String,
        /// Static argument vector passed verbatim without shell interpolation.
        args: Vec<String>,
        /// Optional repo-relative path whose SM3 digest is verified against `pinned_sm3`.
        pinned_path: Option<String>,
        /// Optional expected SM3 digest of target executable/script for tamper detection.
        pinned_sm3: Option<[u8; 32]>,
        /// Explicit allowlist of safe environment variable names forwarded to child.
        allowed_env_keys: Vec<String>,
    },
    /// Reserved variant for future Wasm component sandbox (currently fail-closed).
    WasmReserved,
}

/// One authenticated custom hook registration sealed inside `.taxis-policy.txp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomHookSpec {
    /// Stable lowercase ASCII kebab-case identifier (e.g., `"rust-fmt-check"`).
    pub id: String,
    /// Whether this hook is currently active.
    pub enabled: bool,
    /// Fine-grained kernel lifecycle phase where this hook executes.
    pub phase: HookPhase,
    /// Optional fractal tier filter (`Any` runs in both fractal and non-fractal repos).
    pub tier_filter: HookTierFilter,
    /// Bitmask of `AuditTreatment` values (`0` = match all audit treatments).
    pub target_audit_mask: u8,
    /// Bitmask of `ProjectionTreatment` values (`0` = match all projection treatments).
    pub target_projection_mask: u8,
    /// Optional normalized extension filters (empty = match all extensions).
    pub target_extensions: Vec<String>,
    /// Execution priority within Layer 2 (lower runs earlier; ties break by `id`).
    pub priority: u16,
    /// Hard wall-clock timeout in milliseconds (`50..=30_000`).
    pub timeout_ms: u32,
    /// Maximum stdout/stderr bytes captured (`1024..=65_536`).
    pub max_output_bytes: u32,
    /// Failure handling strategy.
    pub failure_mode: CustomHookFailureMode,
    /// Whether `--no-verify` may skip this hook.
    pub allow_no_verify_skip: bool,
    /// Strictly constrained runtime specification.
    pub runtime: CustomHookRuntime,
}

impl CustomHookSpec {
    /// Validates hook metadata, security boundaries, and runtime invariants.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on unsafe program, env key, or out-of-range caps.
    pub fn validate(&self) -> FractalResult<()> {
        if !is_valid_kebab_segment(&self.id) {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook id '{}' must be lowercase ASCII kebab-case",
                self.id
            )));
        }
        if self.target_audit_mask > MAX_TARGET_AUDIT_MASK {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook '{}' target_audit_mask (0x{:02X}) exceeds 0x{MAX_TARGET_AUDIT_MASK:02X}",
                self.id, self.target_audit_mask
            )));
        }
        if self.target_projection_mask > MAX_TARGET_PROJECTION_MASK {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook '{}' target_projection_mask (0x{:02X}) exceeds 0x{MAX_TARGET_PROJECTION_MASK:02X}",
                self.id, self.target_projection_mask
            )));
        }
        if self.timeout_ms < MIN_CUSTOM_HOOK_TIMEOUT_MS
            || self.timeout_ms > MAX_CUSTOM_HOOK_TIMEOUT_MS
        {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook '{}' timeout_ms ({}) out of range {MIN_CUSTOM_HOOK_TIMEOUT_MS}..={MAX_CUSTOM_HOOK_TIMEOUT_MS}",
                self.id, self.timeout_ms
            )));
        }
        if self.max_output_bytes < 1024 || self.max_output_bytes > MAX_CUSTOM_HOOK_OUTPUT_BYTES {
            return Err(FractalError::PolicyViolation(format!(
                "custom hook '{}' max_output_bytes ({}) out of range 1024..={MAX_CUSTOM_HOOK_OUTPUT_BYTES}",
                self.id, self.max_output_bytes
            )));
        }
        for ext in &self.target_extensions {
            validate_normalized_ext(&self.id, ext)?;
        }
        validate_runtime(&self.id, &self.runtime)
    }
}

fn validate_normalized_ext(hook_id: &str, ext: &str) -> FractalResult<()> {
    let norm = normalize_extension_key(ext)?;
    if norm != ext {
        return Err(FractalError::PolicyViolation(format!(
            "custom hook '{hook_id}' target extension '{ext}' must be normalized as '{norm}'"
        )));
    }
    Ok(())
}

/// Ordered registry of kernel-controlled custom hooks sealed in TXPF v4.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomHookRegistry {
    /// Registered hooks sorted deterministically by `(priority, id)`.
    pub hooks: Vec<CustomHookSpec>,
}

impl CustomHookRegistry {
    /// Inserts or replaces a custom hook by `id`, maintaining `(priority, id)` order.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::PolicyViolation`] on validation failure or count ceiling overflow.
    pub fn upsert(&mut self, spec: CustomHookSpec) -> FractalResult<()> {
        spec.validate()?;
        if let Some(existing) = self.hooks.iter_mut().find(|hook| hook.id == spec.id) {
            *existing = spec;
        } else {
            if self.hooks.len() >= MAX_CUSTOM_HOOKS {
                return Err(FractalError::PolicyViolation(format!(
                    "custom hook count reached ceiling {MAX_CUSTOM_HOOKS}"
                )));
            }
            self.hooks.push(spec);
        }
        self.hooks
            .sort_by(|left, right| (left.priority, &left.id).cmp(&(right.priority, &right.id)));
        Ok(())
    }

    /// Removes a custom hook by `id`, returning `true` when found.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.hooks.len();
        self.hooks.retain(|hook| hook.id != id);
        self.hooks.len() != before
    }

    /// Enables or disables a registered custom hook by `id`, returning `true` when found.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(entry) = self.hooks.iter_mut().find(|hook| hook.id == id) {
            entry.enabled = enabled;
            return true;
        }
        false
    }

    /// Finds a hook specification by identifier.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&CustomHookSpec> {
        self.hooks.iter().find(|entry| entry.id == id)
    }

    /// Returns enabled hooks matching `phase` in deterministic `(priority, id)` order.
    #[must_use]
    pub fn hooks_for_phase(&self, phase: HookPhase) -> Vec<&CustomHookSpec> {
        let mut matched = Vec::new();
        for hook in &self.hooks {
            if hook.enabled && hook.phase == phase {
                matched.push(hook);
            }
        }
        matched
    }
}
