//! Module: fg-core — Fractal Git Core Domain Foundation
//! File Path: crates/fg-core/src/lib.rs
//! Architecture Role: Root foundation crate defining atomic models, global error types,
//!   and dependency-inversion trait abstractions (OdbStore, RefStore,
//!   GateVerifier, WorktreeReclaimer).
//! Dependencies & Triggers: Depended upon by all Taxis kernel subsystems and CLI binary.
//! Responsibilities: Core atomic domain models, zero-panic error classification,
//!   and trait contracts.
//! Exit Semantics & Design Rationale: Standardizes fundamental types with
//!   zero circular dependencies.
//!
//! Domain Governance Rules: FGT-COR-001 (core domain foundation), FGT-LCK-001, FGT-PRF-001.
#![deny(unsafe_code)]

pub mod constants;
pub mod crypto;
pub mod diagnostics;
pub mod error;
pub mod fs_atomic;
pub mod math;
pub mod models;
pub mod pe_audit;
pub mod pe_audit_elf;
pub mod sanitizer;
#[allow(unsafe_code)]
pub mod simd;
pub mod traits;

pub use constants::{
    format_elevation_proposal_summary, is_recognized_ref_prefix, is_registered_fgt_rule,
    is_valid_benchmark_metric,
};

pub use crypto::{
    blake3_hash, fnv1a_32, fnv1a_32_step, fnv1a_64, fnv1a_64_step, hmac_sm3, sm3_hash,
    Blake3Hasher, Sm3Hasher,
};
pub use error::{FractalError, FractalResult};
pub use fs_atomic::write_file_atomic;
pub use math::{
    beta_quantile, compute_shannon_entropy, decode_git_leb128, decode_git_offset_varint,
    encode_git_leb128, encode_git_offset_varint, jeffreys_beta_credible_interval,
    jeffreys_beta_from_counts, jeffreys_beta_trials, ln_gamma, regularized_incomplete_beta,
    wilson_score_interval, JeffreysPosterior, Leb128DecodeError, Z_SCORE_90, Z_SCORE_95,
    Z_SCORE_99,
};
pub use models::{ct_eq_bytes, path_matches_scope, safe_join, validate_repo_relative_path};
pub use models::{
    encode_seal_record, seal_policy_envelope, unseal_policy_envelope, verify_seal_record,
    ActorIdentity, AgentCommitMeta, AgentPushContext, AuthorityClaims, AuthoritySecret,
    AuthorityTier, AutoQualityScoreEnvelope, BlackboardCollision, BlockProvenanceEntry,
    BlockProvenanceParams, BranchEnforcementTier, BranchPolicySpec, CardBlackboard,
    ConflictPresentationMode, DiffCoherenceMode, ElevationAttestation, EnforcementTier,
    ExtensionRule, FastFxBuildHasher, FastFxHasher, FastFxMap, FastOidHasher, FastOidMap,
    FastOidSet, FileArtifactKind, FileMode, FileTaxonomyPolicy, FileUid, FractalLimitOverrides,
    GitSignature, GlobalQuotaOverride, HashAlgorithm, IndexStage, IntentLease, MutationBudget, Oid,
    PatchHunkChoice, PatchPlan, PathVisibilityExplain, PathVisibilityVerdict, PraxisCardContext,
    ProjectionBudgetPolicy, ProjectionScope, ProjectionTier, ProvenanceLedger, QuarantineRegistry,
    RebaseAction, RebaseItem, RebasePlan, RepoMode, RepoPath, ReservationStatus, ReservedFileToken,
    ResolvedFilePolicy, SealedPolicyPayload, SliceAuthorization, SparseRule, SparseRuleAction,
    SparseRuleKind, StagedPromotionRequest, StagedPromotionStatus, SubmoduleEntry,
    SubmoduleUpdateStrategy, SymbolClaim, TaxisPolicy, TierBatchPolicy, TierLimitOverride,
    TypedOid, ValidatedCommitWitness, POLICY_REPO_ID_LEN, POLICY_SEAL_RECORD_LEN,
    POLICY_VAULT_HEADER_LEN,
};
pub use sanitizer::{
    format_violation_diagnostic, is_rule_id_candidate, sanitize_violation_for_user, split_rule_id,
};
pub use simd::{
    advance_column_256_scalar, advance_column_256_simd, advance_columns_256_into,
    common_prefix_len_simd, common_suffix_len_simd, contains_zero_byte_simd, cpu_caps, crc32c,
    crc32c_extend, decode_hex_into_simd, dispatch_simd, encode_hex_20_simd, encode_hex_32_simd,
    encode_hex_into_simd, encode_hex_string_simd, find_byte_simd, find_newlines_into,
    fossil_rolling_hash_16_simd, rfind_byte_simd, run_columns_256_simd, scan_text_stats_simd,
    validate_utf8_no_nul_simd, CpuCaps, Crc32cHasher, ScalarToken, SimdDispatch,
    SimdTextChunkStats, TeddyPrefilter, Utf8NoNulError,
};
pub use traits::{
    ActionRefusal, ActionRefusalCode, AgentWorktreeHandle, CallContractSpec, CallSurfaceAdapter,
    GateVerdict, GateVerifier, OdbStore, ReclamationAudit, RefStore, StagedCandidate, TaxisEngine,
    WorktreeReclaimer,
};
