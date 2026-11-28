//! Module: fg-storage — Git Object Database Router Unit Tests
//! File Path: crates/fg-storage/src/backends/odb_router_tests.rs
//! Architecture Role: Unit tests for `OdbRouter` header parsing, MIDX resolution, pack-first
//!   lookup, loose fallback, and delta cycle rejection.
//! Dependencies & Triggers: Included via `#[path = "odb_router_tests.rs"]` in `odb_router.rs`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::write::ZlibEncoder;
use flate2::Compression;
use sha1::{Digest, Sha1};

use fg_core::models::{compute_object_oid, ObjectKind, Oid};

use super::{split_object_header, OdbRouter};
use crate::backends::idx_writer::IdxWriter;
use crate::backends::pack_writer::PackEntryMeta;

fn scratch_dir(label: &str) -> PathBuf {
    let base = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("target")
        .join("test_tmp")
        .join("fg-odb-router");
    let _ = fs::create_dir_all(&base);
    let path = base.join(format!("{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create scratch");
    path
}

fn write_single_blob_pack(pack_dir: &Path, stem: &str, payload: &[u8]) -> (Oid, u64) {
    assert!(payload.len() < 16, "helper assumes small payload");
    let oid = compute_object_oid(ObjectKind::Blob, payload);
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(payload).expect("write zlib");
    let compressed = enc.finish().expect("finish zlib");

    let mut pack_bytes = Vec::new();
    pack_bytes.extend_from_slice(b"PACK");
    pack_bytes.extend_from_slice(&2u32.to_be_bytes());
    pack_bytes.extend_from_slice(&1u32.to_be_bytes());
    pack_bytes.push((3u8 << 4) | (payload.len() as u8));
    pack_bytes.extend_from_slice(&compressed);
    let mut ph = Sha1::new();
    ph.update(&pack_bytes);
    let psum: [u8; 20] = ph.finalize().into();
    pack_bytes.extend_from_slice(&psum);

    fs::write(pack_dir.join(format!("{stem}.pack")), &pack_bytes).expect("write pack");
    let meta = PackEntryMeta {
        oid,
        crc32: 0,
        offset: 12,
    };
    let idx_file = fs::File::create(pack_dir.join(format!("{stem}.idx"))).expect("create idx");
    IdxWriter::write_idx(vec![meta], &Oid::from_bytes(psum), idx_file).expect("write idx");
    (oid, 12)
}

fn write_loose_blob(objects_dir: &Path, oid: &Oid, raw_bytes: &[u8]) {
    let hex = oid.to_hex();
    let shard = objects_dir.join(&hex[..2]);
    fs::create_dir_all(&shard).expect("create shard");
    fs::write(shard.join(&hex[2..]), raw_bytes).expect("write loose file");
}

#[test]
fn splits_a_blob_header() {
    let (kind, payload) = split_object_header(b"blob 5\0hello", &Oid::ZERO).expect("split");
    assert_eq!(kind, ObjectKind::Blob);
    assert_eq!(payload, b"hello");
}

#[test]
fn rejects_invalid_headers_and_maps_kinds() {
    assert!(split_object_header(b"blob 5", &Oid::ZERO).is_err());
    assert!(split_object_header(b"widget 1\0x", &Oid::ZERO).is_err());
    assert!(split_object_header(b"blob 9\0hello", &Oid::ZERO).is_err());
    assert_eq!(ObjectKind::from_header_name("blob"), Some(ObjectKind::Blob));
    assert_eq!(ObjectKind::from_header_name("tree"), Some(ObjectKind::Tree));
    assert_eq!(
        ObjectKind::from_header_name("commit"),
        Some(ObjectKind::Commit)
    );
    assert_eq!(ObjectKind::from_header_name("tag"), Some(ObjectKind::Tag));
    assert_eq!(ObjectKind::from_header_name("BLOB"), None);
}

#[test]
fn empty_and_absent_stores_behave_cleanly() {
    let dir = scratch_dir("empty_absent");
    let router = OdbRouter::open(&dir).expect("open");
    assert_eq!(router.pack_count(), 0);
    assert_eq!(router.midx_object_count(), None);
    let missing = Oid::from_bytes([0x7f; 20]);
    assert!(matches!(router.read(&missing), Ok(None)));
    assert!(router.read_required(&missing).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rejects_cyclic_ref_delta_across_router() {
    let dir = scratch_dir("cyclic_ref_delta");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let cyclic_oid = Oid::from_bytes([0x42; 20]);
    let delta_stream = [0x04u8, 0x04, 0x91, 0x00, 0x04];
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&delta_stream).expect("write delta");
    let compressed_delta = encoder.finish().expect("finish zlib");

    let mut pack_bytes = Vec::new();
    pack_bytes.extend_from_slice(b"PACK");
    pack_bytes.extend_from_slice(&2u32.to_be_bytes());
    pack_bytes.extend_from_slice(&1u32.to_be_bytes());
    pack_bytes.push((7u8 << 4) | (delta_stream.len() as u8));
    pack_bytes.extend_from_slice(cyclic_oid.as_bytes());
    pack_bytes.extend_from_slice(&compressed_delta);
    pack_bytes.extend_from_slice(&[0u8; 20]);

    let stem = "pack-cyclic-test";
    fs::write(pack_dir.join(format!("{stem}.pack")), &pack_bytes).expect("write pack");
    let idx_file = fs::File::create(pack_dir.join(format!("{stem}.idx"))).expect("create idx");
    IdxWriter::write_idx(
        vec![PackEntryMeta {
            oid: cyclic_oid,
            crc32: 0,
            offset: 12,
        }],
        &Oid::ZERO,
        idx_file,
    )
    .expect("write idx");

    let router = OdbRouter::open(&dir).expect("open router");
    let err = router
        .read(&cyclic_oid)
        .expect_err("self-referential REF_DELTA must fail without stack overflow");
    assert!(matches!(err, fg_core::error::FractalError::CorruptStore(_)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolves_midx_objects_with_mismatched_pack_order_and_extra_pack() {
    let dir = scratch_dir("midx_reordered_packs");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let (extra_oid, _) = write_single_blob_pack(&pack_dir, "pack-0-extra", b"extra blob");
    let (a_oid, a_offset) = write_single_blob_pack(&pack_dir, "pack-a", b"alpha blob");
    let (b_oid, b_offset) = write_single_blob_pack(&pack_dir, "pack-b", b"beta blob");

    let mut pnam = Vec::new();
    pnam.extend_from_slice(b"pack-b.idx\0pack-a.idx\0pack-missing.idx\0");
    while pnam.len() % 4 != 0 {
        pnam.push(0);
    }
    let mut entries = vec![
        (a_oid, 1u32, a_offset),
        (b_oid, 0u32, b_offset),
        (extra_oid, 2u32, 12),
    ];
    entries.sort_by_key(|(oid, _, _)| *oid);

    let pnam_start = 12 + 5 * 12;
    let oidf_start = pnam_start + pnam.len();
    let oidl_start = oidf_start + 256 * 4;
    let ooff_start = oidl_start + entries.len() * 20;
    let payload_end = ooff_start + entries.len() * 8;

    let mut midx_bytes = Vec::with_capacity(payload_end + 20);
    midx_bytes.extend_from_slice(b"MIDX");
    midx_bytes.extend_from_slice(&[1, 1, 4, 0]);
    midx_bytes.extend_from_slice(&3u32.to_be_bytes());
    for (id, off) in [
        (*b"PNAM", pnam_start as u64),
        (*b"OIDF", oidf_start as u64),
        (*b"OIDL", oidl_start as u64),
        (*b"OOFF", ooff_start as u64),
        ([0u8; 4], payload_end as u64),
    ] {
        midx_bytes.extend_from_slice(&id);
        midx_bytes.extend_from_slice(&off.to_be_bytes());
    }
    midx_bytes.extend_from_slice(&pnam);
    let mut counts = [0u32; 256];
    for (oid, _, _) in &entries {
        counts[oid.as_bytes()[0] as usize] += 1;
    }
    let mut cum = 0u32;
    for c in counts {
        cum += c;
        midx_bytes.extend_from_slice(&cum.to_be_bytes());
    }
    for (oid, _, _) in &entries {
        midx_bytes.extend_from_slice(oid.as_bytes());
    }
    for (_, pack_id, off) in &entries {
        midx_bytes.extend_from_slice(&pack_id.to_be_bytes());
        midx_bytes.extend_from_slice(&(*off as u32).to_be_bytes());
    }
    let mut hasher = Sha1::new();
    hasher.update(&midx_bytes);
    let sum: [u8; 20] = hasher.finalize().into();
    midx_bytes.extend_from_slice(&sum);
    fs::write(pack_dir.join("multi-pack-index"), &midx_bytes).expect("write midx");

    let router = OdbRouter::open(&dir).expect("open router");
    assert_eq!(
        router.read_required(&a_oid).expect("read a").payload,
        b"alpha blob"
    );
    assert_eq!(
        router.read_required(&b_oid).expect("read b").payload,
        b"beta blob"
    );
    assert_eq!(
        router
            .read_required(&extra_oid)
            .expect("read extra")
            .payload,
        b"extra blob"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pack_lookup_precedes_loose_and_falls_back_when_absent() {
    let dir = scratch_dir("pack_first_and_fallback");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let (packed_oid, _) = write_single_blob_pack(&pack_dir, "pack-first", b"from pack");
    // Poison packed_oid's loose shard path so any premature loose read would fail inflate.
    write_loose_blob(&dir, &packed_oid, b"not-valid-zlib");

    let loose_payload = b"only loose";
    let loose_oid = compute_object_oid(ObjectKind::Blob, loose_payload);
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(b"blob 10\0only loose").expect("zlib");
    write_loose_blob(&dir, &loose_oid, &enc.finish().expect("finish"));

    let router = OdbRouter::with_cache_budget(&dir, 0).expect("open uncached");
    assert_eq!(
        router
            .read(&packed_oid)
            .expect("pack first")
            .unwrap()
            .payload,
        b"from pack"
    );
    let (_, shared) = router.read_shared(&packed_oid).expect("shared").unwrap();
    assert_eq!(shared.as_ref(), b"from pack");
    assert_eq!(
        router
            .read(&loose_oid)
            .expect("loose fallback")
            .unwrap()
            .payload,
        b"only loose"
    );

    // Absent shard stays skipped on subsequent misses once probed on cold miss.
    let unsharded = Oid::from_bytes([packed_oid.as_bytes()[0].wrapping_add(1); 20]);
    assert!(matches!(router.read(&unsharded), Ok(None)));
    write_loose_blob(&dir, &unsharded, b"corrupt");
    assert!(matches!(router.read(&unsharded), Ok(None)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn falls_back_to_pack_idx_when_midx_offset_is_stale() {
    let dir = scratch_dir("midx_stale_offset_fallback");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let (a_oid, a_offset) = write_single_blob_pack(&pack_dir, "pack-a", b"alpha blob");
    let (missing_oid, _) = (Oid::from_bytes([0x5a; 20]), 0u64);

    let mut pnam = Vec::new();
    pnam.extend_from_slice(b"pack-a.idx\0");
    while pnam.len() % 4 != 0 {
        pnam.push(0);
    }
    let stale_offset = a_offset.saturating_add(4);
    let mut entries = vec![
        (a_oid, 0u32, stale_offset),
        (missing_oid, 0u32, stale_offset),
    ];
    entries.sort_by_key(|(oid, _, _)| *oid);

    let pnam_start = 12 + 5 * 12;
    let oidf_start = pnam_start + pnam.len();
    let oidl_start = oidf_start + 256 * 4;
    let ooff_start = oidl_start + entries.len() * 20;
    let payload_end = ooff_start + entries.len() * 8;

    let mut midx_bytes = Vec::with_capacity(payload_end + 20);
    midx_bytes.extend_from_slice(b"MIDX");
    midx_bytes.extend_from_slice(&[1, 1, 4, 0]);
    midx_bytes.extend_from_slice(&1u32.to_be_bytes());
    for (id, off) in [
        (*b"PNAM", pnam_start as u64),
        (*b"OIDF", oidf_start as u64),
        (*b"OIDL", oidl_start as u64),
        (*b"OOFF", ooff_start as u64),
        ([0u8; 4], payload_end as u64),
    ] {
        midx_bytes.extend_from_slice(&id);
        midx_bytes.extend_from_slice(&off.to_be_bytes());
    }
    midx_bytes.extend_from_slice(&pnam);
    let mut counts = [0u32; 256];
    for (oid, _, _) in &entries {
        counts[oid.as_bytes()[0] as usize] += 1;
    }
    let mut cum = 0u32;
    for c in counts {
        cum += c;
        midx_bytes.extend_from_slice(&cum.to_be_bytes());
    }
    for (oid, _, _) in &entries {
        midx_bytes.extend_from_slice(oid.as_bytes());
    }
    for (_, pack_id, off) in &entries {
        midx_bytes.extend_from_slice(&pack_id.to_be_bytes());
        midx_bytes.extend_from_slice(&(*off as u32).to_be_bytes());
    }
    let mut hasher = Sha1::new();
    hasher.update(&midx_bytes);
    let sum: [u8; 20] = hasher.finalize().into();
    midx_bytes.extend_from_slice(&sum);
    fs::write(pack_dir.join("multi-pack-index"), &midx_bytes).expect("write stale midx");

    let router = OdbRouter::open(&dir).expect("open router");
    assert_eq!(
        router
            .read_required(&a_oid)
            .expect("idx recovers stale midx")
            .payload,
        b"alpha blob"
    );
    let err = router
        .read_required(&missing_oid)
        .expect_err("unrecoverable stale midx offset must preserve CorruptStore");
    assert!(matches!(err, fg_core::error::FractalError::CorruptStore(_)));
    let _ = fs::remove_dir_all(&dir);
}

fn push_pack_entry_header(out: &mut Vec<u8>, kind: u8, mut size: usize) {
    let first = (kind << 4) | ((size & 0x0f) as u8);
    size >>= 4;
    if size == 0 {
        out.push(first);
        return;
    }
    out.push(first | 0x80);
    while size > 0 {
        let low = (size & 0x7f) as u8;
        size >>= 7;
        out.push(if size > 0 { low | 0x80 } else { low });
    }
}

fn compress_zlib(bytes: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(bytes).expect("zlib");
    enc.finish().expect("finish")
}

#[test]
fn read_object_size_covers_packed_deltas_loose_and_lazy_shard_mask() {
    let dir = scratch_dir("read_object_size_and_lazy_shards");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let base_payload = b"base object payload for delta sizing\n".repeat(4);
    let base_oid = compute_object_oid(ObjectKind::Blob, &base_payload);

    let ofs_target = b"ofs delta target payload with extra bytes for testing!\n".repeat(60);
    let ofs_oid = compute_object_oid(ObjectKind::Blob, &ofs_target);
    let ofs_delta = fg_algorithms::pack::encode_fossil_git_delta(&base_payload, &ofs_target)
        .expect("encode ofs delta");

    let ref_target = b"ref delta target payload different content\n".repeat(40);
    let ref_oid = compute_object_oid(ObjectKind::Blob, &ref_target);
    let ref_delta = fg_algorithms::pack::encode_fossil_git_delta(&base_payload, &ref_target)
        .expect("encode ref delta");

    let mut pack_bytes = Vec::new();
    pack_bytes.extend_from_slice(b"PACK");
    pack_bytes.extend_from_slice(&2u32.to_be_bytes());
    pack_bytes.extend_from_slice(&3u32.to_be_bytes());

    let base_offset = pack_bytes.len() as u64;
    push_pack_entry_header(&mut pack_bytes, 3, base_payload.len());
    pack_bytes.extend_from_slice(&compress_zlib(&base_payload));

    let ofs_offset = pack_bytes.len() as u64;
    push_pack_entry_header(&mut pack_bytes, 6, ofs_delta.len());
    let distance = (ofs_offset - base_offset) as usize;
    let mut encoded_dist = Vec::new();
    let mut d = distance;
    encoded_dist.push((d & 0x7f) as u8);
    d >>= 7;
    while d > 0 {
        d -= 1;
        encoded_dist.push(0x80 | ((d & 0x7f) as u8));
        d >>= 7;
    }
    encoded_dist.reverse();
    pack_bytes.extend_from_slice(&encoded_dist);
    pack_bytes.extend_from_slice(&compress_zlib(&ofs_delta));

    let ref_offset = pack_bytes.len() as u64;
    push_pack_entry_header(&mut pack_bytes, 7, ref_delta.len());
    pack_bytes.extend_from_slice(base_oid.as_bytes());
    pack_bytes.extend_from_slice(&compress_zlib(&ref_delta));

    let trailer: [u8; 20] = Sha1::digest(&pack_bytes).into();
    pack_bytes.extend_from_slice(&trailer);

    let stem = "pack-size-test";
    fs::write(pack_dir.join(format!("{stem}.pack")), &pack_bytes).expect("write pack");
    let mut entries = vec![
        PackEntryMeta {
            oid: base_oid,
            crc32: 0,
            offset: base_offset,
        },
        PackEntryMeta {
            oid: ofs_oid,
            crc32: 0,
            offset: ofs_offset,
        },
        PackEntryMeta {
            oid: ref_oid,
            crc32: 0,
            offset: ref_offset,
        },
    ];
    entries.sort_by_key(|meta| meta.oid);
    let idx_file = fs::File::create(pack_dir.join(format!("{stem}.idx"))).expect("create idx");
    IdxWriter::write_idx(entries, &Oid::from_bytes(trailer), idx_file).expect("write idx");

    let router = OdbRouter::with_cache_budget(&dir, 0).expect("open router");
    assert_eq!(
        router.read_object_size(&base_oid).expect("base size"),
        Some(base_payload.len() as u64)
    );
    assert_eq!(
        router.read_object_size(&ofs_oid).expect("ofs size"),
        Some(ofs_target.len() as u64)
    );
    assert_eq!(
        router.read_object_size(&ref_oid).expect("ref size"),
        Some(ref_target.len() as u64)
    );

    // Loose shard scan is deferred until the first non-pack lookup miss.
    let loose_payload = vec![b'z'; 4096];
    let loose_oid = compute_object_oid(ObjectKind::Blob, &loose_payload);
    let mut framed_loose = format!("blob {}\0", loose_payload.len()).into_bytes();
    framed_loose.extend_from_slice(&loose_payload);
    write_loose_blob(&dir, &loose_oid, &compress_zlib(&framed_loose));

    assert_eq!(
        router.read_object_size(&loose_oid).expect("loose size"),
        Some(loose_payload.len() as u64)
    );

    // Once a shard is probed as absent, subsequent files written to that shard remain skipped
    // by the per-shard atomic cache without inhibiting lazy discovery of untouched shards.
    let later_shard_oid = Oid::from_bytes([loose_oid.as_bytes()[0].wrapping_add(1); 20]);
    assert_eq!(
        router
            .read_object_size(&later_shard_oid)
            .expect("initial probe miss"),
        None
    );
    write_loose_blob(&dir, &later_shard_oid, &compress_zlib(b"blob 4\0post"));
    assert_eq!(
        router
            .read_object_size(&later_shard_oid)
            .expect("post-probe miss"),
        None
    );

    let missing_oid = Oid::from_bytes([0xee; 20]);
    assert_eq!(
        router.read_object_size(&missing_oid).expect("missing"),
        None
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn odb_router_contains_checks_pack_idx_and_loose_without_decoding() {
    let dir = scratch_dir("contains_check");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");
    let loose_oid = compute_object_oid(ObjectKind::Blob, b"loose check");
    write_loose_blob(&dir, &loose_oid, b"loose raw");
    let (packed_oid, _) = write_single_blob_pack(&pack_dir, "pack-contains", b"packed check");
    let missing_oid = compute_object_oid(ObjectKind::Blob, b"missing check");

    let router = OdbRouter::open(&dir).expect("open router");
    assert!(router.contains(&loose_oid));
    assert!(router.contains(&packed_oid));
    assert!(!router.contains(&missing_oid));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn uncovered_pack_is_resolved_alongside_midx() {
    let dir = scratch_dir("uncovered_pack_midx");
    let pack_dir = dir.join("pack");
    fs::create_dir_all(&pack_dir).expect("create pack dir");

    let (covered_oid, covered_off) = write_single_blob_pack(&pack_dir, "pack-covered", b"covered");
    let (uncovered_oid, _) = write_single_blob_pack(&pack_dir, "pack-uncovered", b"uncovered");
    let missing_oid = compute_object_oid(ObjectKind::Blob, b"absent");

    let mut pnam = b"pack-covered.idx\0".to_vec();
    while !pnam.len().is_multiple_of(4) {
        pnam.push(0);
    }
    let pnam_start = 12 + 5 * 12;
    let oidf_start = pnam_start + pnam.len();
    let oidl_start = oidf_start + 256 * 4;
    let ooff_start = oidl_start + 20;
    let payload_end = ooff_start + 8;

    let mut midx_bytes = Vec::with_capacity(payload_end + 20);
    midx_bytes.extend_from_slice(b"MIDX");
    midx_bytes.extend_from_slice(&[1, 1, 4, 0]);
    midx_bytes.extend_from_slice(&1u32.to_be_bytes());
    for (id, off) in [
        (*b"PNAM", pnam_start as u64),
        (*b"OIDF", oidf_start as u64),
        (*b"OIDL", oidl_start as u64),
        (*b"OOFF", ooff_start as u64),
        ([0u8; 4], payload_end as u64),
    ] {
        midx_bytes.extend_from_slice(&id);
        midx_bytes.extend_from_slice(&off.to_be_bytes());
    }
    midx_bytes.extend_from_slice(&pnam);
    let first_b = covered_oid.as_bytes()[0] as usize;
    for bucket in 0..256usize {
        let count = if bucket >= first_b { 1u32 } else { 0u32 };
        midx_bytes.extend_from_slice(&count.to_be_bytes());
    }
    midx_bytes.extend_from_slice(covered_oid.as_bytes());
    midx_bytes.extend_from_slice(&0u32.to_be_bytes());
    midx_bytes.extend_from_slice(&(covered_off as u32).to_be_bytes());
    let mut hasher = Sha1::new();
    hasher.update(&midx_bytes);
    let sum: [u8; 20] = hasher.finalize().into();
    midx_bytes.extend_from_slice(&sum);
    fs::write(pack_dir.join("multi-pack-index"), &midx_bytes).expect("write midx");

    let router = OdbRouter::open(&dir).expect("open router");
    assert_eq!(router.packs.len(), 2);
    assert_eq!(router.uncovered_packs.len(), 1);
    assert!(router.contains(&covered_oid));
    assert!(router.contains(&uncovered_oid));
    assert!(!router.contains(&missing_oid));
    assert_eq!(
        router.read_required(&covered_oid).expect("covered").payload,
        b"covered"
    );
    assert_eq!(
        router
            .read_required(&uncovered_oid)
            .expect("uncovered")
            .payload,
        b"uncovered"
    );

    use fg_core::traits::OdbStore;
    assert!(router.has_object(&covered_oid));
    assert!(!router.has_object(&missing_oid));
    let framed = router.read_object(&covered_oid).expect("odb_store read");
    let (kind, payload) = fg_core::models::parse_loose_header(&framed).expect("loose header");
    assert_eq!(kind, ObjectKind::Blob);
    assert_eq!(payload, b"covered");
    assert!(router.write_object("blob", b"nope").is_err());

    let _ = fs::remove_dir_all(&dir);
}
