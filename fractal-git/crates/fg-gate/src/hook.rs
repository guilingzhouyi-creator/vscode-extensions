//! Module: fg-gate — Tiered Fractal Pre-Review Hook Pipeline
//! File Path: crates/fg-gate/src/hook.rs
//! Architecture Role: Implements recursive fractal hook interception across staging boundaries:
//!   - Level 1: SubAgent Worktree -> Card Worktree (Fast hygiene, AST slice, conflict markers)
//!   - Level 2: Card Worktree -> Cell Main (Topology ripple, contract boundaries, peer review)
//!   - Level 3: Cell Main -> System Trunk (Human physical UAC Nonce, composite quality score)
//!
//! Dependencies & Triggers: Invoked when advancing worktrees or staging promotion proposals.
//! Responsibilities: Hook registration, contextual dispatch, PASS/BLOCK/WARN evaluation.
//!
//! Exit Semantics & Design Rationale:
//!   - Any `Block` verdict halts materialization with typed `FractalError::GateRejection`.
//!   - `Warn` verdicts are reported without blocking progress, allowing soft telemetry.
//!   - Open trait `FractalHook` allows extensible custom user and agent hook injection.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Fractal Git domain gate guard

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{
    current_unix_seconds, ActorIdentity, AuditTreatment, CustomHookRegistry, EnforcementTier,
    FileTaxonomyPolicy, HookPhase, HygieneCapabilities, HygieneProfile, TaxisPolicy,
    AUTHORITY_REMEDIATION,
};

use crate::commit_guard::CommitMessageGuard;
use crate::conflict_guard::ConflictGuard;
use crate::diff_bounds::{
    AdmissionSample, CommitBatchTotals, DiffBoundsGovernor, DiffBoundsVerdict, SingleFile5dBounds,
};

/// Topological boundary tier at which a fractal hook intercepts staging transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookTier {
    /// Level 1: Ephemeral SubAgent Worktree -> Parent Card Worktree.
    SubToCard,
    /// Level 2: Private Card Worktree -> Cell Integration Main line.
    CardToCell,
    /// Level 3: Cell Integration Main -> Permanent System Trunk (Production SSOT).
    CellToTrunk,
}

impl HookTier {
    /// Returns the human-readable identifier for this tier.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::SubToCard => "Level 1 (SubAgent -> Card)",
            Self::CardToCell => "Level 2 (Card -> Cell Main)",
            Self::CellToTrunk => "Level 3 (Cell Main -> System Trunk)",
        }
    }
}

/// Evaluation verdict emitted by an individual `FractalHook`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookVerdict {
    /// Hook satisfied; execution proceeds cleanly.
    Pass,
    /// Hard block; halts materialization and returns structured violation.
    Block { reason: String },
    /// Non-blocking warning reported to caller.
    Warn { message: String },
    /// Hook does not apply to the current context.
    Skip { reason: String },
}

impl HookVerdict {
    /// Returns true if this verdict allows materialization to proceed.
    pub const fn is_passing(&self) -> bool {
        matches!(self, Self::Pass | Self::Warn { .. } | Self::Skip { .. })
    }

    /// Returns the blocking reason if this verdict is a Block.
    pub fn block_reason(&self) -> Option<&str> {
        match self {
            Self::Block { reason } => Some(reason),
            _ => None,
        }
    }
}

/// Structured context passed to a `FractalHook` during evaluation.
#[derive(Debug, Clone)]
pub struct HookContext<'a> {
    /// Fine-grained kernel lifecycle phase being evaluated.
    pub phase: HookPhase,
    /// Optional fractal boundary tier (`SubToCard` default for non-promotion phases).
    pub tier: HookTier,
    /// Source reference name.
    pub source_ref: &'a str,
    /// Target reference name.
    pub target_ref: &'a str,
    /// Acting human or agent identity.
    pub actor: &'a ActorIdentity,
    /// Active commit/branch governance policy.
    pub policy: &'a TaxisPolicy,
    /// Optional explicit hygiene capability mask from vault (`None` derives from `policy`).
    pub hygiene: Option<HygieneCapabilities>,
    /// Optional vault file taxonomy policy (`None` falls back to compiled defaults).
    pub taxonomy: Option<&'a FileTaxonomyPolicy>,
    /// Optional authenticated custom hook registry from TXPF v4 vault.
    pub custom_hooks: Option<&'a CustomHookRegistry>,
    /// Normalized touched/staged file paths.
    pub staged_files: &'a [String],
    /// Optional commit message under inspection.
    pub commit_message: Option<&'a str>,
    /// Optional working tree root directory.
    pub work_root: Option<&'a Path>,
    /// Optional TOCTOU-safe staged blob map.
    pub staged_blobs: Option<&'a BTreeMap<String, Vec<u8>>>,
}

