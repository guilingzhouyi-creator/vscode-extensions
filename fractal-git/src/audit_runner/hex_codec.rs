//! Module: Fractal Git — Dependency-Free Lowercase Hex Codec
//! File Path: src/audit_runner/hex_codec.rs
//! Architecture Role: Converts raw byte digests and HMAC signatures to/from lowercase hex.
//! Dependencies & Triggers: Used internally across `audit_runner`.
//! Responsibilities: Provide panic-free encode and constant-structure decode helpers.
//! Exit Semantics & Design Rationale: Eliminates an extra external hex crate dependency.

pub(super) fn encode(bytes: impl AsRef<[u8]>) -> String {
    fg_core::models::hex::encode_hex(bytes.as_ref())
}

pub(super) fn decode(hex_str: &str) -> Result<Vec<u8>, ()> {
    fg_core::models::hex::decode_hex_vec(hex_str).map_err(|_| ())
}
