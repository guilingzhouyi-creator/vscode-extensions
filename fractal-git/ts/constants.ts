/**
 * Module: Fractal Git — TypeScript Mirror Constants & Domain Enums
 * File Path: ts/constants.ts
 * Architecture Role: Standardized constant single-source-of-truth mirroring the Rust native
 *   kernel (fg-core::constants), unifying Git protocols, reference prefixes, rule catalog IDs,
 *   benchmark metrics, and terminal status badges.
 * Dependencies & Triggers: Consumed by TypeScript contracts, native bindings, and Praxis client.
 * Responsibilities:
 *   - Export immutable Git object types and octal file modes.
 *   - Export canonical Fractal Ref prefixes and branch names.
 *   - Export 46 registered FGT-* rule identifiers.
 *   - Export hermetic benchmark metric names and CLI badges.
 * Exit Semantics & Design Rationale: Provides deeply frozen dictionary objects ensuring runtime
 *   tamper-proofing across JavaScript event loops and IPC bridges.
 */

/**
 * Git Object Types.
 */
export const GIT_OBJ_TYPE = Object.freeze({
    BLOB: 'blob',
    TREE: 'tree',
    COMMIT: 'commit',
    TAG: 'tag',
} as const);

/**
 * Git Octal File Modes.
 */
export const GIT_FILE_MODE = Object.freeze({
    REGULAR: '100644',
    EXECUTABLE: '100755',
    SYMLINK: '120000',
    GITLINK: '160000',
    DIR: '040000',
} as const);

/**
 * Canonical 5-tier Fractal Git reference prefixes & branch constants
 * mirroring `crates/fg-core/src/constants/branch.rs`.
 */
export const FRACTAL_REF = Object.freeze({
    PREFIX: 'refs/fractal/',
    CELL_PREFIX: 'refs/fractal/cell/',
    TRUNK: 'refs/fractal/trunk',
    SYSTEM_TRUNK: 'refs/heads/main',
    SYSTEM_BRANCH: 'main',
    CARD_CANONICAL_LEAF: 'main',
    DEFAULT_AGENT: 'praxis-worker',
} as const);

/**
 * Maximum byte length allowed for a single branch coordinate segment.
 */
export const MAX_BRANCH_SEGMENT_LEN = 63;

/**
 * Default recognized domain cell identifiers mirroring Rust SSOT `RECOGNIZED_CELLS`
 * (empty = accept any valid non-forbidden kebab-case cell unless policy-configured).
 */
export const RECOGNIZED_CELLS: readonly string[] = Object.freeze([]);

/**
 * Default canonical cell alias mappings mirroring Rust SSOT `CELL_ALIASES`.
 */
export const CELL_ALIASES: Readonly<Record<string, string>> = Object.freeze({});

/**
 * Human-facing Tier 3 facade branch prefixes mirroring Rust SSOT `FACADE_TYPES`.
 */
export const FACADE_TYPES = Object.freeze([
    'feat',
    'fix',
    'refactor',
    'perf',
    'docs',
    'test',
    'chore',
    'style',
    'ci',
    'build',
] as const);

/**
 * Ad-hoc branch prefixes prohibited under Strict branch governance.
 */
export const FORBIDDEN_BRANCH_PREFIXES = Object.freeze([
    'temp',
    'tmp',
    'wip',
] as const);

/**
 * Protected Tier 0 system trunk short branch names.
 */
export const PROTECTED_SYSTEM_TRUNKS = Object.freeze([
    'main',
    'master',
] as const);

/**
 * 46 Registered FGT Rules registered in scripts/common/rule-catalog.json,
 * mirroring crates/fg-core/src/constants/rules.rs (100% SSOT parity).
 */