impl<'a> HookContext<'a> {
    /// Resolves effective hygiene capabilities, honoring explicit vault profile overrides first.
    #[must_use]
    pub fn effective_hygiene(&self) -> HygieneCapabilities {
        if let Some(explicit) = self.hygiene {
            return explicit;
        }
        match self.policy.enforcement_tier() {
            EnforcementTier::Native => HygieneProfile::Minimal.default_capabilities(),
            EnforcementTier::Conventional => HygieneProfile::Standard.default_capabilities(),
            EnforcementTier::Strict => HygieneProfile::Strict.default_capabilities(),
        }
    }
}

/// Extensible hook interface supporting custom multi-agent review injections.
pub trait FractalHook: Send + Sync {
    /// Unique machine identifier for this hook (e.g. "hygiene-marker-guard").
    fn id(&self) -> &'static str;
    /// Target tier this hook intercepts.
    fn tier(&self) -> HookTier;
    /// Fine-grained lifecycle phase this hook intercepts (defaults to `PreCommit`).
    fn phase(&self) -> HookPhase {
        HookPhase::PreCommit
    }
    /// Returns true when this hook belongs to non-bypassable Layer 0 kernel invariants.
    fn is_layer0_invariant(&self) -> bool {
        false
    }
    /// Evaluates the hook against the contextual transition request.
    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict>;
}

// -----------------------------------------------------------------------------
// Built-in Level 1 Hook: Hygiene & Conflict Marker Interceptor
// -----------------------------------------------------------------------------

/// Level 1 Hook: Detects unresolved conflict markers and empty files in staged set.
#[derive(Debug, Default)]
pub struct HygieneConflictHook;

impl HygieneConflictHook {
    /// Evaluates staged files against a specific worktree root for conflict markers and 0-byte payloads.
    pub fn evaluate_in_worktree(
        &self,
        work_root: &Path,
        ctx: &HookContext<'_>,
    ) -> FractalResult<HookVerdict> {
        let caps = ctx.effective_hygiene();
        let default_tax = FileTaxonomyPolicy::default();
        let taxonomy = ctx.taxonomy.unwrap_or(&default_tax);
        let canon_root = work_root.canonicalize().ok();
        for path in ctx.staged_files {
            let resolved = taxonomy.classify_for_hygiene(path, false, caps);
            let enforce_content = caps.conflict_markers()
                && !matches!(
                    resolved.audit_treatment,
                    AuditTreatment::Exempt | AuditTreatment::BinaryBounded
                );
            if let Some(reason) = inspect_staged_file_hygiene(
                (work_root, canon_root.as_deref()),
                path,
                enforce_content,
            )? {
                return Ok(HookVerdict::Block { reason });
            }
        }
        Ok(HookVerdict::Pass)
    }
}

/// Inspects a single staged file path and its on-disk content for hygiene or conflict violations.
fn inspect_staged_file_hygiene(
    roots: (&Path, Option<&Path>),
    path: &str,
    enforce_content: bool,
) -> FractalResult<Option<String>> {
    let (work_root, canon_root) = roots;
    if path.is_empty() {
        return Ok(Some(
            "FGT-GAT-001: Attempted to stage empty path entry".into(),
        ));
    }
    let joined = match fg_core::safe_join(work_root, path) {
        Ok(safe_path) => safe_path,
        Err(jail_err) => {
            return Ok(Some(format!(
                "FGT-GAT-001: Path jail violation for '{path}': {jail_err}"
            )));
        }
    };
    if !enforce_content {
        return Ok(None);
    }
    if !joined.is_file() {
        return Ok(None);
    }
    if let (Some(canon_root), Ok(canon_file)) = (canon_root, joined.canonicalize()) {
        if !canon_file.starts_with(canon_root) {
            return Ok(Some(format!(
                "FGT-GAT-001: Path '{path}' resolves outside worktree root"
            )));
        }
    }
    let bytes = std::fs::read(&joined)?;
    Ok(assert_conflict_clean_bytes(path, &bytes))
}

/// Validates a staged byte payload with `ConflictGuard` and returns any rejection reason.
fn assert_conflict_clean_bytes(path: &str, bytes: &[u8]) -> Option<String> {
    match ConflictGuard::assert_clean_content(path, bytes) {
        Ok(()) => None,
        Err(FractalError::GateRejection { violations, .. }) => Some(violations.join("; ")),
        Err(other) => Some(other.to_string()),
    }
}

