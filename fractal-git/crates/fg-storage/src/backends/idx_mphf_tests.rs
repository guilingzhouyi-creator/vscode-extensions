use std::path::PathBuf;

use fg_core::models::Oid;

use super::{idx_mphf_path, PackIdxMphfSidecar};
use crate::{IdxWriter, PackEntryMeta, PackIndex};

#[test]
fn idx_mphf_sidecar_matches_binary_search_for_all_hits_and_misses() {
    let dir = std::env::temp_dir().join(format!("fg_idx_mphf_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let idx_path = dir.join("pack-test.idx");

    let mut entries = Vec::with_capacity(500);
    for i in 0..500u32 {
        let mut raw = [0u8; 20];
        let mixed = i.wrapping_mul(0x9E37_79B9);
        raw[..4].copy_from_slice(&mixed.to_be_bytes());
        raw[16..20].copy_from_slice(&i.to_le_bytes());
        entries.push(PackEntryMeta {
            oid: Oid::from_bytes(raw),
            offset: 12 + u64::from(i) * 128,
            crc32: i.wrapping_mul(17),
        });
    }
    let mut idx_bytes = Vec::new();
    IdxWriter::write_idx(
        entries.clone(),
        &Oid::from_bytes([0xAB; 20]),
        &mut idx_bytes,
    )
    .expect("build v2 idx");
    std::fs::write(&idx_path, &idx_bytes).expect("write idx");

    let mut index = PackIndex::load(&idx_path).expect("load idx");
    assert!(!index.has_mphf_sidecar());
    let sidecar_path = index.build_and_save_mphf_sidecar().expect("build sidecar");
    assert_eq!(sidecar_path, idx_mphf_path(&idx_path));
    assert!(index.has_mphf_sidecar());

    let reloaded = PackIndex::load(&idx_path).expect("reload with sidecar");
    assert!(reloaded.has_mphf_sidecar());
    for e in &entries {
        assert_eq!(reloaded.lookup(&e.oid), Some(e.offset));
    }
    for j in 500..700u32 {
        let mut raw = [0u8; 20];
        raw[..4].copy_from_slice(&j.to_be_bytes());
        raw[16..20].copy_from_slice(&0xFF_FF_u32.to_le_bytes());
        assert_eq!(reloaded.lookup(&Oid::from_bytes(raw)), None);
    }

    // Wrong idx CRC rejects sidecar cleanly.
    let raw_sidecar = std::fs::read(&sidecar_path).expect("read sidecar");
    assert!(PackIdxMphfSidecar::from_bytes(&raw_sidecar, 0xDEAD_BEEF).is_none());
    let _ = PathBuf::from(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}
