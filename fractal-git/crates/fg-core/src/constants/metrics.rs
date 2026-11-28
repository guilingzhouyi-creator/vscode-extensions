//! Module: fg-core — High-Precision Performance Benchmark Metric Constants
//! File Path: crates/fg-core/src/constants/metrics.rs
//! Architecture Role: Single source of truth for all micro-benchmark metric keys,
//!   ensuring strict matching between `src/bench.rs`, `tests/rust/test_benchmarks.rs`,
//!   and `baselines/taxis-perf.baseline.json`.

/// Canonical Tree Diff streaming with O(1) subtree short-circuiting.
pub const METRIC_TREE_DIFF_STREAMING: &str = "canonical_tree_diff_streaming";

/// Myers Diff with 64-bit SWAR line tokenization and linear space boundary.
pub const METRIC_MYERS_DIFF_SWAR: &str = "myers_diff_swar_tokens";

/// Generation-Number cutoff fast path in DAG ancestor evaluation.
pub const METRIC_DAG_GENERATION_CUTOFF: &str = "dag_generation_cutoff_o1";

/// Corrected Commit Date (CCD v2) O(1) cutoff invariant and max-heap pruning.
pub const METRIC_CORRECTED_COMMIT_DATE: &str = "corrected_commit_date_cutoff_o1";

/// PathBloomFilter Kirsch-Mitzenmacher 7-hash query throughput.
pub const METRIC_BLOOM_PATH_QUERY: &str = "bloom_filter_path_query";

/// Buffer pool thread-local freelist allocation and deallocation throughput.
pub const METRIC_BUFFER_POOL_FREELIST: &str = "buffer_pool_thread_local_freelist";

/// Byte-bounded LRU cache zero-disk evictions under budget pressure.
pub const METRIC_BYTE_LRU_CACHE: &str = "byte_lru_cache_budget_eviction";

/// Poset DAG scale traversal with 2,000 synthetic commits and diamond branches.
pub const METRIC_DAG_POSET_SCALE: &str = "dag_poset_scale_traversal_2000_nodes";

/// Path-Bloom negative history pruning across dense commit chains.
pub const METRIC_BLOOM_DENSE_HISTORY: &str = "bloom_filter_dense_history_500_commits";

/// Commit-message governance guard throughput on a fully populated workspace message.
///
/// Every `taxis commit`, `merge --message` and `rebase reword` runs this guard, so it sits directly
/// on the interactive latency path. The metric exists to make a regression visible rather than
/// discoverable only when commits feel slow.
pub const METRIC_COMMIT_GUARD: &str = "commit_message_guard_full";

/// Monorepo 10,000 files sparse tree diff across simulated agent touches.
pub const METRIC_MONOREPO_SPARSE_DIFF: &str = "monorepo_10k_sparse_tree_diff";

/// Concurrent agent worktree allocation, commit, and sweep transactions.
pub const METRIC_CONCURRENT_TRANSACTIONS: &str = "concurrent_agent_worktree_transactions";

/// Bit-parallel Myers line vector difference across 64-line registers.
pub const METRIC_BIT_PARALLEL_MYERS: &str = "bit_parallel_myers_64_lines";

/// Fossil 16-byte rolling hash sliding window delta matching.
pub const METRIC_FOSSIL_ROLLING_HASH: &str = "fossil_rolling_hash_window";

/// FastCDC Gear-table content-defined chunking throughput.
pub const METRIC_FAST_CDC_STREAMING: &str = "fast_cdc_streaming_chunking";

/// Roaring bitmap set intersection and reachability evaluation.
pub const METRIC_ROARING_BITMAP_OPS: &str = "roaring_bitmap_set_ops";

/// Random-access latency of the quasi-succinct integer index.
pub const METRIC_ELIAS_FANO_ACCESS: &str = "elias_fano_random_access_32k";

/// `.gitignore` glob rejection on a star-dense pattern.
pub const METRIC_IGNORE_GLOB_ADVERSARIAL: &str = "ignore_glob_adversarial_many_stars";

/// Wave 3/4 & mathematical operator micro-benchmark keys (single source of truth).
pub const METRIC_PACK_WINDOW_LRU: &str = "pack_window_reader_64k_lru";
/// Cold packed-object read throughput across ODB router backends.
pub const METRIC_ODB_ROUTER_PACKED_COLD: &str = "odb_router_packed_cold_read";
/// Deep-history merge-base ancestry traversal benchmark key.
pub const METRIC_DAG_MERGE_BASE_DEEP: &str = "dag_walker_merge_base_deep_history";
/// Reverse ignore-rule evaluation latency across compiled globs.
pub const METRIC_IGNORE_MATCHER_REVERSE: &str = "ignore_matcher_reverse_eval";
/// Batched repository path jail validation throughput key.
pub const METRIC_REPO_PATH_VALIDATE: &str = "repo_path_validate_batch";
/// Multi-bucket SIMD Fat-Teddy substring scan throughput key.
pub const METRIC_FAT_TEDDY_16BUCKET_SCAN: &str = "fat_teddy_16bucket_scan_64k";
/// Revset poset range cone reachability traversal key.
pub const METRIC_REVSET_DAG_RANGE_POSET: &str = "revset_dag_range_poset_cone_2000";
/// Elias-Fano `select0` successor lookup latency key.
pub const METRIC_ELIAS_FANO_SUCCESSOR: &str = "elias_fano_successor_select0_32k";
/// Pack delta sliding-window sketch search benchmark key.
pub const METRIC_PACK_DELTA_SKETCH_SEARCH: &str = "pack_delta_window_sketch_search";
/// Wide AVX2 bit-parallel line scanning throughput key.
pub const METRIC_BIT_PARALLEL_WIDE_256: &str = "bit_parallel_wide_256_lines_avx2";
/// Parallel LPT slice scheduling throughput for workspace audit engine.
pub const METRIC_AUDIT_LPT_PARALLEL_SLICES: &str = "audit_engine_lpt_parallel_slices";
