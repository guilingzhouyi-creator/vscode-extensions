//! Module: fg-storage — Storage Engines Facade
//! File Path: crates/fg-storage/src/lib.rs
//! Architecture Role: Concrete storage backends: the Git loose object store, the Git pack/idx/midx
//!   reader and writer, Git bundle/commit-graph codecs, and the crash-safe TAXW WAL journal.
//! Dependencies & Triggers: Upstream of Taxis CLI and storage benchmark suites.
//! Responsibilities: Central facade for Git-protocol object storage and crash-safe journaling.
//! Exit Semantics & Design Rationale:
//!   - All object persistence speaks canonical Git object/pack/delta wire formats directly,
//!     eliminating parallel proprietary block stores or bidirectional repository projection layers.
#![deny(unsafe_code)]

#[cfg(feature = "archive")]
pub mod archive;
pub mod backends;
pub mod batch_io;
pub mod bundle;
pub(crate) mod cache_codec;
pub mod commit_graph;
pub mod commit_graph_bloom;
pub mod commit_graph_chain;
pub mod commit_materializer;
pub mod delta_git;
pub mod env_seed;
pub mod ephemeral_overlay;
pub mod id_dag_store;
pub mod in_place;
pub mod log_gc;
pub mod loose;
pub mod materialized_cache;
#[allow(unsafe_code)]
pub mod reflink;
pub mod repack;
#[cfg(any(test, feature = "bench"))]
pub mod synth_spec;
#[cfg(any(test, feature = "bench"))]
pub mod synth_write;
pub mod wal_journal;
pub mod warm_slot_ring;

#[cfg(feature = "archive")]
pub use archive::{ArchiveEntry, ArchiveFormat, ArchiveGenerator, TarWriter, ZipWriter};
pub use backends::{
    crc32_ieee, DeltaBaseSource, IdxWriter, MidxWriter, MultiPackIndex, OdbRouter, PackBitmap,
    PackEntryMeta, PackFile, PackIndex, PackLocation, PackWriter, PackedObject, BITMAP_MAGIC,
    BITMAP_VERSION_1, DEFAULT_ROUTER_CACHE_BYTES, MAX_CHAIN_DEPTH,
};
pub use batch_io::{BatchFileIo, BatchIoStats, ReadRange};
pub use bundle::{BundleEngine, BundleHeader, BundleReport, BUNDLE_V2_MAGIC};
pub use commit_graph::{CommitGraphEntry, CommitGraphMeta, CommitGraphReader, CommitGraphWriter};
pub use commit_graph_bloom::{
    encode_changed_path_bloom, pathspecs_may_match_bloom, ChangedPathBloomRef,
    ChangedPathBloomSettings, MAX_CHANGED_PATHS,
};
pub use commit_graph_chain::{
    CommitGraphChain, CommitGraphIndex, MAX_CHAIN_LAYERS, MAX_CHAIN_TOTAL_BYTES,
};
pub use commit_materializer::{
    materialize_commit, persist_commit_object, persist_index_tree, serialize_commit_payload,
    serialize_tree_payload, write_index_commit_objects_with_parents, CommitMaterializationRequest,
    IndexCommitRequest, MaterializedCommit,
};
pub use delta_git::{
    apply_git_delta, decode_git_delta, read_git_delta_target_size, GitDelta, GitDeltaOp,
};
pub use env_seed::{
    normalize_seed_mount_rel, validate_seed_token, EnvSeedHealthSummary, EnvSeedIndex,
    EnvSeedPruneReport, EnvSeedRecord, EnvSeedStore, MountOutcome, ENV_SEED_SUBDIR,
};
pub use ephemeral_overlay::{
    flush_overlay_to_worktree, normalize_overlay_rel_path, project_overlay_tree,
    validate_session_id, vfs_diff_summary, vfs_edit_replace, vfs_edit_splice, vfs_grep, vfs_list,
    vfs_read, vfs_remove, vfs_stat, vfs_write, BaseTreeEntry, EphemeralOverlay, OverlayEntry,
    OverlayHealthSummary, OverlayLayerSummary, OverlayPruneReport, OverlaySource, OverlayStore,
    ProjectedOverlayEntry, VfsDiffSummary, VfsEditOutcome, VfsFlushStats, VfsGrepHit, VfsStat,
    OVERLAY_SUBDIR,
};
pub use id_dag_store::{IdDagStore, ID_DAG_FILENAME};
#[cfg(feature = "archive")]
pub use in_place::{
    extract_tar_in_place, extract_tar_in_place_with_journal, extract_targz_forward_hole_punch,
    extract_zip_in_place, extract_zip_in_place_with_journal, plan_tar_in_place, plan_zip_in_place,
    ArchiveRestorer, HolePuncher, InPlaceExtractionReport, InPlaceJournal, InPlaceLogEntry,
    InPlaceResumeState, TarMember, ZipMember,
};
pub use in_place::{BundleConsumeReport, InPlaceBundleConsumer, TailTruncator};
pub use log_gc::{
    decode_lossy_archive, encode_lossy_archive, list_anomaly_traces, query_agent_log_timeline,
    record_structured_op, run_tiered_disk_gc, AnomalyWindow, LogGcReport, LogOutcome,
    LogRecordClass, LogTimelineItem, LossyDayArchive, LossyOpBucket, LossyStage,
    StructuredOpLogRecord, ANOMALY_TRACE_SUBDIR, NORMAL_OPS_LOG_SUBDIR,
};
pub use loose::{write_loose_object, LooseOdb};
pub use materialized_cache::{
    CacheHealthSummary, CachePruneReport, MaterializeOutcome, MaterializeTargetKind,
    MaterializedBlobPool, DEFAULT_MATERIALIZED_CACHE_BYTES,
};
pub use reflink::{
    clone_file_cow, clone_file_writable_in_prepared_dir, detach_for_write, is_readonly,
    set_readonly, ReflinkKind,
};
pub use repack::{scan_loose_objects, RepackEngine, RepackOptions, RepackReport};
#[cfg(any(test, feature = "bench"))]
pub use synth_spec::{SynthRepo, SynthRepoSpec, SynthRepoStats};
#[cfg(any(test, feature = "bench"))]
pub use synth_write::generate;
pub use wal_journal::{WalJournal, WalRecord};
pub use warm_slot_ring::{
    reslice_slot_incremental, ClaimedWarmSlot, RecycleSlotMeta, ResliceStats, ResliceTargetEntry,
    SlotManifestEntry, WarmSlotHealthSummary, WarmSlotPruneReport, WarmSlotRecord, WarmSlotRing,
    DEFAULT_MAX_WARM_SLOTS,
};

// Re-export InMemoryIndexTree from fg-index for storage convenience
pub use fg_index::InMemoryIndexTree;
