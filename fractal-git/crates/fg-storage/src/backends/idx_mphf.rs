//! Module: fg-storage::backends::idx_mphf — O(1) PtrHash Sidecar (`.txmph`) for Git Pack Indexes
//! File Path: crates/fg-storage/src/backends/idx_mphf.rs
//! Architecture Role: Persists a CRC32C-verified static Minimal Perfect Hash sidecar alongside
//!   `.idx` files so 20-byte SHA-1 object lookups resolve in O(1) without fanout/binary-search
//!   branch mispredictions, while preserving strict exact-OID verification.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-STO-001.

use std::path::{Path, PathBuf};

use fg_algorithms::PtrHashMphf;
use fg_core::crc32c;
use fg_core::error::{FractalError, FractalResult};
use fg_core::fs_atomic::write_file_atomic;

/// Magic header for `.txmph` pack-index MPHF sidecar files (`TXMH`).
pub const TXMPH_MAGIC: [u8; 4] = *b"TXMH";
/// Current `.txmph` on-disk sidecar format version.
pub const TXMPH_VERSION: u16 = 1;

const HEADER_LEN: usize = 14;
const TRAILER_LEN: usize = 4;

/// Resolves `<pack>.txmph` from `<pack>.idx`.
#[must_use]
pub fn idx_mphf_path(idx_path: &Path) -> PathBuf {
    let mut name = idx_path
        .file_name()
        .map_or_else(|| "pack".to_owned(), |n| n.to_string_lossy().into_owned());
    if let Some(stem) = name.strip_suffix(".idx") {
        name = format!("{stem}.txmph");
    } else {
        name.push_str(".txmph");
    }
    match idx_path.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Mixes a 20-byte SHA-1 digest into a 64-bit lookup key for [`PtrHashMphf`].
#[inline]
#[must_use]
pub fn oid_key64(raw: &[u8]) -> u64 {
    if raw.len() < 20 {
        return 0;
    }
    let a = u64::from_le_bytes([
        raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
    ]);
    let b = u64::from_le_bytes([
        raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15],
    ]);
    let c = u64::from(u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]));
    a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(17)
        ^ c.wrapping_mul(0xBF58_476D_1CE4_E5B9).rotate_left(41)
}

/// CRC32C-verified static MPHF sidecar paired with a specific `.idx` byte stream.
#[derive(Debug, Clone)]
pub struct PackIdxMphfSidecar {
    idx_crc: u32,
    object_count: u32,
    mphf: PtrHashMphf,
    slot_to_idx: Vec<u32>,
}

