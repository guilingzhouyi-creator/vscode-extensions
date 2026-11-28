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
