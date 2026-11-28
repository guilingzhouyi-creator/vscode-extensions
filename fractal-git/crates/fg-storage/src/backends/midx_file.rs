//! Module: fg-storage — Multi-Pack Index (MIDX) Reader
//! File Path: crates/fg-storage/src/backends/midx_file.rs
//! Architecture Role: Maps an object id to `(pack id, offset)` across every pack in the repository
//!   from a single file, so a lookup does not have to probe each `.idx` in turn.
//! Dependencies & Triggers: Loaded by the ODB router when `objects/pack/multi-pack-index` exists;
//!   absent files are a normal state, not an error.
//! Responsibilities: Parse the chunk directory, resolve pack names from `PNAM`, and index the
//!   `OOFF` table as 8-byte `(pack_id, offset)` pairs.
//! Exit Semantics & Design Rationale:
//!   - `OOFF` entries are 8 bytes: a 4-byte pack position followed by a 4-byte offset word. A reader
//!     that assumes a single 4-byte offset lands one object early on every entry after the first,
//!     which still produces corrupted offsets. The width is asserted against the chunk span in
//!     [`MultiPackIndex::parse`] so that mistake fails loudly instead of silently.
//!   - The large-offset table (`LOFF`) is optional. When the chunk is absent, a 32-bit offset equal
//!     to or above `0x8000_0000` is an error rather than a wrapped value.
//!   - Only hash version 1 (SHA-1) is accepted. A SHA-256 multi-pack index would yield 32-byte ids
//!     that this build's 20-byte [`Oid`] cannot hold; refusing is the only honest outcome.
//!
//! Domain Governance Rules: FGT-STO-001 (multi-pack index), FGT-COR-001, FGT-PRF-001.

use std::fs;
use std::path::Path;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use sha1::{Digest, Sha1};

use crate::backends::fanout::{
    binary_search_oid_table, fanout_range, read_be_u32, read_be_u64, FANOUT_BUCKETS, OID_LEN,
};

/// Magic at the head of a multi-pack-index file, ASCII `MIDX`.
const MIDX_MAGIC: [u8; 4] = *b"MIDX";

/// Multi-pack-index layout version this build understands.
const MIDX_VERSION: u8 = 1;

/// Hash version that means SHA-1.
const MIDX_HASH_SHA1: u8 = 1;

/// Byte length of one chunk-directory entry: 4-byte id plus 8-byte offset.
const CHUNK_ENTRY_LEN: usize = 12;

/// Byte length of the fixed header before the chunk directory.
const MIDX_HEADER_LEN: usize = 12;

/// Byte width of one `OOFF` entry: pack position plus offset word.
const OOFF_ENTRY_LEN: usize = 8;

/// High bit marking an offset word as an index into `LOFF`.
const LARGE_OFFSET_FLAG: u32 = 0x8000_0000;

/// Chunk identifiers this reader depends on.
const CHUNK_PNAM: [u8; 4] = *b"PNAM";
const CHUNK_OIDF: [u8; 4] = *b"OIDF";
const CHUNK_OIDL: [u8; 4] = *b"OIDL";
const CHUNK_OOFF: [u8; 4] = *b"OOFF";
const CHUNK_LOFF: [u8; 4] = *b"LOFF";

/// Where one object lives: which pack, and at what offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackLocation {
    /// Zero-based position of the pack inside the `PNAM` list.
    pub pack_id: u32,
    /// Byte offset of the object header inside that pack.
    pub offset: u64,
}

/// A parsed multi-pack index.
#[derive(Debug, Clone)]
pub struct MultiPackIndex {
    bytes: Vec<u8>,
    pack_names: Vec<String>,
    oid_fanout: usize,
    oid_lookup: usize,
    object_offset: usize,
    large_offset: Option<usize>,
    object_count: usize,
}

