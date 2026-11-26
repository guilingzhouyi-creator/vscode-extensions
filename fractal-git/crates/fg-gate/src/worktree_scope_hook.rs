//! Module: fg-gate — Mandatory Non-Bypassable Worktree Scope & Artifact Taxonomy Hook
//! File Path: crates/fg-gate/src/worktree_scope_hook.rs
//! Architecture Role: Structural pre-commit guard that remains unconditionally active even under
//!   `--no-verify`, blocking empty commits, out-of-scope mutations, and disallowed artifact classes.
//!
//! Domain Governance Rules: FGT-GAT-001, FGT-TOP-001, FGT-POL-001, FGT-PRF-001.

use fg_core::error::FractalResult;
use fg_core::models::{FileTaxonomyPolicy, ProjectionTier};
use fg_topology::ScopeProjection;

use crate::hook::{FractalHook, HookContext, HookTier, HookVerdict};

/// Pre-resolved active worktree scope and artifact metadata attached to [`WorktreeScopeHook`].
#[derive(Debug, Clone)]
pub struct WorktreeScopeInput {
    /// Active relative worktree path (empty string for repository trunk root).
    pub worktree_path: String,
    /// Active worktree projection tier.
    pub projection_tier: ProjectionTier,
    /// Active worktree scope projection (includes + excludes).
    pub scope: ScopeProjection,
    /// All normalized staged paths in this commit batch.
    pub staged_paths: Vec<String>,
    /// Optional `(path, byte_len, is_binary)` entries for Strict taxonomy + byte ceiling checks.
    pub staged_file_meta: Vec<(String, u64, bool)>,
    /// Repository file taxonomy policy from encrypted binary vault.
    pub taxonomy: FileTaxonomyPolicy,
    /// Whether Strict artifact exclusion applies (`true` under `Strict`/`Conventional`).
    pub is_strict: bool,
}

impl WorktreeScopeInput {
    /// Returns an empty trunk-scoped default input suitable for non-worktree invocations.
    #[must_use]
    pub fn trunk_empty() -> Self {
        Self {
            worktree_path: String::new(),
            projection_tier: ProjectionTier::SystemTrunk,
            scope: ScopeProjection::full(),
            staged_paths: Vec::new(),
            staged_file_meta: Vec::new(),
            taxonomy: FileTaxonomyPolicy::default(),
            is_strict: true,
        }
    }
}

/// Mandatory Level 1 structural guard blocking empty commits, scope escapes, and banned artifacts.
#[derive(Debug, Default)]
pub struct WorktreeScopeHook {
    input: Option<WorktreeScopeInput>,
}

impl WorktreeScopeHook {
    /// Creates an unbound scope hook (passes through unless staged context provides paths).
    #[must_use]
    pub const fn new() -> Self {
        Self { input: None }
    }

    /// Creates a mandatory scope hook configured with active worktree projection input.
    #[must_use]
    pub const fn with_input(input: WorktreeScopeInput) -> Self {
        Self { input: Some(input) }
    }

    fn evaluate_paths(
        &self,
        input: &WorktreeScopeInput,
        fallback_staged: &[String],
        caps: fg_core::models::HygieneCapabilities,
    ) -> HookVerdict {
        let paths = if input.staged_paths.is_empty() {
            fallback_staged
        } else {
            &input.staged_paths
        };

        if paths.is_empty() {
            return block_empty_commit(&input.worktree_path, input.projection_tier);
        }

        for path in paths {
            if let Err(jail_err) = fg_core::validate_repo_relative_path(path) {
                return block_unsafe_path(path, &jail_err);
            }
            if !input.scope.contains_path(path) {
                return block_out_of_scope(path, &input.worktree_path, input.projection_tier);
            }
        }

        if input.is_strict {
            for (path, file_bytes, is_binary) in &input.staged_file_meta {
                let policy = input.taxonomy.classify_for_hygiene(path, *is_binary, caps);
                if !policy.allow_commit_in_strict {
                    return block_disallowed_artifact(path, policy.kind.as_str(), *is_binary);
                }
                if policy.max_file_bytes > 0 && *file_bytes > policy.max_file_bytes {
                    return block_byte_overflow(path, *file_bytes, policy.max_file_bytes);
                }
            }
        }

        HookVerdict::Pass
    }
}

impl FractalHook for WorktreeScopeHook {
    fn id(&self) -> &'static str {
        "fgt-hook-worktree-scope"
    }

    fn tier(&self) -> HookTier {
        HookTier::SubToCard
    }

    fn is_layer0_invariant(&self) -> bool {
        true
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        let Some(ref input) = self.input else {
            return Ok(HookVerdict::Pass);
        };
        Ok(self.evaluate_paths(input, ctx.staged_files, ctx.effective_hygiene()))
    }
}

#[cold]
fn block_empty_commit(worktree_path: &str, tier: ProjectionTier) -> HookVerdict {
    HookVerdict::Block {
        reason: format!(
            "FGT-TOP-001: Empty commit rejected in worktree '{}' (tier '{}'); minimum 1 staged file required",
            if worktree_path.is_empty() {
                "<trunk>"
            } else {
                worktree_path
            },
            tier.as_str()
        ),
    }
}

