//! Module: fg-core — Runtime Budgets, Sidecars & Crypto Domain Tags SSOT (`FGT-COR-001`, `FGT-PRF-001`)

/// Shared lock timeout (ms), worker ODB cache (4 MiB), NUL-sniff limit, tree depth, and shard count.
pub const CONTAINER_LOCK_TIMEOUT_MS: u64 = 5_000;
/// Per-worker ODB cache byte budget (4 MiB) during parallel worktree projection.
pub const WORKER_ODB_CACHE_BYTES: usize = 4 * 1024 * 1024;
/// Binary NUL-byte sniff prefix ceiling aligned with Git.
pub const BINARY_SNIFF_LIMIT: usize = 8_000;
/// Maximum directory nesting depth for recursive tree diff, merge, and flattening.
pub const MAX_TREE_DEPTH: usize = 128;
/// Default shard fanout count for bounded partitioned caches.
pub const DEFAULT_SHARD_COUNT: usize = 16;

/// Canonical sidecar and daemon descriptor filenames.
pub const INDEX_TXI_FILENAME: &str = "index.txi";
/// Ephemeral worktree cache sidecar filename (`worktree.txw`).
pub const WORKTREE_SIDECAR_FILENAME: &str = "worktree.txw";
/// Ephemeral workflow sidecar filename (`workflow.txw`).
pub const WORKFLOW_SIDECAR_FILENAME: &str = "workflow.txw";
/// Persistent daemon state descriptor filename (`daemon.json`).
pub const DAEMON_STATE_FILENAME: &str = "daemon.json";

/// Default IPC request I/O timeout in milliseconds (15s).
pub const DEFAULT_IPC_TIMEOUT_MS: u64 = 15_000;
/// Default daemon liveness probe timeout in milliseconds (250ms).
pub const DEFAULT_PROBE_TIMEOUT_MS: u64 = 250;
/// Default fast CLI IPC bridge timeout in milliseconds (300ms).
pub const DEFAULT_FAST_BRIDGE_TIMEOUT_MS: u64 = 300;
/// Default hot small-blob SIEVE cache budget (64 MiB).
pub const DEFAULT_HOT_BLOB_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Default preflight flattened-tree SIEVE cache budget (16 MiB).
pub const DEFAULT_PREFLIGHT_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Default staged hook per-file blob ceiling (2 MiB).
pub const DEFAULT_HOOK_BLOB_LIMIT_BYTES: usize = 2 * 1024 * 1024;
/// Default aggregate staged hook payload ceiling (64 MiB).
pub const DEFAULT_HOOK_TOTAL_LIMIT_BYTES: usize = 64 * 1024 * 1024;

struct EnvRange<T> {
    default: T,
    min: T,
    max: T,
}

fn read_env_usize_clamped(key: &str, range: EnvRange<usize>) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .unwrap_or(range.default)
        .clamp(range.min, range.max)
}

fn read_env_u64_clamped(key: &str, range: EnvRange<u64>) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(range.default)
        .clamp(range.min, range.max)
}

/// Neutral hardware-scaled worker default clamped inside `[2, 16]`.
#[must_use]
pub fn default_worker_concurrency() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(4)
        .clamp(2, 16)
}

/// Externalized runtime daemon & transport budgets with environment override support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonRuntimeLimits {
    pub ipc_timeout_ms: u64,
    pub probe_timeout_ms: u64,
    pub fast_bridge_timeout_ms: u64,
    pub ipc_workers: usize,
    pub fsck_workers: usize,
    pub hot_blob_cache_bytes: usize,
    pub preflight_cache_bytes: usize,
}