/// Validates a staged path and optional in-memory blob payload without reading from worktree disk.
fn inspect_staged_blob_hygiene(
    path: &str,
    blobs: &std::collections::BTreeMap<String, Vec<u8>>,
    enforce_content: bool,
) -> Option<String> {
    if path.is_empty() {
        return Some("FGT-GAT-001: Attempted to stage empty path entry".into());
    }
    if let Err(jail_err) = fg_core::validate_repo_relative_path(path) {
        return Some(format!(
            "FGT-GAT-001: Path jail violation for '{path}': {jail_err}"
        ));
    }
    if !enforce_content {
        return None;
    }
    blobs
        .get(path)
        .and_then(|bytes| assert_conflict_clean_bytes(path, bytes))
}

impl FractalHook for HygieneConflictHook {
    fn id(&self) -> &'static str {
        "fgt-hook-hygiene-conflict"
    }

    fn tier(&self) -> HookTier {
        HookTier::SubToCard
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        let caps = ctx.effective_hygiene();
        if let Some(blobs) = ctx.staged_blobs {
            let default_tax = FileTaxonomyPolicy::default();
            let taxonomy = ctx.taxonomy.unwrap_or(&default_tax);
            for path in ctx.staged_files {
                let is_bin = blobs.get(path).is_some_and(|raw| {
                    fg_core::simd::contains_zero_byte_simd(&raw[..raw.len().min(8000)])
                });
                let resolved = taxonomy.classify_for_hygiene(path, is_bin, caps);
                let enforce_content = caps.conflict_markers()
                    && !matches!(
                        resolved.audit_treatment,
                        AuditTreatment::Exempt | AuditTreatment::BinaryBounded
                    );
                if let Some(reason) = inspect_staged_blob_hygiene(path, blobs, enforce_content) {
                    return Ok(HookVerdict::Block { reason });
                }
            }
            return Ok(HookVerdict::Pass);
        }
        self.evaluate_in_worktree(ctx.work_root.unwrap_or_else(|| Path::new(".")), ctx)
    }
}

// -----------------------------------------------------------------------------
// Built-in Level 1 & 2 Hook: Commit Message Governance
// -----------------------------------------------------------------------------

/// Intercepts commit materialization verifying conventional message invariants.
#[derive(Debug, Default)]
pub struct CommitGovernanceHook;

impl FractalHook for CommitGovernanceHook {
    fn id(&self) -> &'static str {
        "fgt-hook-commit-governance"
    }

    fn tier(&self) -> HookTier {
        HookTier::SubToCard
    }

    fn phase(&self) -> HookPhase {
        HookPhase::CommitMsg
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        if let Some(msg) = ctx.commit_message {
            match CommitMessageGuard::parse_and_verify(msg, ctx.policy, Some(ctx.staged_files)) {
                Ok(_) => Ok(HookVerdict::Pass),
                Err(FractalError::GateRejection { violations, .. }) => Ok(HookVerdict::Block {
                    reason: violations.join("; "),
                }),
                Err(err) => Ok(HookVerdict::Block {
                    reason: format!("Commit message guard failure: {err}"),
                }),
            }
        } else {
            Ok(HookVerdict::Pass)
        }
    }
}

// -----------------------------------------------------------------------------
// Built-in Level 3 Hook: Elevation Nonce & Human Authority Gate
// -----------------------------------------------------------------------------

/// Level 3 Hook: Strictly intercepts System Trunk promotions requiring human authority.
#[derive(Debug, Default)]
pub struct ElevationPromotionGateHook;

impl FractalHook for ElevationPromotionGateHook {
    fn id(&self) -> &'static str {
        "fgt-hook-elevation-promotion-gate"
    }

    fn tier(&self) -> HookTier {
        HookTier::CellToTrunk
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        if ctx.policy.human_controlled_trunks {
            if !ctx.actor.is_human() {
                return Ok(HookVerdict::Block {
                    reason: format!(
                        "Human Control Breach: System Trunk promotion strictly requires human supervisor authority; rejected actor '{}'",
                        ctx.actor.display_name()
                    ),
                });
            }

            let now_secs = current_unix_seconds();
            if let Err(error) = ctx
                .actor
                .verify_authority(ctx.policy.authority_secret.as_ref(), now_secs)
            {
                return Ok(HookVerdict::Block {
                    reason: format!("Human Control Breach: {error}; {AUTHORITY_REMEDIATION}"),
                });
            }
        }
        Ok(HookVerdict::Pass)
    }
}

// -----------------------------------------------------------------------------
// Built-in Level 1 Hook: Two-Tier Differential Bounds & Admission Governance
// -----------------------------------------------------------------------------

