//! Module: fg-core — Environment Variable Names SSOT (`FGT-COR-001`, `FGT-TOP-001`)

/// Canonical `TAXIS_*` environment keys for agent coordinates, authority HMAC, and branch tier.
pub const ENV_AGENT_ID: &str = "TAXIS_AGENT_ID";
/// Explicit domain cell coordinate override (`TAXIS_CELL_ID`).
pub const ENV_CELL_ID: &str = "TAXIS_CELL_ID";
/// Explicit task card coordinate override (`TAXIS_CARD_ID`).
pub const ENV_CARD_ID: &str = "TAXIS_CARD_ID";
/// Environment key carrying the HMAC authority secret (`TAXIS_AUTHORITY_SECRET`).
pub const ENV_AUTHORITY_SECRET: &str = "TAXIS_AUTHORITY_SECRET";
/// Environment key tightening branch governance tier (`TAXIS_BRANCH_GOVERNANCE`).
pub const ENV_BRANCH_GOVERNANCE: &str = "TAXIS_BRANCH_GOVERNANCE";

/// Environment key selecting explicit CLI/library log level (`TAXIS_LOG_LEVEL`).
pub const ENV_LOG_LEVEL: &str = "TAXIS_LOG_LEVEL";
/// Fallback environment key selecting log level (`TAXIS_LOG`).
pub const ENV_LOG: &str = "TAXIS_LOG";
/// Environment key overriding diagnostic JSONL sink path (`TAXIS_LOG_FILE`).
pub const ENV_LOG_FILE: &str = "TAXIS_LOG_FILE";
/// Environment key overriding rotating log byte capacity (`TAXIS_LOG_MAX_BYTES`).
pub const ENV_LOG_MAX_BYTES: &str = "TAXIS_LOG_MAX_BYTES";
/// Environment key overriding retained rotated backup files (`TAXIS_LOG_MAX_BACKUPS`).
pub const ENV_LOG_MAX_BACKUPS: &str = "TAXIS_LOG_MAX_BACKUPS";
/// Environment key enabling verbose diagnostic trace mode (`TAXIS_DIAGNOSTIC`).
pub const ENV_DIAGNOSTIC: &str = "TAXIS_DIAGNOSTIC";
/// Environment key enabling dev diagnostic alias (`TAXIS_DEV_MODE`).
pub const ENV_DEV_MODE: &str = "TAXIS_DEV_MODE";
/// Environment key pinning correlation trace ID (`TAXIS_TRACE_ID`).
pub const ENV_TRACE_ID: &str = "TAXIS_TRACE_ID";

/// Environment overrides for IPC timeouts, worker pool sizes, and hook/cache budgets.
pub const ENV_IPC_TIMEOUT_MS: &str = "TAXIS_IPC_TIMEOUT_MS";
/// Environment override for daemon liveness probe timeout (`TAXIS_PROBE_TIMEOUT_MS`).
pub const ENV_PROBE_TIMEOUT_MS: &str = "TAXIS_PROBE_TIMEOUT_MS";
/// Environment override for fast CLI bridge timeout (`TAXIS_FAST_BRIDGE_TIMEOUT_MS`).
pub const ENV_FAST_BRIDGE_TIMEOUT_MS: &str = "TAXIS_FAST_BRIDGE_TIMEOUT_MS";
/// Environment override for persistent daemon IPC worker count (`TAXIS_IPC_WORKERS`).
pub const ENV_IPC_WORKERS: &str = "TAXIS_IPC_WORKERS";
/// Environment override for parallel `fsck` worker count (`TAXIS_FSCK_WORKERS`).
pub const ENV_FSCK_WORKERS: &str = "TAXIS_FSCK_WORKERS";
/// Environment override for hot blob SIEVE cache byte budget (`TAXIS_HOT_BLOB_CACHE_BYTES`).
pub const ENV_HOT_BLOB_CACHE_BYTES: &str = "TAXIS_HOT_BLOB_CACHE_BYTES";
/// Environment override for preflight snapshot cache budget (`TAXIS_PREFLIGHT_CACHE_BYTES`).
pub const ENV_PREFLIGHT_CACHE_BYTES: &str = "TAXIS_PREFLIGHT_CACHE_BYTES";
/// Environment override for single-file staged hook blob ceiling (`TAXIS_MAX_HOOK_BLOB_BYTES`).
pub const ENV_MAX_HOOK_BLOB_BYTES: &str = "TAXIS_MAX_HOOK_BLOB_BYTES";
/// Environment override for aggregate staged hook payload ceiling (`TAXIS_MAX_HOOK_TOTAL_BYTES`).
pub const ENV_MAX_HOOK_TOTAL_BYTES: &str = "TAXIS_MAX_HOOK_TOTAL_BYTES";