export const FGT_RULES = Object.freeze({
    FGT_ALG_001: 'FGT-ALG-001',
    FGT_AUD_001: 'FGT-AUD-001',
    FGT_BRG_001: 'FGT-BRG-001',
    FGT_BYP_001: 'FGT-BYP-001',
    FGT_CAS_001: 'FGT-CAS-001',
    FGT_COR_001: 'FGT-COR-001',
    FGT_DEP_001: 'FGT-DEP-001',
    FGT_ERR_001: 'FGT-ERR-001',
    FGT_FAC_001: 'FGT-FAC-001',
    FGT_GAT_001: 'FGT-GAT-001',
    FGT_HOOK_CUSTOM: 'FGT-HOOK-CUSTOM',
    FGT_HOOK_NO_RUNNER: 'FGT-HOOK-NO-RUNNER',
    FGT_HOOK_SPAWN: 'FGT-HOOK-SPAWN',
    FGT_HOOK_TIMEOUT: 'FGT-HOOK-TIMEOUT',
    FGT_HOOK_WASM_UNSUPPORTED: 'FGT-HOOK-WASM-UNSUPPORTED',
    FGT_IDX_001: 'FGT-IDX-001',
    FGT_IMPACT_001: 'FGT-IMPACT-001',
    FGT_LCK_001: 'FGT-LCK-001',
    FGT_MSG_001: 'FGT-MSG-001',
    FGT_MSG_002: 'FGT-MSG-002',
    FGT_MSG_003: 'FGT-MSG-003',
    FGT_MSG_004: 'FGT-MSG-004',
    FGT_MSG_005: 'FGT-MSG-005',
    FGT_MSG_006: 'FGT-MSG-006',
    FGT_MSG_007: 'FGT-MSG-007',
    FGT_MSG_008: 'FGT-MSG-008',
    FGT_MSG_009: 'FGT-MSG-009',
    FGT_MSG_010: 'FGT-MSG-010',
    FGT_MSG_011: 'FGT-MSG-011',
    FGT_MSG_012: 'FGT-MSG-012',
    FGT_MUT_001: 'FGT-MUT-001',
    FGT_OBJ_001: 'FGT-OBJ-001',
    FGT_POL_001: 'FGT-POL-001',
    FGT_PRF_001: 'FGT-PRF-001',
    FGT_PYR_001: 'FGT-PYR-001',
    FGT_QRN_001: 'FGT-QRN-001',
    FGT_SAF_001: 'FGT-SAF-001',
    FGT_SEC_HOOK_MUTATION: 'FGT-SEC-HOOK-MUTATION',
    FGT_SEC_HOOK_PATH: 'FGT-SEC-HOOK-PATH',
    FGT_SEC_HOOK_SHELL: 'FGT-SEC-HOOK-SHELL',
    FGT_SEC_HOOK_TAMPER: 'FGT-SEC-HOOK-TAMPER',
    FGT_STO_001: 'FGT-STO-001',
    FGT_TAU_001: 'FGT-TAU-001',
    FGT_TOP_001: 'FGT-TOP-001',
    FGT_TRN_001: 'FGT-TRN-001',
    FGT_VRF_001: 'FGT-VRF-001',
} as const);

/**
 * 29 Benchmark Metric Names mirroring crates/fg-core/src/constants/metrics.rs (100% SSOT parity).
 */