/// Optional differential bounds snapshot attached to [`DiffBoundsGovernanceHook`].
#[derive(Debug, Clone)]
pub struct DiffBoundsHookInput {
    /// Per-file `(path, bounds, has_del_witness)` entries to evaluate.
    pub staged_files: Vec<(String, SingleFile5dBounds, bool)>,
    /// Macro batch totals across the staged slice.
    pub batch_totals: CommitBatchTotals,
    /// Historical Jeffreys Beta(0.5, 0.5) admission samples.
    pub recent_samples: Vec<AdmissionSample>,
    /// Whether empirical turnover admission floor (`BLOCK_ADMISSION_TURNOVER_DEFICIT`) is enforced
    /// under `EnforcementTier::Strict`.
    pub enforce_admission_floor: bool,
    /// Optional pre-evaluated tiered verdict (used by CLI `gate_slice` + `DiffBoundsGovernor::evaluate_for_tier`).
    pub precomputed_verdict: Option<DiffBoundsVerdict>,
}

impl Default for DiffBoundsHookInput {
    fn default() -> Self {
        Self {
            staged_files: Vec::new(),
            batch_totals: CommitBatchTotals::default(),
            recent_samples: Vec::new(),
            enforce_admission_floor: true,
            precomputed_verdict: None,
        }
    }
}

/// Level 1 Hook: Enforces two-tier differential bounds and empirical turnover admission.
#[derive(Debug, Default)]
pub struct DiffBoundsGovernanceHook {
    input: Option<DiffBoundsHookInput>,
}

impl DiffBoundsGovernanceHook {
    /// Creates a differential bounds hook with no precomputed bounds snapshot attached.
    #[must_use]
    pub const fn new() -> Self {
        Self { input: None }
    }

    /// Creates a differential bounds hook configured to enforce `input` during evaluation.
    #[must_use]
    pub fn with_bounds_input(input: DiffBoundsHookInput) -> Self {
        Self { input: Some(input) }
    }

    /// Evaluates precomputed differential bounds directly through [`DiffBoundsGovernor`].
    #[must_use]
    pub fn evaluate_bounds(
        &self,
        staged_files: &[(&str, SingleFile5dBounds, bool)],
        batch_totals: &CommitBatchTotals,
        recent_samples: &[AdmissionSample],
    ) -> HookVerdict {
        self.evaluate_bounds_for_tier(
            staged_files,
            batch_totals,
            recent_samples,
            EnforcementTier::Strict,
            true,
        )
    }

    /// Evaluates precomputed differential bounds under a resolved [`EnforcementTier`].
    #[must_use]
    pub fn evaluate_bounds_for_tier(
        &self,
        staged_files: &[(&str, SingleFile5dBounds, bool)],
        batch_totals: &CommitBatchTotals,
        recent_samples: &[AdmissionSample],
        tier: EnforcementTier,
        enforce_admission_floor: bool,
    ) -> HookVerdict {
        if tier == EnforcementTier::Native {
            return HookVerdict::Pass;
        }
        let verdict =
            DiffBoundsGovernor::evaluate_with_witnesses(staged_files, batch_totals, recent_samples);
        let include_admission = tier == EnforcementTier::Strict && enforce_admission_floor;
        verdict_to_hook_verdict(&verdict, include_admission)
    }
}

/// Converts a [`DiffBoundsVerdict`] into a [`HookVerdict`].
fn verdict_to_hook_verdict(verdict: &DiffBoundsVerdict, include_admission: bool) -> HookVerdict {
    let admission_blocked = include_admission && verdict.admission_violation.is_some();
    if verdict.file_violations.is_empty() && verdict.batch_violation.is_none() && !admission_blocked
    {
        return HookVerdict::Pass;
    }
    let mut reason = String::from("FGT-GAT-001: ");
    let mut first = true;
    for single in &verdict.file_violations {
        if !first {
            reason.push_str("; ");
        }
        first = false;
        let _ = write!(
            reason,
            "[{}] {} ({})",
            single.rule_id, single.message, single.file_path
        );
    }
    if let Some(ref batch) = verdict.batch_violation {
        if !first {
            reason.push_str("; ");
        }
        first = false;
        let _ = write!(reason, "[{}] {}", batch.rule_id, batch.message);
    }
    if include_admission {
        if let Some(ref admission) = verdict.admission_violation {
            if !first {
                reason.push_str("; ");
            }
            let _ = write!(reason, "[{}] {}", admission.rule_id, admission.message);
        }
    }
    HookVerdict::Block { reason }
}

