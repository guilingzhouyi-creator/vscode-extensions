//! Module: fg-storage::ephemeral_overlay::paths — Overlay Path Jail & Binary Primitive Readers
//! File Path: crates/fg-storage/src/ephemeral_overlay/paths.rs
//! Architecture Role: Validates repository-relative overlay paths and safe session IDs, plus
//!   unchecked-free little-endian integer readers shared by `codec`.

use std::io;

/// Validates and normalizes a repository-relative overlay path against traversal/metadata escapes.
pub fn normalize_overlay_rel_path(raw: &str) -> io::Result<String> {
    if raw.contains('\\') || raw.contains(':') || raw.contains('\0') {
        return Err(invalid_path_err(raw));
    }
    fg_core::validate_repo_relative_path(raw).map_err(|err| invalid_path_msg(raw, &err))?;
    let trimmed = raw.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed
            .split('/')
            .any(|seg| matches!(seg, ".git" | ".taxis"))
    {
        return Err(invalid_path_err(raw));
    }
    Ok(trimmed.to_owned())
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

#[cold]
fn invalid_path_err(raw: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("unsafe overlay path '{raw}'"),
    )
}

#[cold]
fn invalid_path_msg(raw: &str, detail: &dyn std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("unsafe overlay path '{raw}': {detail}"),
    )
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "truncated u16 field".to_owned())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated u32 field".to_owned())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| "truncated u64 field".to_owned())?;
    let arr: [u8; 8] = slice
        .try_into()
        .map_err(|_| "u64 slice conversion".to_owned())?;
    Ok(u64::from_le_bytes(arr))
}
