//! Module: fg-storage — Multi-Pack Index (MIDX) Writer
//! File Path: crates/fg-storage/src/backends/midx_writer.rs
//! Architecture Role: Generates canonical Multi-Pack Index (`multi-pack-index`) files
//!   spanning multiple `.idx` and `.pack` files in a Git object directory.
//! Dependencies & Triggers: Consumed by `MultiPackIndex::write_midx`, `taxis multi-pack-index write`,
//!   and `taxis maintenance run`.
//! Responsibilities: Aggregate object offsets across all packfiles, format chunks (`PNAM`, `OIDF`,
//!   `OIDL`, `OOFF`), compute trailing SHA-1 checksum, and write atomically.
//! Exit Semantics & Design Rationale:
//!   - Accurately sorts pack stems and object IDs to ensure O(log N) fanout binary search.
//!   - Employs temporary file creation followed by atomic rename to guarantee crash consistency.
//!
//! Domain Governance Rules: FGT-STO-001 (multi-pack index write), FGT-COR-001, FGT-PRF-001.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::Oid;
use fg_core::write_file_atomic;
use sha1::Digest;

use super::fanout::{FANOUT_BUCKETS, OID_LEN};

/// Magic header bytes for Git Multi-Pack Index: `MIDX`.
const MIDX_MAGIC: [u8; 4] = *b"MIDX";

/// MIDX format version 1.
const MIDX_VERSION: u8 = 1;

/// Hash version 1 (SHA-1).
const MIDX_HASH_SHA1: u8 = 1;

/// Byte length of one chunk-directory entry: 4-byte id plus 8-byte offset.
const CHUNK_ENTRY_LEN: usize = 12;

/// Byte length of the fixed header before the chunk directory.
const MIDX_HEADER_LEN: usize = 12;

/// Chunk identifiers written by this builder.
const CHUNK_PNAM: [u8; 4] = *b"PNAM";
const CHUNK_OIDF: [u8; 4] = *b"OIDF";
const CHUNK_OIDL: [u8; 4] = *b"OIDL";
const CHUNK_OOFF: [u8; 4] = *b"OOFF";
const CHUNK_LOFF: [u8; 4] = *b"LOFF";
const LARGE_OFFSET_LIMIT: u64 = 0x7fff_ffff;
const LARGE_OFFSET_FLAG: u32 = 0x8000_0000;

/// Multi-pack index writer.
pub struct MidxWriter;

fn push_pack_stem(out: &mut Vec<String>, stem: &str) {
    out.push(stem.to_owned());
}