impl FractalHook for DiffBoundsGovernanceHook {
    fn id(&self) -> &'static str {
        "fgt-hook-diff-bounds"
    }

    fn tier(&self) -> HookTier {
        HookTier::SubToCard
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        let tier = ctx.policy.enforcement_tier();
        let caps = ctx.effective_hygiene();
        if tier == EnforcementTier::Native || !caps.eloc_bounds() {
            return Ok(HookVerdict::Pass);
        }
        let Some(ref bounds_input) = self.input else {
            return Ok(HookVerdict::Pass);
        };
        if bounds_input.staged_files.is_empty() && ctx.staged_files.is_empty() {
            return Ok(HookVerdict::Pass);
        }
        for (path, _, _) in &bounds_input.staged_files {
            if let Err(jail_err) = fg_core::validate_repo_relative_path(path) {
                return Ok(format_path_jail_block(path, &jail_err));
            }
        }
        if let Some(ref precomputed) = bounds_input.precomputed_verdict {
            let include_admission = tier == EnforcementTier::Strict
                && caps.admission_floor()
                && bounds_input.enforce_admission_floor;
            return Ok(verdict_to_hook_verdict(precomputed, include_admission));
        }
        let mut borrowed = Vec::with_capacity(bounds_input.staged_files.len());
        for (path, bounds, has_witness) in &bounds_input.staged_files {
            borrowed.push((path.as_str(), *bounds, *has_witness));
        }
        Ok(self.evaluate_bounds_for_tier(
            &borrowed,
            &bounds_input.batch_totals,
            &bounds_input.recent_samples,
            tier,
            bounds_input.enforce_admission_floor && caps.admission_floor(),
        ))
    }
}

/// Formats a path-jail rejection outside loop bodies to satisfy FGT-PRF-001.
fn format_path_jail_block(path: &str, jail_err: &FractalError) -> HookVerdict {
    HookVerdict::Block {
        reason: format!("FGT-GAT-001: Path jail violation for '{path}': {jail_err}"),
    }
}

// -----------------------------------------------------------------------------
// Built-in Hook: Topological Fractal Hierarchy Governance (FGT-TOP-001)
// -----------------------------------------------------------------------------

/// Intercepts promotions and merges to ensure strict adherence to the 4-tier fractal hierarchy.
#[derive(Debug, Clone, Copy)]
pub struct TopologyFractalHook {
    tier: HookTier,
}

impl TopologyFractalHook {
    /// Creates a built-in fractal topology governance hook targeting `tier`.
    pub const fn new(tier: HookTier) -> Self {
        Self { tier }
    }
}

impl FractalHook for TopologyFractalHook {
    fn id(&self) -> &'static str {
        "fgt-hook-topology-hierarchy"
    }

    fn tier(&self) -> HookTier {
        self.tier
    }

    fn evaluate(&self, ctx: &HookContext<'_>) -> FractalResult<HookVerdict> {
        let src_ref_opt = fg_topology::refs::FractalRef::parse(ctx.source_ref);
        let dst_ref_opt = fg_topology::refs::FractalRef::parse(ctx.target_ref);

        if let (Some(src), Some(dst)) = (src_ref_opt, dst_ref_opt) {
            if src == dst {
                return Ok(HookVerdict::Pass);
            }
            if ctx.commit_message.is_some()
                && matches!(
                    (&src, &dst),
                    (
                        fg_topology::refs::FractalRef::SystemTrunk { .. }
                            | fg_topology::refs::FractalRef::Trunk,
                        fg_topology::refs::FractalRef::CellMain { cell_id }
                    ) if cell_id == fg_core::constants::policy::DEFAULT_CELL_ID
                        || cell_id == "governance"
                )
            {
                return Ok(HookVerdict::Pass);
            }
            match fg_topology::verifier::TopologyVerifier::assert_legal_merge(&src, &dst) {
                Ok(()) => Ok(HookVerdict::Pass),
                Err(err) => Ok(HookVerdict::Block {
                    reason: format!("FGT-TOP-001: Topological promotion breach: {err}"),
                }),
            }
        } else if ctx.policy.enforcement_tier() == EnforcementTier::Strict {
            if ctx.source_ref == ctx.target_ref
                && ctx.source_ref.starts_with("refs/heads/")
                && !ctx.source_ref.contains("..")
            {
                Ok(HookVerdict::Pass)
            } else {
                Ok(HookVerdict::Block {
                    reason: format!(
                        "FGT-TOP-001: Unparseable fractal ref under Strict enforcement (source='{}', target='{}')",
                        ctx.source_ref, ctx.target_ref
                    ),
                })
            }
        } else {
            Ok(HookVerdict::Pass)
        }
    }
}

// -----------------------------------------------------------------------------
// Composite Hook Pipeline Runner
// -----------------------------------------------------------------------------

/// Configurable, composite pipeline managing registered hooks across all tiers.
#[derive(Default)]
pub struct HookPipeline {
    hooks: Vec<Arc<dyn FractalHook>>,
}

impl HookPipeline {
    /// Creates an empty pipeline.
    pub fn new() -> Self {
        Self { hooks: Vec::new() }
    }