impl DaemonRuntimeLimits {
    /// Resolves daemon tuning limits from `TAXIS_*` env variables or neutral host defaults.
    #[must_use]
    pub fn from_env() -> Self {
        let workers = default_worker_concurrency();
        Self {
            ipc_timeout_ms: read_env_u64_clamped(
                super::env::ENV_IPC_TIMEOUT_MS,
                EnvRange {
                    default: DEFAULT_IPC_TIMEOUT_MS,
                    min: 100,
                    max: 120_000,
                },
            ),
            probe_timeout_ms: read_env_u64_clamped(
                super::env::ENV_PROBE_TIMEOUT_MS,
                EnvRange {
                    default: DEFAULT_PROBE_TIMEOUT_MS,
                    min: 25,
                    max: 10_000,
                },
            ),
            fast_bridge_timeout_ms: read_env_u64_clamped(
                super::env::ENV_FAST_BRIDGE_TIMEOUT_MS,
                EnvRange {
                    default: DEFAULT_FAST_BRIDGE_TIMEOUT_MS,
                    min: 25,
                    max: 10_000,
                },
            ),
            ipc_workers: read_env_usize_clamped(
                super::env::ENV_IPC_WORKERS,
                EnvRange {
                    default: workers,
                    min: 1,
                    max: 64,
                },
            ),
            fsck_workers: read_env_usize_clamped(
                super::env::ENV_FSCK_WORKERS,
                EnvRange {
                    default: workers,
                    min: 1,
                    max: 64,
                },
            ),
            hot_blob_cache_bytes: read_env_usize_clamped(
                super::env::ENV_HOT_BLOB_CACHE_BYTES,
                EnvRange {
                    default: DEFAULT_HOT_BLOB_CACHE_BYTES,
                    min: 1024 * 1024,
                    max: 2 * 1024 * 1024 * 1024,
                },
            ),
            preflight_cache_bytes: read_env_usize_clamped(
                super::env::ENV_PREFLIGHT_CACHE_BYTES,
                EnvRange {
                    default: DEFAULT_PREFLIGHT_CACHE_BYTES,
                    min: 1024 * 1024,
                    max: 512 * 1024 * 1024,
                },
            ),
        }
    }
}

/// Externalized staged-hook payload ceilings with `TAXIS_MAX_HOOK_*` env overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookBlobLimits {
    pub max_blob_bytes: usize,
    pub max_total_bytes: usize,
}

impl HookBlobLimits {
    /// Resolves staged-hook payload limits from env variables or strict safe defaults.
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            max_blob_bytes: read_env_usize_clamped(
                super::env::ENV_MAX_HOOK_BLOB_BYTES,
                EnvRange {
                    default: DEFAULT_HOOK_BLOB_LIMIT_BYTES,
                    min: 64 * 1024,
                    max: 64 * 1024 * 1024,
                },
            ),
            max_total_bytes: read_env_usize_clamped(
                super::env::ENV_MAX_HOOK_TOTAL_BYTES,
                EnvRange {
                    default: DEFAULT_HOOK_TOTAL_LIMIT_BYTES,
                    min: 1024 * 1024,
                    max: 1024 * 1024 * 1024,
                },
            ),
        }
    }
}

/// `TXPF` vault and `TXSL` companion seal SM3-CTR / HMAC-SM3 domain separation tags.
pub const CRYPTO_TAG_TXPF_KERNEL_SEAL: &[u8] = b"taxis-txpf-kernel-seal-v1:";
/// Domain separator suffix for `TXPF` HKDF key derivation.
pub const CRYPTO_TAG_TXPF_KEYS: &[u8; 12] = b"txpf-v1-keys";
/// Domain separator info tag for `TXPF` SM3-CTR encryption subkey derivation.
pub const CRYPTO_TAG_TXPF_ENC_KEY: &[u8] = b"txpf-v1-sm3-ctr-enc-key";
/// Domain separator info tag for `TXPF` HMAC-SM3 authentication subkey derivation.
pub const CRYPTO_TAG_TXPF_MAC_KEY: &[u8] = b"txpf-v1-hmac-sm3-mac-key";
/// Domain separator tag for `TXSL` companion initialization seal MAC key derivation.
pub const CRYPTO_TAG_TXSL_MAC_KEY: &[u8] = b"txsl-v1-seal-mac-key";
/// Nonce/counter domain prefix for `TXPF` SM3-CTR block transformation.
pub const CRYPTO_TAG_TXPF_CTR_PREFIX: &[u8; 12] = b"txpf-v1-ctr!";

/// Lineage (`TXLN`), staged elevation proof, deterministic [`crate::models::FileUid`], and `OPLG` tags.
pub const CRYPTO_TAG_TXLN_MAC_PREFIX: &[u8] = b"txln-v1-lineage-mac-key:";
/// Domain key string for `TXLN` lineage root key derivation.
pub const CRYPTO_TAG_TXLN_ROOT: &[u8] = b"taxis-fractal-lineage-root-v1";
/// Domain separator prefix for staged-promotion elevation proof HMAC-SM3 signing.
pub const CRYPTO_TAG_ELEVATION_SM3_V1: &[u8] = b"taxis-elevation-sm3-v1|";
/// Domain separator prefix for deterministic [`crate::models::FileUid`] SHA-1 derivation.
pub const CRYPTO_TAG_FILE_UID_V1: &[u8] = b"TAXIS_FILE_UID_V1\0";
/// Domain separator prefix for `OPLG` canonical operation ID hashing.
pub const CRYPTO_TAG_OPLOG_ID_V1: &[u8] = b"taxis-op\0";