#[cold]
fn block_unsafe_path(path: &str, err: &dyn std::fmt::Display) -> HookVerdict {
    HookVerdict::Block {
        reason: format!("FGT-GAT-001: Unsafe staged path '{path}': {err}"),
    }
}

#[cold]
fn block_out_of_scope(path: &str, worktree_path: &str, tier: ProjectionTier) -> HookVerdict {
    HookVerdict::Block {
        reason: format!(
            "FGT-TOP-001: Staged path '{path}' escapes active worktree '{}' scope projection (tier '{}') — cannot bypass even with '--no-verify'",
            if worktree_path.is_empty() {
                "<trunk>"
            } else {
                worktree_path
            },
            tier.as_str()
        ),
    }
}

#[cold]
fn block_disallowed_artifact(path: &str, kind: &str, is_binary: bool) -> HookVerdict {
    HookVerdict::Block {
        reason: format!(
            "FGT-POL-001: Staged artifact '{path}' (kind={kind}, binary={is_binary}) is forbidden by native file taxonomy under Strict governance"
        ),
    }
}

#[cold]
fn block_byte_overflow(path: &str, actual: u64, limit: u64) -> HookVerdict {
    HookVerdict::Block {
        reason: format!(
            "FGT-POL-001: Staged file '{path}' byte size ({actual} B) exceeds configured taxonomy ceiling ({limit} B)"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook::HookPipeline;
    use fg_core::models::{ActorIdentity, TaxisPolicy};

    fn test_ctx<'a>(
        actor: &'a ActorIdentity,
        policy: &'a TaxisPolicy,
        staged: &'a [String],
    ) -> HookContext<'a> {
        HookContext {
            phase: fg_core::models::HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "fractal/cell/core/card/a/sub/worker",
            target_ref: "fractal/cell/core/card/a/sub/worker",
            actor,
            policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: staged,
            commit_message: Some("feat(core): update lib"),
            work_root: None,
            staged_blobs: None,
        }
    }

    #[test]
    fn scope_hook_cannot_be_bypassed_by_no_verify() {
        let actor = ActorIdentity::unverified_human("worker", "worker@taxis.local");
        let policy = TaxisPolicy::strict_default();
        let staged = vec!["crates/fg-gate/src/lib.rs".to_owned()];

        let scope_input = WorktreeScopeInput {
            worktree_path: "wt-sub".to_owned(),
            projection_tier: ProjectionTier::SubAgent,
            scope: ScopeProjection::scoped(vec!["crates/fg-core".to_owned()]),
            staged_paths: staged.clone(),
            staged_file_meta: vec![("crates/fg-gate/src/lib.rs".to_owned(), 512, false)],
            taxonomy: FileTaxonomyPolicy::default(),
            is_strict: true,
        };

        let pipeline = HookPipeline::with_full_options(None, Some(scope_input), true);
        let ctx = test_ctx(&actor, &policy, &staged);
        let err = pipeline
            .assert_tier_approved(HookTier::SubToCard, &ctx)
            .expect_err("out-of-scope commit must be blocked even with --no-verify");
        assert!(err.to_string().contains("escapes active worktree"));
    }

    #[test]
    fn scope_hook_blocks_empty_commit_and_disallowed_artifacts() {
        let actor = ActorIdentity::unverified_human("worker", "worker@taxis.local");
        let policy = TaxisPolicy::strict_default();

        let empty_input = WorktreeScopeInput {
            worktree_path: "wt-sub".to_owned(),
            projection_tier: ProjectionTier::SubAgent,
            scope: ScopeProjection::scoped(vec!["crates/fg-core".to_owned()]),
            staged_paths: Vec::new(),
            staged_file_meta: Vec::new(),
            taxonomy: FileTaxonomyPolicy::default(),
            is_strict: true,
        };
        let hook_empty = WorktreeScopeHook::with_input(empty_input);
        let ctx_empty = test_ctx(&actor, &policy, &[]);
        assert!(hook_empty
            .evaluate(&ctx_empty)
            .expect("eval")
            .block_reason()
            .is_some());

        let staged_tmp = vec!["crates/fg-core/scratch.tmp".to_owned()];
        let tmp_input = WorktreeScopeInput {
            worktree_path: "wt-sub".to_owned(),
            projection_tier: ProjectionTier::SubAgent,
            scope: ScopeProjection::scoped(vec!["crates/fg-core".to_owned()]),
            staged_paths: staged_tmp.clone(),
            staged_file_meta: vec![("crates/fg-core/scratch.tmp".to_owned(), 64, false)],
            taxonomy: FileTaxonomyPolicy::default(),
            is_strict: true,
        };
        let hook_tmp = WorktreeScopeHook::with_input(tmp_input);
        let ctx_tmp = test_ctx(&actor, &policy, &staged_tmp);
        assert!(hook_tmp
            .evaluate(&ctx_tmp)
            .expect("eval")
            .block_reason()
            .is_some());
    }
}
