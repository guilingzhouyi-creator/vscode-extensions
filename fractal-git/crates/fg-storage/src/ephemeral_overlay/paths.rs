//! Module: fg-storage::ephemeral_overlay::paths — Overlay Path Jail & Binary Primitive Readers
//! File Path: crates/fg-storage/src/ephemeral_overlay/paths.rs
//! Architecture Role: Validates repository-relative overlay paths and safe session IDs, plus
//!   unchecked-free little-endian integer readers shared by `codec`.

use std::io;

/// Validates and normalizes a repository-relative overlay path against traversal/metadata escapes.
pub fn normalize_overlay_rel_path(raw: &str) -> io::Result<String> {
    crate::cache_codec::normalize_safe_rel_path(raw, "overlay")
}

/// Validates an overlay session identifier (`[A-Za-z0-9_-]{1,64}`).
pub fn validate_session_id(session: &str) -> io::Result<()> {
    if session.is_empty()
        || session.len() > 64
        || !session
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid overlay session id '{session}'"),
        ));
    }
    Ok(())
}