impl MidxWriter {
    /// Generates and writes a multi-pack index file from all `pack-*.idx` files in `pack_dir`.
    pub fn write_midx(pack_dir: &Path) -> FractalResult<PathBuf> {
        let mut idx_stems = Vec::new();
        let mut name_buf = String::with_capacity(64);
        if let Ok(entries) = fs::read_dir(pack_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    name_buf.clear();
                    name_buf.push_str(stem);
                    name_buf.push_str(".pack");
                    if stem.starts_with("pack-")
                        && path.extension().and_then(|ext| ext.to_str()) == Some("idx")
                        && pack_dir.join(&name_buf).is_file()
                    {
                        push_pack_stem(&mut idx_stems, stem);
                    }
                }
            }
        }
        idx_stems.sort();

        if idx_stems.is_empty() {
            return Err(FractalError::CorruptStore(format!(
                "no pack files found in '{}' to create multi-pack index",
                pack_dir.display()
            )));
        }

        let mut pnam_bytes = Vec::new();
        let mut object_map: BTreeMap<Oid, (u32, u64)> = BTreeMap::new();
        let mut idx_filename = String::with_capacity(64);

        for (pack_idx, stem) in idx_stems.iter().enumerate() {
            let pack_idx_u32 = u32::try_from(pack_idx).map_err(|_| {
                FractalError::CorruptStore(format!(
                    "pack index {pack_idx} exceeds u32::MAX in multi-pack index"
                ))
            })?;
            idx_filename.clear();
            idx_filename.push_str(stem);
            idx_filename.push_str(".idx");
            pnam_bytes.extend_from_slice(idx_filename.as_bytes());
            pnam_bytes.push(0);

            let idx_path = pack_dir.join(&idx_filename);
            let idx_file = super::idx_file::PackIndex::load(&idx_path)?;
            for i in 0..idx_file.object_count() {
                if let Some(oid) = idx_file.oid_at(i) {
                    let offset = idx_file.offset_at(i);
                    object_map.entry(oid).or_insert((pack_idx_u32, offset));
                }
            }
        }
        while pnam_bytes.len() % 4 != 0 {
            pnam_bytes.push(0);
        }

        let pack_count = u32::try_from(idx_stems.len()).map_err(|_| {
            FractalError::CorruptStore("pack count exceeds u32::MAX in multi-pack index".into())
        })?;
        let total_objects = object_map.len();
        let large_offsets_count = object_map
            .values()
            .filter(|&&(_, offset)| offset > LARGE_OFFSET_LIMIT)
            .count();
        if large_offsets_count >= LARGE_OFFSET_FLAG as usize {
            return Err(FractalError::CorruptStore(
                "MIDX large offset table index overflows 31-bit slot".to_string(),
            ));
        }
        let needs_loff = large_offsets_count > 0;
        let chunk_count = if needs_loff { 5usize } else { 4usize };

        let pnam_len = pnam_bytes.len();
        let pnam_start = MIDX_HEADER_LEN + (chunk_count + 1) * CHUNK_ENTRY_LEN;

        let oidf_start = pnam_start + pnam_len;
        let oidf_len = FANOUT_BUCKETS * 4;

        let oidl_start = oidf_start + oidf_len;
        let oidl_len = total_objects * OID_LEN;

        let ooff_start = oidl_start + oidl_len;
        let loff_start = ooff_start + total_objects * 8;
        let payload_end = loff_start + large_offsets_count * 8;

        let mut header_and_chunks = Vec::with_capacity(payload_end + 20);
        header_and_chunks.extend_from_slice(&MIDX_MAGIC);
        header_and_chunks.push(MIDX_VERSION);
        header_and_chunks.push(MIDX_HASH_SHA1);
        header_and_chunks.push(chunk_count as u8);
        header_and_chunks.push(0);
        header_and_chunks.extend_from_slice(&pack_count.to_be_bytes());

        for &(id, offset) in &[
            (CHUNK_PNAM, pnam_start as u64),
            (CHUNK_OIDF, oidf_start as u64),
            (CHUNK_OIDL, oidl_start as u64),
            (CHUNK_OOFF, ooff_start as u64),
        ] {
            header_and_chunks.extend_from_slice(&id);
            header_and_chunks.extend_from_slice(&offset.to_be_bytes());
        }
        if needs_loff {
            header_and_chunks.extend_from_slice(&CHUNK_LOFF);
            header_and_chunks.extend_from_slice(&(loff_start as u64).to_be_bytes());
        }
        header_and_chunks.extend_from_slice(&[0u8; 4]);
        header_and_chunks.extend_from_slice(&(payload_end as u64).to_be_bytes());

        header_and_chunks.extend_from_slice(&pnam_bytes);

        let mut fanout_counts = [0u32; FANOUT_BUCKETS];
        for oid in object_map.keys() {
            let bucket = oid.as_bytes()[0] as usize;
            fanout_counts[bucket] += 1;
        }
        let mut cumulative = 0u32;
        for count in &mut fanout_counts {
            cumulative += *count;
            *count = cumulative;
            header_and_chunks.extend_from_slice(&count.to_be_bytes());
        }

        for oid in object_map.keys() {
            header_and_chunks.extend_from_slice(oid.as_bytes());
        }

        let mut loff_offsets: Vec<u64> = Vec::with_capacity(large_offsets_count);
        for &(pack_id, offset) in object_map.values() {
            let offset_word = if offset > LARGE_OFFSET_LIMIT {
                let slot = u32::try_from(loff_offsets.len()).map_err(|_| {
                    FractalError::CorruptStore("MIDX LOFF slot index overflows u32".into())
                })?;
                loff_offsets.push(offset);
                LARGE_OFFSET_FLAG | slot
            } else {
                offset as u32
            };
            header_and_chunks.extend_from_slice(&pack_id.to_be_bytes());
            header_and_chunks.extend_from_slice(&offset_word.to_be_bytes());
        }
        for large_offset in loff_offsets {
            header_and_chunks.extend_from_slice(&large_offset.to_be_bytes());
        }

        let mut hasher = sha1::Sha1::new();
        hasher.update(&header_and_chunks);
        let checksum = hasher.finalize();
        header_and_chunks.extend_from_slice(&checksum);

        let midx_path = pack_dir.join("multi-pack-index");
        write_file_atomic(&midx_path, &header_and_chunks, true)?;

        Ok(midx_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MultiPackIndex;

    fn test_temp_dir(prefix: &str) -> tempfile::TempDir {
        let base = std::env::current_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join("target")
            .join("test_tmp");
        let _ = std::fs::create_dir_all(&base);
        tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(&base)
            .or_else(|_| tempfile::tempdir())
            .expect("create test tempdir")
    }

    #[test]
    fn test_write_midx_and_load() {
        let temp_dir = test_temp_dir("midx_test");
        let pack_dir = temp_dir.path();

        let oid1 = Oid::from_bytes([0x10; 20]);
        let oid2 = Oid::from_bytes([0x20; 20]);

        let entries = vec![
            crate::backends::pack_writer::PackEntryMeta {
                oid: oid1,
                crc32: 0,
                offset: 100,
            },
            crate::backends::pack_writer::PackEntryMeta {
                oid: oid2,
                crc32: 0,
                offset: 500,
            },
        ];
        let idx_path = pack_dir.join("pack-test1.idx");
        let pack_path = pack_dir.join("pack-test1.pack");
        std::fs::write(&pack_path, b"FAKE_PACK_CONTENT").expect("write pack");
        let idx_file = std::fs::File::create(&idx_path).expect("create idx");
        crate::backends::idx_writer::IdxWriter::write_idx(entries, &Oid::ZERO, idx_file)
            .expect("write_idx");

        let midx_path = MidxWriter::write_midx(pack_dir).expect("write_midx");
        assert!(midx_path.is_file());

        let midx = MultiPackIndex::load(&midx_path).expect("load midx");
        assert_eq!(midx.object_count(), 2);
        let loc1 = midx.lookup(&oid1).expect("lookup oid1");
        assert_eq!(loc1.offset, 100);
        let loc2 = midx.lookup(&oid2).expect("lookup oid2");
        assert_eq!(loc2.offset, 500);
    }

    #[test]
    fn writes_and_reads_loff_chunk_for_offsets_above_2gib() {
        let temp_dir = test_temp_dir("midx_large_off");
        let pack_dir = temp_dir.path();

        let small_oid = Oid::from_bytes([0x11; 20]);
        let large_oid_1 = Oid::from_bytes([0x33; 20]);
        let large_oid_2 = Oid::from_bytes([0x44; 20]);
        let entries = vec![
            crate::backends::pack_writer::PackEntryMeta {
                oid: small_oid,
                crc32: 0,
                offset: 128,
            },
            crate::backends::pack_writer::PackEntryMeta {
                oid: large_oid_1,
                crc32: 0,
                offset: 0x8000_0000,
            },
            crate::backends::pack_writer::PackEntryMeta {
                oid: large_oid_2,
                crc32: 0,
                offset: 0x1_2345_6789,
            },
        ];
        let idx_path = pack_dir.join("pack-large.idx");
        let pack_path = pack_dir.join("pack-large.pack");
        std::fs::write(&pack_path, b"FAKE_PACK").expect("write pack");
        let idx_file = std::fs::File::create(&idx_path).expect("create idx");
        crate::backends::idx_writer::IdxWriter::write_idx(entries, &Oid::ZERO, idx_file)
            .expect("write_idx");

        let midx_path = MidxWriter::write_midx(pack_dir).expect("write_midx with LOFF");
        let midx = MultiPackIndex::load(&midx_path).expect("load midx with LOFF");
        assert_eq!(midx.object_count(), 3);
        assert_eq!(midx.lookup(&small_oid).expect("small").offset, 128);
        assert_eq!(
            midx.lookup(&large_oid_1).expect("large1").offset,
            0x8000_0000
        );
        assert_eq!(
            midx.lookup(&large_oid_2).expect("large2").offset,
            0x1_2345_6789
        );
    }

    #[test]
    fn pads_pnam_chunk_to_four_byte_multiple() {
        let temp_dir = test_temp_dir("midx_pnam_align");
        let pack_dir = temp_dir.path();

        // "pack-a.idx\0" is 11 bytes, which requires 1 extra NUL byte to align to 4 bytes.
        let oid = Oid::from_bytes([0x55; 20]);
        let idx_path = pack_dir.join("pack-a.idx");
        let pack_path = pack_dir.join("pack-a.pack");
        std::fs::write(&pack_path, b"FAKE_PACK").expect("write pack");
        let idx_file = std::fs::File::create(&idx_path).expect("create idx");
        crate::backends::idx_writer::IdxWriter::write_idx(
            vec![crate::backends::pack_writer::PackEntryMeta {
                oid,
                crc32: 0,
                offset: 64,
            }],
            &Oid::ZERO,
            idx_file,
        )
        .expect("write_idx");

        let midx_path = MidxWriter::write_midx(pack_dir).expect("write_midx");
        let raw = std::fs::read(&midx_path).expect("read midx");
        let oidf_offset = u64::from_be_bytes(
            raw[MIDX_HEADER_LEN + CHUNK_ENTRY_LEN + 4..MIDX_HEADER_LEN + CHUNK_ENTRY_LEN + 12]
                .try_into()
                .expect("oidf offset"),
        ) as usize;
        let pnam_offset = u64::from_be_bytes(
            raw[MIDX_HEADER_LEN + 4..MIDX_HEADER_LEN + 12]
                .try_into()
                .expect("pnam offset"),
        ) as usize;
        assert_eq!((oidf_offset - pnam_offset) % 4, 0);
        assert_eq!(oidf_offset % 4, 0);
        assert_eq!(raw[oidf_offset - 1], 0);

        let midx = MultiPackIndex::parse(raw, &midx_path).expect("parse aligned midx");
        assert_eq!(midx.pack_names(), &["pack-a.idx".to_string()]);
    }
}