impl MultiPackIndex {
    /// Loads a multi-pack-index file with full trailing SHA-1 checksum verification.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] when the file cannot be read and
    /// [`FractalError::CorruptStore`] when its structure is invalid.
    pub fn load(path: impl AsRef<Path>) -> FractalResult<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        Self::parse_with_verify(bytes, path, true)
    }

    /// Loads a multi-pack-index file for read-only routing, verifying header and chunk table
    /// structural bounds while skipping the full-file trailing SHA-1 pass.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::Io`] or [`FractalError::CorruptStore`].
    pub fn load_fast(path: impl AsRef<Path>) -> FractalResult<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        Self::parse_with_verify(bytes, path, false)
    }

    /// Parses a multi-pack-index already in memory with full trailing SHA-1 verification.
    ///
    /// # Errors
    ///
    /// Returns [`FractalError::CorruptStore`] for a magic, version, or hash-version mismatch, a
    /// missing mandatory chunk, or an `OOFF` span that disagrees with the object count.
    pub fn parse(bytes: Vec<u8>, path: &Path) -> FractalResult<Self> {
        Self::parse_with_verify(bytes, path, true)
    }

    fn parse_with_verify(
        bytes: Vec<u8>,
        path: &Path,
        verify_checksum: bool,
    ) -> FractalResult<Self> {
        if bytes.len() < MIDX_HEADER_LEN + TRAILING_HASH_LEN {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' is {} bytes, shorter than its header and trailer",
                path.display(),
                bytes.len()
            )));
        }
        let payload_end = bytes.len() - TRAILING_HASH_LEN;
        if bytes[..4] != MIDX_MAGIC {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' has magic {:02x?}, expected MIDX",
                path.display(),
                &bytes[..4]
            )));
        }
        let version = bytes[4];
        if version != MIDX_VERSION {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' declares version {version}; this build reads {MIDX_VERSION}",
                path.display()
            )));
        }
        if bytes[5] != MIDX_HASH_SHA1 {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' declares hash version {}; only SHA-1 (1) is supported",
                path.display(),
                bytes[5]
            )));
        }
        if verify_checksum {
            let mut hasher = Sha1::new();
            hasher.update(&bytes[..payload_end]);
            let expected_checksum: [u8; TRAILING_HASH_LEN] = hasher.finalize().into();
            if bytes[payload_end..] != expected_checksum[..] {
                return Err(FractalError::CorruptStore(format!(
                    "multi-pack-index '{}' trailing SHA-1 checksum mismatch",
                    path.display()
                )));
            }
        }
        let chunk_count = usize::from(bytes[6]);
        let table_span = chunk_count.checked_mul(CHUNK_ENTRY_LEN).ok_or_else(|| {
            FractalError::CorruptStore(format!(
                "multi-pack-index '{}' chunk table size overflow",
                path.display()
            ))
        })?;
        let table_end = MIDX_HEADER_LEN.checked_add(table_span).ok_or_else(|| {
            FractalError::CorruptStore(format!(
                "multi-pack-index '{}' chunk table end overflow",
                path.display()
            ))
        })?;
        if table_end > payload_end {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' declares {chunk_count} chunks but is only {} bytes",
                path.display(),
                bytes.len()
            )));
        }

        let mut pnam = None;
        let mut oidf = None;
        let mut oidl = None;
        let mut ooff = None;
        let mut loff = None;
        let mut pnam_idx = None;
        let mut ooff_idx = None;
        let mut chunk_offsets: Vec<usize> = Vec::with_capacity(chunk_count.saturating_add(1));
        for index in 0..chunk_count {
            let base = MIDX_HEADER_LEN + index * CHUNK_ENTRY_LEN;
            let id = [
                bytes[base],
                bytes[base + 1],
                bytes[base + 2],
                bytes[base + 3],
            ];
            let raw_offset = read_be_u64(&bytes, base + 4);
            let offset = usize::try_from(raw_offset).map_err(|_| {
                FractalError::CorruptStore(format!(
                    "multi-pack-index '{}' chunk offset {raw_offset} overflows usize",
                    path.display()
                ))
            })?;
            if offset > payload_end {
                return Err(FractalError::CorruptStore(format!(
                    "multi-pack-index '{}' chunk offset {offset} exceeds payload length {payload_end}",
                    path.display()
                )));
            }
            chunk_offsets.push(offset);
            match id {
                CHUNK_PNAM => {
                    pnam = Some(offset);
                    pnam_idx = Some(index);
                }
                CHUNK_OIDF => oidf = Some(offset),
                CHUNK_OIDL => oidl = Some(offset),
                CHUNK_OOFF => {
                    ooff = Some(offset);
                    ooff_idx = Some(index);
                }
                CHUNK_LOFF => loff = Some(offset),
                _ => {}
            }
        }

        let min_chunk_offset = chunk_offsets.iter().copied().min().unwrap_or(payload_end);
        if let Some(term_end) = table_end.checked_add(CHUNK_ENTRY_LEN) {
            if term_end <= payload_end
                && min_chunk_offset >= term_end
                && bytes.get(table_end..table_end + 4) == Some(&[0u8; 4][..])
            {
                let raw_term = read_be_u64(&bytes, table_end + 4);
                let term_offset = usize::try_from(raw_term).map_err(|_| {
                    FractalError::CorruptStore(format!(
                        "multi-pack-index '{}' terminator offset {raw_term} overflows usize",
                        path.display()
                    ))
                })?;
                if term_offset > payload_end {
                    return Err(FractalError::CorruptStore(format!(
                        "multi-pack-index '{}' terminator offset {term_offset} exceeds payload length {payload_end}",
                        path.display()
                    )));
                }
                chunk_offsets.push(term_offset);
            }
        }

        let (Some(pnam), Some(oidf), Some(oidl), Some(ooff)) = (pnam, oidf, oidl, ooff) else {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' is missing one of the PNAM/OIDF/OIDL/OOFF chunks",
                path.display()
            )));
        };

        let oidf_end = oidf
            .checked_add(FANOUT_BUCKETS * 4)
            .ok_or_else(|| FractalError::CorruptStore("MIDX OIDF offset overflow".to_string()))?;
        if oidf_end > payload_end {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' OIDF chunk exceeds payload bounds",
                path.display()
            )));
        }
        let object_count = read_be_u32(&bytes, oidf + (FANOUT_BUCKETS - 1) * 4) as usize;
        let oidl_span = object_count
            .checked_mul(OID_LEN)
            .ok_or_else(|| FractalError::CorruptStore("MIDX OIDL span overflow".to_string()))?;
        let oidl_end = oidl
            .checked_add(oidl_span)
            .ok_or_else(|| FractalError::CorruptStore("MIDX OIDL end overflow".to_string()))?;
        if oidl_end > payload_end {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' OIDL chunk exceeds payload bounds",
                path.display()
            )));
        }

        let expected_span = object_count
            .checked_mul(OOFF_ENTRY_LEN)
            .ok_or_else(|| FractalError::CorruptStore("MIDX OOFF span overflow".to_string()))?;
        let ooff_end = ooff
            .checked_add(expected_span)
            .ok_or_else(|| FractalError::CorruptStore("MIDX OOFF end overflow".to_string()))?;
        if ooff_end > payload_end {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' OOFF chunk exceeds payload bounds",
                path.display()
            )));
        }
        let next_after_ooff = chunk_offsets
            .iter()
            .enumerate()
            .filter(|&(idx, &off)| Some(idx) != ooff_idx && off >= ooff)
            .map(|(_, &off)| off)
            .min()
            .unwrap_or(payload_end);
        let actual_span = next_after_ooff.saturating_sub(ooff);
        if actual_span != expected_span {
            return Err(FractalError::CorruptStore(format!(
                "multi-pack-index '{}' OOFF span is {actual_span} bytes for {object_count} objects; \
                 expected {expected_span} (8 bytes per entry)",
                path.display()
            )));
        }

        let pnam_end = chunk_offsets
            .iter()
            .enumerate()
            .filter(|&(idx, &off)| Some(idx) != pnam_idx && off >= pnam)
            .map(|(_, &off)| off)
            .min()
            .unwrap_or(payload_end);
        let pack_names = read_pack_names(&bytes[..pnam_end], pnam);
        Ok(Self {
            bytes,
            pack_names,
            oid_fanout: oidf,
            oid_lookup: oidl,
            object_offset: ooff,
            large_offset: loff,
            object_count,
        })
    }

    /// Pack file names, in the order `OOFF` pack positions refer to.
    pub fn pack_names(&self) -> &[String] {
        &self.pack_names
    }

    /// Number of objects the index lists.
    pub fn object_count(&self) -> usize {
        self.object_count
    }

    /// Returns where `oid` lives, or `None` when the id is absent.
    pub fn lookup(&self, oid: &Oid) -> Option<PackLocation> {
        let payload_end = self.bytes.len().checked_sub(TRAILING_HASH_LEN)?;
        let target = oid.as_bytes();
        let (low, high) = fanout_range(&self.bytes, self.oid_fanout, target[0]);
        let index =
            binary_search_oid_table(&self.bytes, self.oid_lookup, OID_LEN, low, high, target)?;
        if index >= self.object_count {
            return None;
        }
        let base = self
            .object_offset
            .checked_add(index.checked_mul(OOFF_ENTRY_LEN)?)?;
        let base_end = base.checked_add(OOFF_ENTRY_LEN)?;
        if base_end > payload_end {
            return None;
        }
        let pack_id = read_be_u32(&self.bytes, base);
        let word = read_be_u32(&self.bytes, base + 4);
        let offset = if word & LARGE_OFFSET_FLAG == 0 {
            u64::from(word)
        } else {
            let slot = (word & !LARGE_OFFSET_FLAG) as usize;
            let table = self.large_offset?;
            let entry_offset = table.checked_add(slot.checked_mul(8)?)?;
            let entry_end = entry_offset.checked_add(8)?;
            if entry_end > payload_end {
                return None;
            }
            read_be_u64(&self.bytes, entry_offset)
        };
        Some(PackLocation { pack_id, offset })
    }

    /// Returns the object id stored at `index`.
    pub fn oid_at(&self, index: usize) -> Option<Oid> {
        if index >= self.object_count {
            return None;
        }
        let start = self.oid_lookup.checked_add(index.checked_mul(OID_LEN)?)?;
        let end = start.checked_add(OID_LEN)?;
        let slice = self.bytes.get(start..end)?;
        let mut raw = [0u8; OID_LEN];
        raw.copy_from_slice(slice);
        Some(Oid::from_bytes(raw))
    }

    /// Generates and writes a multi-pack index file from all `pack-*.idx` files in `pack_dir`.
    pub fn write_midx(pack_dir: &Path) -> FractalResult<std::path::PathBuf> {
        super::midx_writer::MidxWriter::write_midx(pack_dir)
    }
}