    /// Creates a pipeline populated with the default industrial gates.
    ///
    /// The built-in set covers SubToCard (hygiene and commit governance) and CellToTrunk
    /// (authority credential); the CardToCell tier stays reserved until a gate for it exists,
    /// so callers must not assume that every tier has a registered hook.
    pub fn with_defaults() -> Self {
        Self::with_options(None, false)
    }

    /// Creates a pipeline populated with the default industrial gates and a precomputed
    /// differential bounds snapshot.
    pub fn with_diff_bounds(input: DiffBoundsHookInput) -> Self {
        Self::with_options(Some(input), false)
    }

    /// Creates a pipeline with optional differential bounds and `--no-verify` bypass control.
    ///
    /// When `no_verify` is true, advisory preflight gates (`DiffBoundsGovernanceHook` and
    /// `AutoAuditHook`) are omitted while mandatory structural guards (`WorktreeScopeHook`,
    /// `HygieneConflictHook`, `CommitGovernanceHook`, `TopologyFractalHook`, and
    /// `ElevationPromotionGateHook`) stay active.
    pub fn with_options(diff_bounds: Option<DiffBoundsHookInput>, no_verify: bool) -> Self {
        Self::with_full_options(diff_bounds, None, no_verify)
    }

    /// Creates a pipeline with differential bounds, mandatory active worktree scope guard, and
    /// `--no-verify` bypass control.
    pub fn with_full_options(
        diff_bounds: Option<DiffBoundsHookInput>,
        worktree_scope: Option<crate::worktree_scope_hook::WorktreeScopeInput>,
        no_verify: bool,
    ) -> Self {
        let mut pipeline = Self::new();
        if let Some(scope_input) = worktree_scope {
            pipeline.register(Arc::new(
                crate::worktree_scope_hook::WorktreeScopeHook::with_input(scope_input),
            ));
        }
        pipeline.register(Arc::new(HygieneConflictHook));
        pipeline.register(Arc::new(CommitGovernanceHook));
        if !no_verify {
            let diff_bounds_hook = match diff_bounds {
                Some(input) => DiffBoundsGovernanceHook::with_bounds_input(input),
                None => DiffBoundsGovernanceHook::new(),
            };
            pipeline.register(Arc::new(diff_bounds_hook));
            pipeline.register(Arc::new(crate::auto_audit_hook::AutoAuditHook::new(
                HookTier::SubToCard,
            )));
        }
        pipeline.register(Arc::new(TopologyFractalHook::new(HookTier::SubToCard)));
        pipeline.register(Arc::new(TopologyFractalHook::new(HookTier::CardToCell)));
        pipeline.register(Arc::new(TopologyFractalHook::new(HookTier::CellToTrunk)));
        pipeline.register(Arc::new(ElevationPromotionGateHook));
        pipeline
    }

    /// Registers a new hook into the pipeline.
    pub fn register(&mut self, hook: Arc<dyn FractalHook>) {
        self.hooks.push(hook);
    }

    pub(crate) fn hooks_slice(&self) -> &[Arc<dyn FractalHook>] {
        &self.hooks
    }

    /// Evaluates all registered hooks applicable to `tier`, collecting individual verdicts.
    pub fn evaluate_tier(
        &self,
        tier: HookTier,
        ctx: &HookContext<'_>,
    ) -> FractalResult<Vec<(&'static str, HookVerdict)>> {
        let mut results = Vec::new();
        for hook in &self.hooks {
            if hook.tier() == tier {
                let verdict = hook.evaluate(ctx)?;
                results.push((hook.id(), verdict));
            }
        }
        Ok(results)
    }

    /// Asserts that all hooks for `tier` pass cleanly; returns `Err(FractalError::GateRejection)`
    /// on the first blocking failure.
    pub fn assert_tier_approved(&self, tier: HookTier, ctx: &HookContext<'_>) -> FractalResult<()> {
        let results = self.evaluate_tier(tier, ctx)?;
        let blocks: Vec<String> = results
            .into_iter()
            .filter_map(|(hook_id, verdict)| {
                verdict
                    .block_reason()
                    .map(|reason| format_hook_block(hook_id, reason))
            })
            .collect();

        if !blocks.is_empty() {
            return Err(FractalError::GateRejection {
                score: 0.0,
                violations: blocks,
            });
        }

        Ok(())
    }
}

