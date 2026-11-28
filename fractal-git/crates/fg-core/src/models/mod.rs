//! Module: fg-core — Domain Models Facade
//! File Path: crates/fg-core/src/models/mod.rs
//! Architecture Role: Domain entities, invariants, and fundamental value objects for Taxis.
//! Dependencies & Triggers: Depended upon across all Taxis kernel subsystems and CLI binary.
//! Responsibilities: Central re-export point for OID, ChangeId, generation numbers, and policy.
//! Exit Semantics & Design Rationale: Exposes core immutable domain abstractions without cycles.

pub mod audit_chain;
pub mod authority;
pub mod blackboard;
pub mod bloom;
pub mod branch_policy;
pub mod change_id;
pub mod commit_witness;
pub mod context;
pub mod custom_hook;
pub mod elevation;
pub mod file_mode;
pub mod file_taxonomy;
pub mod file_uid;
pub mod fractal_limits;
pub mod generation;
pub mod git_object_id;
pub mod hex;
pub mod horizon;
pub mod hygiene_profile;
pub mod identity;
pub mod index_stage;
pub mod interactive;
pub mod log_retention;
pub mod oid;
pub mod policy;
pub mod project;
pub mod projection;
pub mod projection_explain;
pub mod projection_patterns;
pub mod projection_rules;
pub mod projection_tier;
pub mod promotion;
pub mod provenance;
pub mod quality_contracts;
pub mod quality_encoding;
pub mod quality_evidence;
mod quality_validator;
mod quality_validator_evidence;
pub mod quarantine;
pub mod repo_mode;
pub mod repo_path;
pub mod signature;
pub mod slice_auth;
pub mod streaming_hash;
pub mod submodule;

pub use audit_chain::{
    AuditHashChain, AuditIkceVerdict, AuditRecord, AuditScore, AuditTkcvVerdict,
    UnsignedAuditRecordParams, AUDIT_RECORD_BYTE_BUDGET, GENESIS_PREV_HASH,
};
pub use authority::{
    ct_eq_bytes, current_unix_millis, current_unix_millis_u64, current_unix_seconds,
    current_unix_seconds_u64, AuthorityClaims, AuthoritySecret, AUTHORITY_REMEDIATION,
    AUTHORITY_SECRET_ENV,
};
pub use blackboard::{BlackboardCollision, CardBlackboard, IntentLease, SymbolClaim};
pub use bloom::PathBloomFilter;
pub use branch_policy::{
    encode_seal_record, seal_policy_envelope, unseal_policy_envelope, verify_seal_record,
    BranchEnforcementTier, BranchPolicySpec, SealedPolicyPayload, POLICY_PAYLOAD_SCHEMA_VERSION,
    POLICY_REPO_ID_LEN, POLICY_SEAL_RECORD_LEN, POLICY_VAULT_HEADER_LEN,
};
pub use change_id::ChangeId;
pub use commit_witness::ValidatedCommitWitness;
pub use context::{AgentCommitMeta, PraxisCardContext};
pub use custom_hook::{
    is_forbidden_env_key, is_forbidden_shell_program, CustomHookFailureMode, CustomHookRegistry,
    CustomHookRuntime, CustomHookSpec, DeclarativeRuleKind, HookPhase, HookTierFilter,
    DEFAULT_CUSTOM_HOOK_TIMEOUT_MS, MAX_CUSTOM_HOOKS, MAX_CUSTOM_HOOK_ARGS,
    MAX_CUSTOM_HOOK_ENV_KEYS, MAX_CUSTOM_HOOK_OUTPUT_BYTES, MAX_CUSTOM_HOOK_TIMEOUT_MS,
    MIN_CUSTOM_HOOK_TIMEOUT_MS,
};
pub use elevation::{
    AutoQualityScoreEnvelope, ElevationAttestation, StagedPromotionRequest, StagedPromotionStatus,
};
pub use file_mode::FileMode;
pub use file_taxonomy::{
    normalize_extension_key, AnalyzerDialect, AuditTreatment, CompiledTaxonomyIndex, ExtensionRule,
    FileArtifactKind, FileTaxonomyPolicy, ProjectionTreatment, ResolvedFilePolicy,
};
pub use file_uid::FileUid;
pub use fractal_limits::{
    FractalLimitOverrides, GlobalQuotaOverride, ProjectionBudgetPolicy, TierBatchPolicy,
    TierLimitOverride,
};
pub use generation::CorrectedCommitDate;
pub use git_object_id::{compute_object_oid, parse_loose_header, raw_object, ObjectKind};
pub use horizon::{AnchorOrigin, BaselineAnchor, HorizonSpan};
pub use hygiene_profile::{HygieneCapabilities, HygienePolicy, HygieneProfile};
pub use identity::{ActorIdentity, AgentPushContext, AuthorityTier};
pub use index_stage::IndexStage;
pub use interactive::{PatchHunkChoice, PatchPlan, RebaseAction, RebaseItem, RebasePlan};
pub use log_retention::{
    LogRetentionPolicy, DEFAULT_ANOMALY_WINDOW_DAYS, DEFAULT_EXPIRE_AFTER_DAYS,
    DEFAULT_LOSSY_COMPRESS_AFTER_DAYS, DEFAULT_MAX_HOT_LOG_BYTES, MAX_LOG_RETENTION_DAYS,
};
pub use oid::{
    FastFxBuildHasher, FastFxHasher, FastFxMap, FastOidHasher, FastOidMap, FastOidSet,
    HashAlgorithm, Oid, TypedOid,
};
pub use policy::{ConflictPresentationMode, DiffCoherenceMode, EnforcementTier, TaxisPolicy};
pub use project::{
    FractalSubLease, LeaseStatus, ProjectLease, ProjectLeaseCache, RegistrationOrigin,
    SubAuthorizationZone, DEFAULT_EVICTION_DORMANT_CYCLE_THRESHOLD,
    DEFAULT_PROJECT_MASTER_TTL_SECONDS, DEFAULT_SUBAGENT_TTL_SECONDS,
};
pub use projection::{ProjectionScope, ProjectionTier};
pub use projection_explain::{PathVisibilityExplain, PathVisibilityVerdict};
pub use projection_rules::{SparseRule, SparseRuleAction, SparseRuleKind};
pub use promotion::{
    parse_commit_header, CommitHeader, FoldedRange, PromotionSummary, PROMOTION_SUMMARY_SUBJECT,
};
pub use provenance::{BlockProvenanceEntry, BlockProvenanceParams, ProvenanceLedger};
pub use quarantine::{
    default_quarantine_dir, IsolateMutationRequest, QuarantineRecord, QuarantineRegistry,
    QuarantineStatus,
};
pub use repo_mode::RepoMode;
pub use repo_path::{path_matches_scope, safe_join, validate_repo_relative_path, RepoPath};
pub use signature::GitSignature;
pub use slice_auth::{MutationBudget, ReservationStatus, ReservedFileToken, SliceAuthorization};
pub use streaming_hash::{
    buffer_looks_binary, compute_object_oid_from_reader, hash_worktree_file_streaming,
    hash_worktree_file_streaming_with_mode, StreamCrlfMode, BINARY_SNIFF_BYTES,
    STREAM_HASH_BUF_BYTES,
};
pub use submodule::{SubmoduleEntry, SubmoduleUpdateStrategy};