/// Byte length of the trailing hash after the last chunk.
const TRAILING_HASH_LEN: usize = 20;

/// Splits the NUL-terminated `PNAM` chunk into pack file names.
fn read_pack_names(bytes: &[u8], start: usize) -> Vec<String> {
    let mut names = Vec::new();
    let Some(region) = bytes.get(start..) else {
        return names;
    };
    let mut cursor = 0usize;
    while cursor < region.len() && region[cursor] != 0 {
        let Some(terminator) = region[cursor..].iter().position(|byte| *byte == 0) else {
            break;
        };
        let end = cursor + terminator;
        names.push(String::from_utf8_lossy(&region[cursor..end]).into_owned());
        cursor = end + 1;
    }
    names
}

/// Builds a synthetic multi-pack index holding two objects in one pack.
#[cfg(test)]
mod tests {
    use super::{MultiPackIndex, CHUNK_ENTRY_LEN, MIDX_HEADER_LEN, OID_LEN};
    use fg_core::models::Oid;
    use std::path::Path;

    fn build_midx(first: &Oid, second: &Oid) -> Vec<u8> {
        let mut pnam = Vec::new();
        pnam.extend_from_slice(b"pack-a.idx\0");
        let pnam_len = pnam.len();
        // Align OIDF to 8 bytes, then OIDL, then OOFF.
        let pnam_start = MIDX_HEADER_LEN + 4 * CHUNK_ENTRY_LEN;
        let oidf_start = pnam_start + pnam_len;
        let oidf_len = 256 * 4;
        let oidl_start = oidf_start + oidf_len;
        let oidl_len = 2 * OID_LEN;
        let ooff_start = oidl_start + oidl_len;

        let mut out = Vec::new();
        out.extend_from_slice(b"MIDX");
        out.push(1);
        out.push(1);
        out.push(4);
        out.push(0);
        out.extend_from_slice(&1u32.to_be_bytes());
        for (id, offset) in [
            (*b"PNAM", pnam_start as u64),
            (*b"OIDF", oidf_start as u64),
            (*b"OIDL", oidl_start as u64),
            (*b"OOFF", ooff_start as u64),
        ] {
            out.extend_from_slice(&id);
            out.extend_from_slice(&offset.to_be_bytes());
        }
        out.extend_from_slice(&pnam);
        for bucket in 0..256usize {
            let value = if bucket < 0x01 {
                0
            } else if bucket < 0x02 {
                1
            } else {
                2
            };
            out.extend_from_slice(&(value as u32).to_be_bytes());
        }
        out.extend_from_slice(first.as_bytes());
        out.extend_from_slice(second.as_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&1200u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&4096u32.to_be_bytes());
        append_sha1(&mut out);
        out
    }