/// Formats a single blocking hook verdict entry.
fn format_hook_block(hook_id: &str, reason: &str) -> String {
    format!("[{hook_id}] {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hygiene_conflict_hook_blocks_conflict_markers_and_empty_files() {
        let scratch = std::env::temp_dir().join(format!("fg_hook_hygiene_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();

        let empty_file = scratch.join("empty.rs");
        std::fs::write(&empty_file, b"").unwrap();

        let conflicted_file = scratch.join("conflict.rs");
        let conflict_payload = format!(
            "fn a() {{\n{} HEAD\nlet x = 1;\n=======\nlet x = 2;\n{} branch\n}}\n",
            "<<<<<<<", ">>>>>>>"
        );
        std::fs::write(&conflicted_file, conflict_payload.as_bytes()).unwrap();

        let clean_file = scratch.join("clean.rs");
        std::fs::write(&clean_file, b"pub fn clean() -> u32 { 1 }\n").unwrap();

        let actor = ActorIdentity::unverified_human("Tester", "tester@internal");
        let policy = TaxisPolicy::strict_default();
        let hook = HygieneConflictHook;

        let staged_empty = vec!["empty.rs".to_string()];
        let ctx_empty = HookContext {
            phase: HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
            target_ref: "refs/fractal/cell/c1/card/k1/main",
            actor: &actor,
            policy: &policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &staged_empty,
            commit_message: None,
            work_root: None,
            staged_blobs: None,
        };
        let verdict_empty = hook.evaluate_in_worktree(&scratch, &ctx_empty).unwrap();
        assert!(!verdict_empty.is_passing());
        assert!(verdict_empty.block_reason().unwrap().contains("Zero-byte"));

        let staged_conflict = vec!["conflict.rs".to_string()];
        let ctx_conflict = HookContext {
            staged_files: &staged_conflict,
            ..ctx_empty
        };
        let verdict_conflict = hook.evaluate_in_worktree(&scratch, &ctx_conflict).unwrap();
        assert!(!verdict_conflict.is_passing());
        assert!(verdict_conflict
            .block_reason()
            .unwrap()
            .contains("FGT-GAT-001"));

        let staged_clean = vec!["clean.rs".to_string()];
        let ctx_clean = HookContext {
            staged_files: &staged_clean,
            ..ctx_empty
        };
        let verdict_clean = hook.evaluate_in_worktree(&scratch, &ctx_clean).unwrap();
        assert_eq!(verdict_clean, HookVerdict::Pass);

        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn test_hygiene_conflict_hook_rejects_traversal_and_outside_root_paths() {
        let scratch =
            std::env::temp_dir().join(format!("fg_hook_traversal_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();

        let actor = ActorIdentity::unverified_human("Tester", "tester@internal");
        let policy = TaxisPolicy::strict_default();
        let hook = HygieneConflictHook;

        for bad_path in ["../escape.rs", "/etc/passwd", "a/../../secret.rs"] {
            let staged = vec![bad_path.to_string()];
            let ctx = HookContext {
                phase: HookPhase::PreCommit,
                tier: HookTier::SubToCard,
                source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
                target_ref: "refs/fractal/cell/c1/card/k1/main",
                actor: &actor,
                policy: &policy,
                hygiene: None,
                taxonomy: None,
                custom_hooks: None,
                staged_files: &staged,
                commit_message: None,
                work_root: None,
                staged_blobs: None,
            };
            let verdict = hook.evaluate_in_worktree(&scratch, &ctx).unwrap();
            assert!(!verdict.is_passing(), "must reject {bad_path}");
            assert!(verdict.block_reason().unwrap().contains("Path jail"));
        }

        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn test_topology_fractal_hook_fails_closed_on_unparseable_refs_in_strict() {
        let actor = ActorIdentity::unverified_human("Tester", "tester@internal");
        let strict_policy = TaxisPolicy::strict_default();
        let native_policy = TaxisPolicy::git_native();
        let hook = TopologyFractalHook::new(HookTier::SubToCard);

        let ctx_bad_fractal = HookContext {
            phase: HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/broken/path",
            target_ref: "refs/fractal/cell/c1/main",
            actor: &actor,
            policy: &strict_policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &[],
            commit_message: None,
            work_root: None,
            staged_blobs: None,
        };
        let verdict = hook.evaluate(&ctx_bad_fractal).unwrap();
        assert!(!verdict.is_passing());
        assert!(verdict.block_reason().unwrap().contains("FGT-TOP-001"));

        let ctx_native = HookContext {
            policy: &native_policy,
            ..ctx_bad_fractal
        };
        assert_eq!(hook.evaluate(&ctx_native).unwrap(), HookVerdict::Pass);
    }

    #[test]
    fn test_diff_bounds_governance_hook_enforces_bounds_when_provided() {
        let actor = ActorIdentity::unverified_human("Tester", "tester@internal");
        let strict_policy = TaxisPolicy::strict_default();
        let staged = vec!["src/existing.rs".to_string()];

        let overflow_hook = DiffBoundsGovernanceHook::with_bounds_input(DiffBoundsHookInput {
            staged_files: vec![(
                "src/existing.rs".to_string(),
                SingleFile5dBounds::new(false, 200, 0, 190.0, 0.0, 0.90, 0.90),
                false,
            )],
            batch_totals: CommitBatchTotals::new(200, 0, 190.0, 0.0, 190.0),
            recent_samples: Vec::new(),
            enforce_admission_floor: true,
            precomputed_verdict: None,
        });
        let ctx = HookContext {
            phase: HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
            target_ref: "refs/fractal/cell/c1/card/k1/main",
            actor: &actor,
            policy: &strict_policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &staged,
            commit_message: None,
            work_root: None,
            staged_blobs: None,
        };
        let blocked = overflow_hook.evaluate(&ctx).unwrap();
        assert!(!blocked.is_passing());
        assert!(blocked
            .block_reason()
            .unwrap()
            .contains("BLOCK_FILE_ADD_OVERFLOW"));

        let clean_hook = DiffBoundsGovernanceHook::with_bounds_input(DiffBoundsHookInput {
            staged_files: vec![(
                "src/existing.rs".to_string(),
                SingleFile5dBounds::new(false, 25, 5, 22.0, 4.0, 0.88, 0.90),
                false,
            )],
            batch_totals: CommitBatchTotals::new(25, 5, 22.0, 4.0, 25.2),
            recent_samples: Vec::new(),
            enforce_admission_floor: true,
            precomputed_verdict: None,
        });
        assert_eq!(clean_hook.evaluate(&ctx).unwrap(), HookVerdict::Pass);
    }

    #[test]
    fn test_diff_bounds_hook_tier_matrix_and_pipeline_constructor() {
        let actor = ActorIdentity::unverified_human("Tester", "tester@internal");
        let staged = vec!["src/small.rs".to_string()];

        // Small 1.0 ELOC commit (< 3.0 admission floor)
        let small_input = DiffBoundsHookInput {
            staged_files: vec![(
                "src/small.rs".to_string(),
                SingleFile5dBounds::new(false, 1, 0, 1.0, 0.0, 1.0, 1.0),
                false,
            )],
            batch_totals: CommitBatchTotals::new(1, 0, 1.0, 0.0, 1.0),
            recent_samples: Vec::new(),
            enforce_admission_floor: true,
            precomputed_verdict: None,
        };
        let hook = DiffBoundsGovernanceHook::with_bounds_input(small_input.clone());

        let native_policy = TaxisPolicy::git_native();
        let conventional_policy = TaxisPolicy::conventional_semantic();
        let strict_policy = TaxisPolicy::strict_default();

        let base_ctx = HookContext {
            phase: HookPhase::PreCommit,
            tier: HookTier::SubToCard,
            source_ref: "refs/fractal/cell/c1/card/k1/sub/s1",
            target_ref: "refs/fractal/cell/c1/card/k1/main",
            actor: &actor,
            policy: &native_policy,
            hygiene: None,
            taxonomy: None,
            custom_hooks: None,
            staged_files: &staged,
            commit_message: None,
            work_root: None,
            staged_blobs: None,
        };
        assert_eq!(hook.evaluate(&base_ctx).unwrap(), HookVerdict::Pass);

        let conv_ctx = HookContext {
            policy: &conventional_policy,
            ..base_ctx
        };
        assert_eq!(hook.evaluate(&conv_ctx).unwrap(), HookVerdict::Pass);

        let strict_ctx = HookContext {
            policy: &strict_policy,
            ..base_ctx
        };
        let strict_verdict = hook.evaluate(&strict_ctx).unwrap();
        assert!(!strict_verdict.is_passing());
        assert!(strict_verdict
            .block_reason()
            .unwrap()
            .contains("BLOCK_ADMISSION_TURNOVER_DEFICIT"));

        let relaxed_strict_hook =
            DiffBoundsGovernanceHook::with_bounds_input(DiffBoundsHookInput {
                enforce_admission_floor: false,
                ..small_input
            });
        assert_eq!(
            relaxed_strict_hook.evaluate(&strict_ctx).unwrap(),
            HookVerdict::Pass
        );

        // Conventional still rejects file overflow via HookPipeline::with_diff_bounds.
        let pipeline = HookPipeline::with_diff_bounds(DiffBoundsHookInput {
            staged_files: vec![(
                "src/small.rs".to_string(),
                SingleFile5dBounds::new(false, 200, 0, 190.0, 0.0, 0.90, 0.90),
                false,
            )],
            batch_totals: CommitBatchTotals::new(200, 0, 190.0, 0.0, 190.0),
            recent_samples: Vec::new(),
            enforce_admission_floor: false,
            precomputed_verdict: None,
        });
        let err = pipeline
            .assert_tier_approved(HookTier::SubToCard, &conv_ctx)
            .unwrap_err();
        assert!(format!("{err}").contains("BLOCK_FILE_ADD_OVERFLOW"));
    }
}
