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