    fn append_sha1(buf: &mut Vec<u8>) {
        use sha1::{Digest, Sha1};
        let mut hasher = Sha1::new();
        hasher.update(buf.as_slice());
        let sum: [u8; 20] = hasher.finalize().into();
        buf.extend_from_slice(&sum);
    }

    #[test]
    fn resolves_both_objects_to_pack_and_offset() {
        let first = Oid::from_bytes([0x01; OID_LEN]);
        let second = Oid::from_bytes([0x02; OID_LEN]);
        let bytes = build_midx(&first, &second);
        let midx = MultiPackIndex::parse(bytes, Path::new("multi-pack-index")).expect("parse");
        assert_eq!(midx.object_count(), 2);
        assert_eq!(midx.pack_names(), &["pack-a.idx".to_string()]);
        let first_at = midx.lookup(&first).expect("first");
        assert_eq!((first_at.pack_id, first_at.offset), (0, 1200));
        let second_at = midx.lookup(&second).expect("second");
        assert_eq!((second_at.pack_id, second_at.offset), (0, 4096));
    }

    #[test]
    fn reports_absence_for_an_unlisted_id() {
        let bytes = build_midx(
            &Oid::from_bytes([0x01; OID_LEN]),
            &Oid::from_bytes([0x02; OID_LEN]),
        );
        let midx = MultiPackIndex::parse(bytes, Path::new("multi-pack-index")).expect("parse");
        assert_eq!(midx.lookup(&Oid::from_bytes([0x09; OID_LEN])), None);
    }