impl PackIdxMphfSidecar {
    /// Builds a sidecar from sorted `.idx` OID slices, returning `None` if 64-bit keys collide.
    #[must_use]
    pub fn build_from_oids<'a, F>(spec: (u32, usize), mut oid_at: F) -> Option<Self>
    where
        F: FnMut(usize) -> Option<&'a [u8]>,
    {
        let (idx_crc, object_count) = spec;
        let obj_count_u32 = u32::try_from(object_count).ok()?;
        let mut keys = Vec::with_capacity(object_count);
        for idx in 0..object_count {
            let slice = oid_at(idx)?;
            keys.push(oid_key64(slice));
        }
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|w| w[0] == w[1]) {
            return None;
        }
        let mphf = PtrHashMphf::build(&keys)?;
        let mut slot_to_idx = vec![0u32; object_count];
        for (obj_idx, &key) in keys.iter().enumerate() {
            let slot = mphf.lookup(key);
            if slot >= slot_to_idx.len() {
                return None;
            }
            slot_to_idx[slot] = obj_idx as u32;
        }
        Some(Self {
            idx_crc,
            object_count: obj_count_u32,
            mphf,
            slot_to_idx,
        })
    }

    /// Returns the CRC32C of the `.idx` payload this sidecar was built from.
    #[inline]
    #[must_use]
    pub const fn idx_crc(&self) -> u32 {
        self.idx_crc
    }

    /// Resolves `target` OID bytes to the exact `.idx` object index in O(1), verifying full OID match.
    #[inline]
    #[must_use]
    pub fn lookup_oid_index<'a, F>(&self, target: &[u8], oid_at: F) -> Option<usize>
    where
        F: FnOnce(usize) -> Option<&'a [u8]>,
    {
        if self.object_count == 0 {
            return None;
        }
        let slot = self.mphf.lookup(oid_key64(target));
        let idx_pos = *self.slot_to_idx.get(slot)? as usize;
        if oid_at(idx_pos)? == target {
            Some(idx_pos)
        } else {
            None
        }
    }

    /// Encodes the sidecar into a CRC32C-sealed `.txmph` byte payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mphf_bytes = self.mphf.to_bytes();
        let total = HEADER_LEN + 4 + mphf_bytes.len() + self.slot_to_idx.len() * 4 + TRAILER_LEN;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&TXMPH_MAGIC);
        out.extend_from_slice(&TXMPH_VERSION.to_le_bytes());
        out.extend_from_slice(&self.idx_crc.to_le_bytes());
        out.extend_from_slice(&self.object_count.to_le_bytes());
        out.extend_from_slice(&(mphf_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&mphf_bytes);
        for &idx in &self.slot_to_idx {
            out.extend_from_slice(&idx.to_le_bytes());
        }
        let crc = crc32c(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    /// Decodes a `.txmph` payload only when CRC32C and `expected_idx_crc` both match.
    #[must_use]
    pub fn from_bytes(raw: &[u8], expected_idx_crc: u32) -> Option<Self> {
        if raw.len() < HEADER_LEN + 4 + TRAILER_LEN || raw[0..4] != TXMPH_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        if version != TXMPH_VERSION {
            return None;
        }
        let body = &raw[..raw.len() - TRAILER_LEN];
        let stored_crc = u32::from_le_bytes([
            raw[raw.len() - 4],
            raw[raw.len() - 3],
            raw[raw.len() - 2],
            raw[raw.len() - 1],
        ]);
        if crc32c(body) != stored_crc {
            return None;
        }
        let idx_crc = u32::from_le_bytes([body[6], body[7], body[8], body[9]]);
        if idx_crc != expected_idx_crc {
            return None;
        }
        let object_count = u32::from_le_bytes([body[10], body[11], body[12], body[13]]);
        let mphf_len = u32::from_le_bytes([body[14], body[15], body[16], body[17]]) as usize;
        let mphf_end = 18usize.checked_add(mphf_len)?;
        let mphf = PtrHashMphf::from_bytes(body.get(18..mphf_end)?)?;
        let obj_usize = object_count as usize;
        if mphf.len() != obj_usize {
            return None;
        }
        let slots_raw = body.get(mphf_end..)?;
        if slots_raw.len() != obj_usize.checked_mul(4)? {
            return None;
        }
        let mut slot_to_idx = Vec::with_capacity(obj_usize);
        for &chunk in slots_raw.as_chunks::<4>().0 {
            let idx = u32::from_le_bytes(chunk);
            if idx >= object_count {
                return None;
            }
            slot_to_idx.push(idx);
        }
        Some(Self {
            idx_crc,
            object_count,
            mphf,
            slot_to_idx,
        })
    }

    /// Best-effort load of matching `.txmph` beside `idx_path`.
    #[must_use]
    pub fn load_for_idx(idx_path: &Path, expected_idx_crc: u32) -> Option<Self> {
        let sidecar_path = idx_mphf_path(idx_path);
        let raw = std::fs::read(sidecar_path).ok()?;
        Self::from_bytes(&raw, expected_idx_crc)
    }

    /// Atomically persists this sidecar beside `idx_path`.
    ///
    /// # Errors
    ///
    /// Propagates filesystem write/rename failures.
    pub fn save_atomic(&self, idx_path: &Path) -> FractalResult<PathBuf> {
        let sidecar_path = idx_mphf_path(idx_path);
        let bytes = self.to_bytes();
        write_file_atomic(&sidecar_path, &bytes, false).map_err(FractalError::Io)?;
        Ok(sidecar_path)
    }
}

#[cfg(test)]
#[path = "idx_mphf_tests.rs"]
mod tests;
