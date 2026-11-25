//! Module: fg-storage::env_seed::codec — Environment Seed Index Serialization & Path Validation
//! File Path: crates/fg-storage/src/env_seed/codec.rs
//! Architecture Role: Encodes/decodes the CRC32C-protected `TXES` v1 environment seed index
//!   and validates seed IDs, kinds, and repository-relative mount paths.

use std::fs;
use std::io;
use std::path::Path;

use crate::ephemeral_overlay::paths::{read_u16, read_u32, read_u64};

/// Container-relative directory storing shared environment seed payloads and index metadata.
pub const ENV_SEED_SUBDIR: &str = "cache/env-seeds";

const SEED_INDEX_MAGIC: [u8; 4] = *b"TXES";
const SEED_INDEX_VERSION: u16 = 1;
const HEADER_LEN: usize = 10;
const TRAILER_LEN: usize = 4;

/// Single shared dependency/build seed registered in `seeds.txm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvSeedRecord {
    pub seed_id: String,
    pub kind: String,
    pub lockfile_hash: String,
    pub default_mount_path: String,
    pub created_epoch: u64,
    pub total_bytes: u64,
}

/// Persisted list of shared environment seeds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvSeedIndex {
    pub records: Vec<EnvSeedRecord>,
}

/// Summary of mounting a seed into a linked worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOutcome {
    pub seed_id: String,
    pub mount_rel_path: String,
    pub method: String,
    pub payload_bytes: u64,
}

/// Doctor inspection summary for `cache/env-seeds`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvSeedHealthSummary {
    pub seed_count: usize,
    pub total_bytes: u64,
    pub missing_payloads: usize,
    pub index_corrupt: bool,
}

/// Summary returned after pruning one or all environment seeds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvSeedPruneReport {
    pub removed_seeds: usize,
    pub freed_bytes: u64,
}

impl EnvSeedIndex {
    /// Serializes the seed index with a trailing CRC32C checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(64 + self.records.len() * 128);
        buf.extend_from_slice(&SEED_INDEX_MAGIC);
        buf.extend_from_slice(&SEED_INDEX_VERSION.to_le_bytes());
        let count = u32::try_from(self.records.len()).unwrap_or(u32::MAX);
        buf.extend_from_slice(&count.to_le_bytes());
        for record in &self.records {
            push_len_str(&mut buf, &record.seed_id);
            push_len_str(&mut buf, &record.kind);
            push_len_str(&mut buf, &record.lockfile_hash);
            push_len_str(&mut buf, &record.default_mount_path);
            buf.extend_from_slice(&record.created_epoch.to_le_bytes());
            buf.extend_from_slice(&record.total_bytes.to_le_bytes());
        }
        let checksum = fg_native::crc32c(&buf);
        buf.extend_from_slice(&checksum.to_le_bytes());
        buf
    }

    /// Decodes and CRC32C-verifies raw `TXES` index bytes.
    pub fn decode_verified(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < HEADER_LEN + TRAILER_LEN {
            return Err("env seed index truncated".to_owned());
        }
        if bytes[0..4] != SEED_INDEX_MAGIC {
            return Err("env seed index magic mismatch (expected TXES)".to_owned());
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != SEED_INDEX_VERSION {
            return Err(format!("unsupported TXES version {version}"));
        }
        let body_end = bytes.len() - TRAILER_LEN;
        if read_u32(bytes, body_end)? != fg_native::crc32c(&bytes[..body_end]) {
            return Err("env seed index CRC32C mismatch".to_owned());
        }

        let count = read_u32(bytes, 6)? as usize;
        let mut cursor = HEADER_LEN;
        let mut records = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            records.push(decode_record(bytes, &mut cursor)?);
        }
        if cursor != body_end {
            return Err("trailing bytes before env seed index CRC32C".to_owned());
        }
        Ok(Self { records })
    }

    /// Reads `seeds.txm` or returns an empty index with corruption indicator if malformed.
    pub fn load_or_empty(path: &Path) -> io::Result<(Self, bool)> {
        match fs::read(path) {
            Ok(bytes) => match Self::decode_verified(&bytes) {
                Ok(parsed) => Ok((parsed, false)),
                Err(_) => Ok((Self::default(), true)),
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok((Self::default(), false)),
            Err(err) => Err(err),
        }
    }

    /// Atomically writes `seeds.txm`.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        let encoded = self.encode();
        fg_core::write_file_atomic(path, &encoded, false)
    }
}

/// Validates and normalizes a repository-relative seed mount path (e.g. `node_modules` or `target`).
pub fn normalize_seed_mount_rel(raw: &str) -> io::Result<String> {
    if raw.contains('\\') || raw.contains(':') || raw.contains('\0') {
        return Err(invalid_mount_err(raw));
    }
    if fg_core::validate_repo_relative_path(raw).is_err() {
        return Err(invalid_mount_err(raw));
    }
    let trimmed = raw.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed
            .split('/')
            .any(|seg| matches!(seg, ".git" | ".taxis"))
    {
        return Err(invalid_mount_err(raw));
    }
    Ok(trimmed.to_owned())
}

/// Validates a seed token (`seed_id` or `kind`) against safe filename grammar.
pub fn validate_seed_token(raw: &str, label: &str) -> io::Result<()> {
    if raw.is_empty()
        || raw.len() > 64
        || raw.contains("..")
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        return Err(invalid_token_err(label, raw));
    }
    Ok(())
}

fn push_len_str(buf: &mut Vec<u8>, text: &str) {
    let raw = text.as_bytes();
    let len = u16::try_from(raw.len()).unwrap_or(u16::MAX);
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&raw[..len as usize]);
}

fn decode_record(bytes: &[u8], cursor: &mut usize) -> Result<EnvSeedRecord, String> {
    let seed_id = read_len_str(bytes, cursor)?;
    let kind = read_len_str(bytes, cursor)?;
    let lockfile_hash = read_len_str(bytes, cursor)?;
    let default_mount_path = read_len_str(bytes, cursor)?;
    let created_epoch = read_u64(bytes, *cursor)?;
    *cursor += 8;
    let total_bytes = read_u64(bytes, *cursor)?;
    *cursor += 8;
    Ok(EnvSeedRecord {
        seed_id,
        kind,
        lockfile_hash,
        default_mount_path,
        created_epoch,
        total_bytes,
    })
}

fn read_len_str(bytes: &[u8], cursor: &mut usize) -> Result<String, String> {
    let len = read_u16(bytes, *cursor)? as usize;
    *cursor += 2;
    let slice = bytes
        .get(*cursor..*cursor + len)
        .ok_or_else(|| "truncated env seed string".to_owned())?;
    let text = std::str::from_utf8(slice).map_err(|_| "non-utf8 env seed string".to_owned())?;
    *cursor += len;
    Ok(text.to_owned())
}

#[cold]
fn invalid_mount_err(raw: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("unsafe seed mount path '{raw}'"),
    )
}

#[cold]
fn invalid_token_err(label: &str, raw: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("invalid env seed {label} '{raw}'"),
    )
}