    #[test]
    fn rejects_a_wrong_magic() {
        let mut bytes = build_midx(
            &Oid::from_bytes([0x01; OID_LEN]),
            &Oid::from_bytes([0x02; OID_LEN]),
        );
        bytes[..4].copy_from_slice(b"NOPE");
        assert!(MultiPackIndex::parse(bytes, Path::new("multi-pack-index")).is_err());
    }

    #[test]
    fn rejects_a_sha256_hash_version() {
        let mut bytes = build_midx(
            &Oid::from_bytes([0x01; OID_LEN]),
            &Oid::from_bytes([0x02; OID_LEN]),
        );
        bytes[5] = 2;
        assert!(MultiPackIndex::parse(bytes, Path::new("multi-pack-index")).is_err());
    }

    #[test]
    fn rejects_out_of_bounds_chunk_offset() {
        let mut bytes = build_midx(
            &Oid::from_bytes([0x01; OID_LEN]),
            &Oid::from_bytes([0x02; OID_LEN]),
        );
        // Forge OIDL chunk offset past EOF.
        let oidl_offset_pos = MIDX_HEADER_LEN + 2 * CHUNK_ENTRY_LEN + 4;
        bytes[oidl_offset_pos..oidl_offset_pos + 8].copy_from_slice(&u64::MAX.to_be_bytes());
        assert!(MultiPackIndex::parse(bytes, Path::new("multi-pack-index")).is_err());
    }

