//! Module: fg-algorithms — Algorithmic Operators for Fractal Git
//! File Path: crates/fg-algorithms/src/lib.rs
//! Architecture Role: Pure algorithmic computational operators including FastCDC chunking,
//!   tree & text difference calculation, three-way merge reconciliation,
//!   commit graph DAG traversal, Bayesian quality scoring models, and synthetic
//!   benchmark topology generators.
//! Dependencies & Triggers: Upstream of fg-storage, fg-topology, and Taxis CLI.
//! Responsibilities: High-performance algorithmic engine exports and algebraic conflict operators.
//! Exit Semantics & Design Rationale: Zero-allocation and cache-friendly computational primitives.
//!
//! Domain Governance Rules: FGT-ALG-001 (algorithm performance and differential parity), FGT-COR-001, FGT-PRF-001.
#![forbid(unsafe_code)]

pub mod blame;
pub mod bloom;
pub mod bp128;
pub mod cdc;
pub mod diff;
pub mod math;
pub mod merge;
pub mod pack;
pub mod poset;
pub mod query;
pub mod scoring;
pub mod space_plan;
pub mod succinct;
pub mod succinct_mphf;
#[cfg(any(test, feature = "bench"))]
pub mod synthetic;
pub mod traverse;

pub use blame::{BlameEngine, BlameHunk, BlameLine};
pub use bloom::PathBloomFilter;
pub use bp128::{
    pack_monotonic_u32_into, pack_u32_slice_into, unpack_monotonic_u32_from, unpack_u32_slice_from,
    BP128_BLOCK_LEN,
};
pub use cdc::{
    apply_edits, ChunkDescriptor, EditOp, FastCdcBoundaryIter, FastCdcChunker, FastCdcIter,
    StreamingFastCdc, GEAR_TABLE, STREAMING_BUFFER_CAPACITY,
};
pub use diff::{
    bit_parallel_diff, bit_parallel_diff_with_state, classify_line, decimal_width, detect_renames,
    evaluate_diff_5d_eloc, evaluate_file_5d_eloc, pprint_rename, scale_linear, shared_suffix_len,
    split_lines, stat_graph, text_ends_with_newline, truncate_stat_name, BitParallelDiffState,
    BlobRef, ChangeKind, Compaction, Diff5dElocDelta, DiffAlgorithm, DiffEngine, DiffEntry,
    File5dElocMetrics, LineSemanticKind, PatchGenerator, PatchHunk, PatchHunkRef, PatchLine,
    PatchLineRef, RenameHit, Side, StatLayout, TreeDiff, TreeDiffState, UnifiedPatch,
    UnifiedPatchRef, BIT_PARALLEL_MAX_LINES, DEFAULT_HUNK_CONTEXT, DEFAULT_RENAME_SCORE,
    MAX_RENAME_SCORE,
};
pub use math::{compute_jeffreys_credible_lower, evaluate_score_envelope, PosteriorScoreEstimate};
pub use merge::{
    evaluate_lww_eligibility, select_lww_winner, three_way_linear_scan, AlgebraicMerge,
    BlockMergeResult, BlockThreeWayMerge, CanonicalConflictEntry, CanonicalMergeResult,
    CompactTreeEntry, ConflictEntry, FastPathMerge, LwwDecision, LwwRuleSet, PathArena, PathId,
    TextMergeResult, TextThreeWayMerge, ThreeWayMerge, ThreeWayMergeResult,
    VirtualMergeBaseSynthesizer,
};
pub use pack::{
    encode_fossil_git_delta, encode_fossil_git_delta_into, encode_git_delta, find_pack_deltas,
    DeltaResolution, FossilDeltaState, FossilRollingHash, PackDeltaChain, PackDeltaItem,
    DEFAULT_DELTA_WINDOW, FOSSIL_WINDOW_SIZE, MAX_DELTA_DEPTH,
};
pub use poset::CorrectedCommitDate;
pub use query::{
    evaluate_glob_match, FilesetExpr, IdDag, IdSegment, IdSpanSet, RevsetExpr, RevsetGraph,
    VertexId,
};
pub use roaring::RoaringBitmap;
pub use space_plan::{
    check_headroom, compute_adaptive_batch_window, simulate_space_plan, ExtractionUnit,
    SpacePlanConfig, SpacePlanReport, SpacePlanStep, DEFAULT_BATCH_WINDOW_BYTES,
    DEFAULT_SAFETY_HEADROOM_BYTES, MAX_BATCH_WINDOW_BYTES, MIN_BATCH_WINDOW_BYTES,
};
pub use succinct::{EliasFano, EliasFanoBuilder, EliasFanoIter};
pub use succinct_mphf::{PtrHashMphf, MPHF_MAGIC, MPHF_VERSION};
pub mod succinct_rank9;
pub use succinct_rank9::{PartitionedEliasFano, Rank9BitVector, PEF_BLOCK_SIZE};
#[cfg(any(test, feature = "bench"))]
pub use synthetic::{
    generate_commit_chain, generate_diamond_dag, generate_monorepo_trees, SyntheticCommitChain,
    SyntheticDag, SyntheticMonorepo,
};
pub use traverse::{
    commit_tree_oid, flatten_commit_tree_with, flatten_tree_with, tree_diff_touches_fileset,
    tree_diff_touches_scope, DagWalker, FastOidHasher, FastOidSet, FlattenedTreeEntry,
    ScopeMatcher, SmallParentList,
};
