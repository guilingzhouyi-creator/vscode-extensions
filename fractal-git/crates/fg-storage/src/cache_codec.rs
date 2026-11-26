//! Module: fg-storage::cache_codec — Shared Binary Framing & Path-Jail Primitives
//! File Path: crates/fg-storage/src/cache_codec.rs
//! Architecture Role: Centralizes checked little-endian readers, length-prefixed UTF-8 string
//!   codecs, CRC32C frame header/trailer validation, and safe repository-relative path checks
//!   across `materialized_cache`, `warm_slot_ring`, `ephemeral_overlay`, and `env_seed`.

use std::io;

const CRC_TRAILER_LEN: usize = 4;

#[inline]
pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| "u16 offset overflow".to_owned())?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| "truncated u16 field".to_owned())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| "u32 offset overflow".to_owned())?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| "truncated u32 field".to_owned())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline]
pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let end = offset
        .checked_add(8)
        .ok_or_else(|| "u64 offset overflow".to_owned())?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| "truncated u64 field".to_owned())?;
    let fixed: [u8; 8] = slice
        .try_into()
        .map_err(|_| "u64 slice conversion".to_owned())?;
    Ok(u64::from_le_bytes(fixed))
}

#[inline]
pub(crate) fn push_len_str(buf: &mut Vec<u8>, text: &str) {
    let truncated_len = if text.len() <= u16::MAX as usize {
        text.len()
    } else {
        text.floor_char_boundary(u16::MAX as usize)
    };
    let encoded_len = truncated_len as u16;
    buf.extend_from_slice(&encoded_len.to_le_bytes());
    buf.extend_from_slice(&text.as_bytes()[..truncated_len]);
}

#[inline]
pub(crate) fn read_len_str<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    label: &str,
) -> Result<&'a str, String> {
    let text_len = read_u16(bytes, *cursor)? as usize;
    let body_start = cursor
        .checked_add(2)
        .ok_or_else(|| format!("offset overflow in {label}"))?;
    let body_end = body_start
        .checked_add(text_len)
        .ok_or_else(|| format!("length overflow in {label}"))?;
    let slice = bytes
        .get(body_start..body_end)
        .ok_or_else(|| format!("truncated {label}"))?;
    let decoded = std::str::from_utf8(slice).map_err(|_| format!("non-utf8 {label}"))?;
    *cursor = body_end;
    Ok(decoded)
}

#[inline]
pub(crate) fn verify_crc32c_frame(
    bytes: &[u8],
    expected_magic: [u8; 4],
    expected_version: u16,
    header_len: usize,
    label: &str,
) -> Result<usize, String> {
    let min_len = header_len
        .checked_add(CRC_TRAILER_LEN)
        .ok_or_else(|| format!("{label} header length overflow"))?;
    if bytes.len() < min_len {
        return Err(format!("{label} truncated"));
    }
    if bytes[0..4] != expected_magic {
        let magic_str = std::str::from_utf8(&expected_magic).unwrap_or("????");
        return Err(format!("{label} magic mismatch (expected {magic_str})"));
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != expected_version {
        let magic_str = std::str::from_utf8(&expected_magic).unwrap_or("????");
        return Err(format!("unsupported {magic_str} version {version}"));
    }
    let body_end = bytes.len() - CRC_TRAILER_LEN;
    let stored_crc = read_u32(bytes, body_end)?;
    if stored_crc != fg_native::crc32c(&bytes[..body_end]) {
        return Err(format!("{label} CRC32C mismatch"));
    }
    Ok(body_end)
}

pub(crate) fn normalize_safe_rel_path(raw: &str, label: &str) -> io::Result<String> {
    if raw.contains('\\') || raw.contains(':') || raw.contains('\0') {
        return Err(disallowed_rel_path_err(raw, label));
    }
    fg_core::validate_repo_relative_path(raw).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("disallowed {label} path '{raw}': {err}"),
        )
    })?;
    let trimmed = raw.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed
            .split('/')
            .any(|segment| matches!(segment, ".git" | ".taxis"))
    {
        return Err(disallowed_rel_path_err(raw, label));
    }
    Ok(trimmed.to_owned())
}

#[cold]
fn disallowed_rel_path_err(raw: &str, label: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("disallowed {label} path '{raw}'"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_crc32c_frame_checks_magic_version_and_checksum() {
        let mut frame = Vec::new();
        frame.extend_from_slice(b"TXCV");
        frame.extend_from_slice(&1u16.to_le_bytes());
        frame.extend_from_slice(&[0u8; 4]);
        push_len_str(&mut frame, "alpha/beta");
        let crc = fg_native::crc32c(&frame);
        frame.extend_from_slice(&crc.to_le_bytes());

        let body_end = verify_crc32c_frame(&frame, *b"TXCV", 1, 10, "cache frame")
            .expect("valid frame should verify");
        let mut cursor = 10;
        assert_eq!(
            read_len_str(&frame[..body_end], &mut cursor, "entry").expect("read string"),
            "alpha/beta"
        );
        assert_eq!(cursor, body_end);

        let mut tampered = frame.clone();
        tampered[7] ^= 0xff;
        assert!(verify_crc32c_frame(&tampered, *b"TXCV", 1, 10, "cache frame").is_err());
    }

    #[test]
    fn normalize_safe_rel_path_rejects_escapes_and_metadata_segments() {
        assert_eq!(
            normalize_safe_rel_path("src/lib.rs", "overlay").expect("valid path"),
            "src/lib.rs"
        );
        assert!(normalize_safe_rel_path("./src/lib.rs", "overlay").is_err());
        assert!(normalize_safe_rel_path("../escape", "overlay").is_err());
        assert!(normalize_safe_rel_path(".git/config", "overlay").is_err());
        assert!(normalize_safe_rel_path("a/.taxis/x", "seed mount").is_err());
    }
}