    #[test]
    fn accepts_ooff_followed_by_ridx_chunk_and_rejects_mismatched_span() {
        let first = Oid::from_bytes([0x01; OID_LEN]);
        let second = Oid::from_bytes([0x02; OID_LEN]);
        let mut pnam = b"pack-a.idx\0".to_vec();
        while !pnam.len().is_multiple_of(4) {
            pnam.push(0);
        }

        let pnam_start = MIDX_HEADER_LEN + 6 * CHUNK_ENTRY_LEN;
        let oidf_start = pnam_start + pnam.len();
        let oidl_start = oidf_start + 256 * 4;
        let ooff_start = oidl_start + 2 * OID_LEN;
        let ridx_start = ooff_start + 2 * 8;
        let payload_end = ridx_start + 8;

        let build_with_ridx = |ridx_table_offset: u64| -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(b"MIDX");
            out.push(1);
            out.push(1);
            out.push(5);
            out.push(0);
            out.extend_from_slice(&1u32.to_be_bytes());
            for (id, offset) in [
                (*b"PNAM", pnam_start as u64),
                (*b"OIDF", oidf_start as u64),
                (*b"OIDL", oidl_start as u64),
                (*b"OOFF", ooff_start as u64),
                (*b"RIDX", ridx_table_offset),
                ([0u8; 4], payload_end as u64),
            ] {
                out.extend_from_slice(&id);
                out.extend_from_slice(&offset.to_be_bytes());
            }
            out.extend_from_slice(&pnam);
            for bucket in 0..256usize {
                let value = if bucket < 0x01 {
                    0
                } else if bucket < 0x02 {
                    1
                } else {
                    2
                };
                out.extend_from_slice(&(value as u32).to_be_bytes());
            }
            out.extend_from_slice(first.as_bytes());
            out.extend_from_slice(second.as_bytes());
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&1200u32.to_be_bytes());
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&4096u32.to_be_bytes());
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&1u32.to_be_bytes());
            append_sha1(&mut out);
            out
        };

        let valid = build_with_ridx(ridx_start as u64);
        let midx = MultiPackIndex::parse(valid, Path::new("multi-pack-index"))
            .expect("MIDX with trailing RIDX chunk must parse");
        assert_eq!(midx.lookup(&first).expect("first").offset, 1200);
        assert_eq!(midx.lookup(&second).expect("second").offset, 4096);

        // Shifting RIDX offset inward makes OOFF span shorter than expected.
        let invalid = build_with_ridx((ridx_start - 4) as u64);
        assert!(MultiPackIndex::parse(invalid, Path::new("multi-pack-index")).is_err());
    }

    #[test]
    fn rejects_corrupt_trailing_sha1_checksum() {
        let mut bytes = build_midx(
            &Oid::from_bytes([0x01; OID_LEN]),
            &Oid::from_bytes([0x02; OID_LEN]),
        );
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        assert!(MultiPackIndex::parse(bytes, Path::new("multi-pack-index")).is_err());
    }
}