export const BENCHMARK_METRICS = Object.freeze({
    TREE_DIFF_STREAMING: 'canonical_tree_diff_streaming',
    MYERS_DIFF_SWAR: 'myers_diff_swar_tokens',
    DAG_GENERATION_CUTOFF: 'dag_generation_cutoff_o1',
    CORRECTED_COMMIT_DATE: 'corrected_commit_date_cutoff_o1',
    BLOOM_PATH_QUERY: 'bloom_filter_path_query',
    BUFFER_POOL_FREELIST: 'buffer_pool_thread_local_freelist',
    BYTE_LRU_CACHE: 'byte_lru_cache_budget_eviction',
    DAG_POSET_SCALE: 'dag_poset_scale_traversal_2000_nodes',
    BLOOM_DENSE_HISTORY: 'bloom_filter_dense_history_500_commits',
    COMMIT_GUARD: 'commit_message_guard_full',
    MONOREPO_SPARSE_DIFF: 'monorepo_10k_sparse_tree_diff',
    CONCURRENT_TRANSACTIONS: 'concurrent_agent_worktree_transactions',
    BIT_PARALLEL_MYERS: 'bit_parallel_myers_64_lines',
    FOSSIL_ROLLING_HASH: 'fossil_rolling_hash_window',
    FAST_CDC_STREAMING: 'fast_cdc_streaming_chunking',
    ROARING_BITMAP_OPS: 'roaring_bitmap_set_ops',
    ELIAS_FANO_ACCESS: 'elias_fano_random_access_32k',
    IGNORE_GLOB_ADVERSARIAL: 'ignore_glob_adversarial_many_stars',
    PACK_WINDOW_LRU: 'pack_window_reader_64k_lru',
    ODB_ROUTER_PACKED_COLD: 'odb_router_packed_cold_read',
    DAG_MERGE_BASE_DEEP: 'dag_walker_merge_base_deep_history',
    IGNORE_MATCHER_REVERSE: 'ignore_matcher_reverse_eval',
    REPO_PATH_VALIDATE: 'repo_path_validate_batch',
    FAT_TEDDY_16BUCKET_SCAN: 'fat_teddy_16bucket_scan_64k',
    REVSET_DAG_RANGE_POSET: 'revset_dag_range_poset_cone_2000',
    ELIAS_FANO_SUCCESSOR: 'elias_fano_successor_select0_32k',
    PACK_DELTA_SKETCH_SEARCH: 'pack_delta_window_sketch_search',
    BIT_PARALLEL_WIDE_256: 'bit_parallel_wide_256_lines_avx2',
    AUDIT_LPT_PARALLEL_SLICES: 'audit_engine_lpt_parallel_slices',
} as const);

/**
 * CLI Terminal Status Badges.
 */
export const CLI_TAGS = Object.freeze({
    WORKTREE_OK: '[WORKTREE_OK]',
    COMMIT_OK: '[COMMIT_OK]',
    VERIFY_PASS: '[VERIFY_PASS]',
    VERIFY_FAIL: '[VERIFY_FAIL]',
    HUMAN_APPROVAL_VERIFIED: '[HUMAN_APPROVAL_VERIFIED]',
    PROMOTION_STAGED: '[PROMOTION_STAGED]',
    ELEVATION_APPROVAL_FAILED: '[ELEVATION_APPROVAL_FAILED]',
    ELEVATION_REJECT_FAILED: '[ELEVATION_REJECT_FAILED]',
    PROMOTION_REJECTED: '[PROMOTION_REJECTED]',
    AUTHORITY_BREACH: '[AUTHORITY_BREACH]',
    COMMIT_GOVERNANCE_FAIL: '[COMMIT_GOVERNANCE_FAIL]',
    TAXIS_CHECKOUT: '[TAXIS_CHECKOUT]',
    HERMETIC_BASELINE: '[HERMETIC_BASELINE]',
    RECLAIM: '[RECLAIM]',
    OPTIMIZED: '[OPTIMIZED]',
    FAIL: '[FAIL]',
    ERROR: '[ERROR]',
} as const);

/**
 * Validates whether a candidate rule ID belongs to the canonical FGT-* catalog.
 */
export function isRegisteredFgtRule(ruleId: string): boolean {
    if (!ruleId || typeof ruleId !== 'string') {
        return false;
    }
    return (Object.values(FGT_RULES) as readonly string[]).includes(ruleId);
}

/**
 * Validates whether a metric name is recognized by the Taxis benchmark suite.
 */
export function isValidBenchmarkMetric(metricName: string): boolean {
    if (!metricName || typeof metricName !== 'string') {
        return false;
    }
    return (Object.values(BENCHMARK_METRICS) as readonly string[]).includes(metricName);
}
