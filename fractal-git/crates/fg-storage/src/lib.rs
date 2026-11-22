//! Module: fg-storage — Storage Engines Facade
//! File Path: crates/fg-storage/src/lib.rs
//! Architecture Role: Concrete storage backends: the Git loose object store, the Git pack/idx/midx
//!   reader, the Taxis-native immutable CAS block store, the crash-safe WAL journal, and the
//!   LayerVFS materializer bridge.
//! Dependencies & Triggers: Upstream of Taxis CLI and storage benchmark suites.
//! Responsibilities: Central facade for object storage and the compatibility object router.
//! Exit Semantics & Design Rationale:
//!   - Both delta codecs are exported under distinct names. `DeltaOp` speaks Taxis' block format and
//!     `GitDeltaOp` speaks Git's pack format; they are not interchangeable, and a caller that reached
//!     for the wrong one would corrupt objects without any error.

#[cfg(feature = "archive")]
pub mod archive;
pub mod backends;
pub mod bundle;
pub mod cas_backend;
pub mod cas_bridge;
pub mod commit_graph;
pub mod commit_materializer;
pub mod delta_codec;
pub mod delta_git;
pub mod in_place;
pub mod loose;
pub mod projection;
pub mod reflink;
pub mod repack;
#[cfg(any(test, feature = "bench"))]
pub mod synth_spec;
#[cfg(any(test, feature = "bench"))]
pub mod synth_write;

pub mod wal_journal;

#[cfg(feature = "archive")]
pub use archive::{ArchiveEntry, ArchiveFormat, ArchiveGenerator, TarWriter, ZipWriter};
pub use backends::{
    crc32_ieee, DeltaBaseSource, IdxWriter, MidxWriter, MultiPackIndex, OdbRouter, PackBitmap,
    PackEntryMeta, PackFile, PackIndex, PackLocation, PackWriter, PackedObject, BITMAP_MAGIC,
    BITMAP_VERSION_1, DEFAULT_ROUTER_CACHE_BYTES, MAX_CHAIN_DEPTH,
};
pub use bundle::{BundleEngine, BundleHeader, BundleReport, BUNDLE_V2_MAGIC};
pub use cas_backend::CasBackend;
pub use cas_bridge::{CasFileDescriptor, CasToGitMaterializer, MaterializeRequest};
pub use commit_graph::{CommitGraphEntry, CommitGraphReader, CommitGraphWriter};
pub use commit_materializer::{
    materialize_commit, persist_commit_object, persist_index_tree, serialize_commit_payload,
    serialize_tree_payload, write_index_commit_objects_with_parents, CommitMaterializationRequest,
    IndexCommitRequest, MaterializedCommit,
};
pub use delta_codec::{
    apply_delta_program, decode_block_payload, generate_delta_program, select_block_encoding,
    DeltaOp, EncodedBlock, MAX_DELTA_CHAIN_DEPTH,
};
pub use delta_git::{apply_git_delta, decode_git_delta, GitDelta, GitDeltaOp};
#[cfg(feature = "archive")]
pub use in_place::{
    extract_tar_in_place, extract_tar_in_place_with_journal, extract_targz_forward_hole_punch,
    extract_zip_in_place, extract_zip_in_place_with_journal, plan_tar_in_place, plan_zip_in_place,
    ArchiveRestorer, HolePuncher, InPlaceExtractionReport, InPlaceJournal, InPlaceLogEntry,
    InPlaceResumeState, TarMember, ZipMember,
};
pub use in_place::{BundleConsumeReport, InPlaceBundleConsumer, TailTruncator};
pub use loose::{write_loose_object, LooseOdb};
pub use projection::{export_native_to_git, import_git_to_native, ExportReport, ImportReport};
pub use reflink::{clone_file_cow, detach_for_write, is_readonly, set_readonly, ReflinkKind};
pub use repack::{scan_loose_objects, RepackEngine, RepackOptions, RepackReport};
#[cfg(any(test, feature = "bench"))]
pub use synth_spec::{SynthRepo, SynthRepoSpec, SynthRepoStats};
#[cfg(any(test, feature = "bench"))]
pub use synth_write::generate;
pub use wal_journal::{WalJournal, WalRecord};

// Re-export InMemoryIndexTree from fg-index for storage convenience
pub use fg_index::InMemoryIndexTree;
