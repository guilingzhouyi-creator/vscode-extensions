//! Unit Tests: Packfile Object Reader
//! File Path: crates/fg-storage/src/backends/pack_file_tests.rs

use super::{decode_ofs_offset, PackBuffer, PackFile, PackedObject, MAX_CHAIN_DEPTH};
use crate::backends::pack_file::DeltaBaseSource;
use fg_core::error::FractalResult;
use fg_core::models::{ObjectKind, Oid};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::PathBuf;

/// Collects zlib-compressed `payload` into `out`.
fn deflate_into(out: &mut Vec<u8>, payload: &[u8]) {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(payload).expect("write payload");
    out.extend_from_slice(&encoder.finish().expect("finish"));
}

/// Writes a one-byte type/size header; sizes below 16 fit in the low nibble.
fn header_into(out: &mut Vec<u8>, type_code: u8, size: usize) {
    assert!(size < 16, "this helper only encodes sizes below 16");
    out.push((type_code << 4) | size as u8);
}

/// Builds a pack holding one base blob and one `OFS_DELTA` derived from it.
///
/// Returns the pack, the base object's offset, and the delta object's offset.
fn pack_with_ofs_delta() -> (PackFile, u64, u64) {
    const PACK_HEADER: usize = 12;
    let base_payload = b"hello world\n";
    let mut body = Vec::new();
    header_into(&mut body, 3, base_payload.len());
    deflate_into(&mut body, base_payload);

    // Copy base[0..6] then insert "there\n": 12 bytes out of a 12-byte base.
    let delta_stream: [u8; 12] = [
        12, 12, // base size, target size
        0x91, 0x00, 0x06, // copy offset 0, length 6
        0x06, b't', b'h', b'e', b'r', b'e', b'\n', // insert 6 literal bytes
    ];
    let delta_offset = PACK_HEADER + body.len();
    let distance = delta_offset - PACK_HEADER;
    header_into(&mut body, 6, delta_stream.len());
    body.push(distance as u8);
    deflate_into(&mut body, &delta_stream);

    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PACK");
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&body);
    bytes.extend_from_slice(&[0u8; 20]);
    let pack = PackFile::parse(PathBuf::from("sample.pack"), bytes).expect("parse");
    (pack, PACK_HEADER as u64, delta_offset as u64)
}

struct NoBase;
impl DeltaBaseSource for NoBase {
    fn read_base(&self, _oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
        Err(fg_core::error::FractalError::CorruptStore(
            "no base".to_string(),
        ))
    }
}

#[test]
fn reads_a_plain_blob() {
    let (pack, base_offset, _) = pack_with_ofs_delta();
    let object = pack.read_at(base_offset, &NoBase).expect("read base");
    assert_eq!(object.kind, ObjectKind::Blob);
    assert_eq!(object.payload, b"hello world\n");
}

#[test]
fn follows_an_ofs_delta_to_its_base() {
    let (pack, base_offset, delta_offset) = pack_with_ofs_delta();
    let object = pack.read_at(delta_offset, &NoBase).expect("read delta");
    assert_eq!(object.kind, ObjectKind::Blob);
    assert_eq!(object.payload, b"hello there\n");

    let (_, indexed) = pack.index_objects(&NoBase).expect("index pack once");
    assert_eq!(indexed.len(), 2);
    assert_eq!(indexed[0].offset, base_offset);
    assert_eq!(indexed[1].offset, delta_offset);
    assert_eq!(
        indexed[0].oid,
        fg_core::models::compute_object_oid(ObjectKind::Blob, b"hello world\n")
    );
    assert_eq!(
        indexed[1].oid,
        fg_core::models::compute_object_oid(ObjectKind::Blob, b"hello there\n")
    );
}

#[test]
fn rejects_a_ref_delta_without_a_resolvable_base() {
    let mut body = Vec::new();
    header_into(&mut body, 7, 4);
    body.extend_from_slice(&[0x11u8; 20]);
    deflate_into(&mut body, &[0u8, 0u8]);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PACK");
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&1u32.to_be_bytes());
    bytes.extend_from_slice(&body);
    bytes.extend_from_slice(&[0u8; 20]);
    let pack = PackFile::parse(PathBuf::from("ref.pack"), bytes).expect("parse");
    assert!(pack.read_at(12, &NoBase).is_err());
}

#[test]
fn rejects_a_pack_with_the_wrong_magic() {
    let mut bytes = vec![0u8; 64];
    bytes[..4].copy_from_slice(b"NOPE");
    assert!(PackFile::parse(PathBuf::from("bad.pack"), bytes).is_err());
}

#[test]
fn rejects_an_offset_inside_the_header() {
    let (pack, _, _) = pack_with_ofs_delta();
    assert!(pack.read_at(0, &NoBase).is_err());
}

#[test]
fn decodes_a_single_byte_offset() {
    // No continuation bit: the distance is the low seven bits, here 5.
    let bytes = [0x05u8];
    let (base, cursor) = decode_ofs_offset(&bytes, 0, 1000).expect("decode");
    assert_eq!(base, 995);
    assert_eq!(cursor, 1);
}

#[test]
fn decodes_a_two_byte_offset() {
    // 0x80 then 0x00 => ((0+1) << 7) | 0 = 128.
    let bytes = [0x80u8, 0x00u8];
    let (base, cursor) = decode_ofs_offset(&bytes, 0, 500).expect("decode");
    assert_eq!(base, 372);
    assert_eq!(cursor, 2);
}

#[test]
fn rejects_an_offset_that_points_before_the_pack() {
    let bytes = [0xffu8, 0x7fu8];
    assert!(decode_ofs_offset(&bytes, 0, 10).is_err());
}

#[test]
fn exposes_the_chain_ceiling() {
    assert_eq!(MAX_CHAIN_DEPTH, 64);
}

#[test]
fn a_packed_object_compares_by_value() {
    let left = PackedObject {
        kind: ObjectKind::Blob,
        payload: b"x".to_vec(),
    };
    assert_eq!(left.clone(), left);
}

#[test]
fn test_windowed_pack_reading_and_parity() {
    let (pack_mem, base_offset, delta_offset) = pack_with_ofs_delta();
    assert!(!pack_mem.is_windowed());

    let temp_dir = tempfile::tempdir().expect("tempdir");
    let pack_path = temp_dir.path().join("window_test.pack");
    if let PackBuffer::Memory(ref bytes) = pack_mem.buffer {
        std::fs::write(&pack_path, bytes).expect("write pack");
    }

    let pack_win = PackFile::load_windowed(&pack_path, 64).expect("load windowed");
    assert!(pack_win.is_windowed());
    assert_eq!(pack_win.object_count(), pack_mem.object_count());

    let base_obj_mem = pack_mem
        .read_at(base_offset, &NoBase)
        .expect("read mem base");
    let base_obj_win = pack_win
        .read_at(base_offset, &NoBase)
        .expect("read win base");
    assert_eq!(base_obj_win, base_obj_mem);

    let delta_obj_mem = pack_mem
        .read_at(delta_offset, &NoBase)
        .expect("read mem delta");
    let delta_obj_win = pack_win
        .read_at(delta_offset, &NoBase)
        .expect("read win delta");
    assert_eq!(delta_obj_win, delta_obj_mem);
}

#[test]
fn test_pack_buffer_read_slice_overflow_and_bounds() {
    let buf = PackBuffer::Memory(vec![10, 20, 30, 40]);
    assert_eq!(buf.len(), 4);
    assert_eq!(buf.get_byte(0).unwrap(), 10);
    assert_eq!(buf.get_byte(3).unwrap(), 40);
    assert!(buf.get_byte(4).is_err());
    assert!(buf.read_slice(usize::MAX, 1).is_err());
    assert!(buf.read_slice(2, usize::MAX).is_err());
    assert!(buf.read_slice(0, 5).is_err());
    let slice = buf.read_slice(1, 2).expect("valid slice");
    assert_eq!(slice, vec![20, 30]);
}

#[test]
fn rejects_overlong_header_varint_continuation_bytes() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PACK");
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&1u32.to_be_bytes());
    // Type 3 (blob) with 10 continuation bytes -> exceeds usize::BITS shift.
    bytes.push(0xb0);
    bytes.extend_from_slice(&[0x80u8; 9]);
    bytes.push(0x01);
    bytes.extend_from_slice(&[0u8; 20]);

    let pack = PackFile::parse(PathBuf::from("overlong_varint.pack"), bytes).expect("parse");
    let err = pack
        .read_at(12, &NoBase)
        .expect_err("overlong varint must fail");
    assert!(matches!(err, fg_core::error::FractalError::CorruptStore(_)));
}

#[test]
fn rejects_forged_declared_size_and_object_count_without_oom() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PACK");
    bytes.extend_from_slice(&2u32.to_be_bytes());
    bytes.extend_from_slice(&u32::MAX.to_be_bytes());
    // Blob header declaring ~64 GiB payload (8 continuation bytes), followed by empty zlib.
    bytes.push(0xb0);
    bytes.extend_from_slice(&[0x80u8; 7]);
    bytes.push(0x04);
    deflate_into(&mut bytes, b"tiny");
    bytes.extend_from_slice(&[0u8; 20]);

    let pack = PackFile::parse(PathBuf::from("forged_oom.pack"), bytes).expect("parse");
    assert!(pack.read_at(12, &NoBase).is_err());
    assert!(pack.index_objects(&NoBase).is_err());
}

#[test]
fn resolves_intra_pack_ref_delta_after_by_oid_eviction() {
    let base_payload = vec![b'A'; 96];
    let base_oid = fg_core::models::compute_object_oid(ObjectKind::Blob, &base_payload);
    let evictor_1 = vec![b'B'; 96];
    let evictor_2 = vec![b'C'; 96];

    let delta_1 = vec![96u8, 97u8, 0x91, 0x00, 96u8, 0x01, b'!'];
    let mut expected_1 = base_payload.clone();
    expected_1.push(b'!');
    let delta_1_oid = fg_core::models::compute_object_oid(ObjectKind::Blob, &expected_1);

    let delta_2 = vec![97u8, 98u8, 0x91, 0x00, 97u8, 0x01, b'?'];
    let mut expected_2 = expected_1.clone();
    expected_2.push(b'?');
    let delta_2_oid = fg_core::models::compute_object_oid(ObjectKind::Blob, &expected_2);

    let encode_varint_header = |out: &mut Vec<u8>, kind: u8, mut size: usize| {
        let mut first = (kind << 4) | ((size & 0x0f) as u8);
        size >>= 4;
        if size > 0 {
            first |= 0x80;
        }
        out.push(first);
        while size > 0 {
            let mut b = (size & 0x7f) as u8;
            size >>= 7;
            if size > 0 {
                b |= 0x80;
            }
            out.push(b);
        }
    };

    let mut body = Vec::new();
    encode_varint_header(&mut body, 3, base_payload.len());
    deflate_into(&mut body, &base_payload);

    encode_varint_header(&mut body, 3, evictor_1.len());
    deflate_into(&mut body, &evictor_1);

    encode_varint_header(&mut body, 7, delta_1.len());
    body.extend_from_slice(base_oid.as_bytes());
    deflate_into(&mut body, &delta_1);

    encode_varint_header(&mut body, 3, evictor_2.len());
    deflate_into(&mut body, &evictor_2);

    encode_varint_header(&mut body, 7, delta_2.len());
    body.extend_from_slice(delta_1_oid.as_bytes());
    deflate_into(&mut body, &delta_2);

    let mut pack_bytes = Vec::new();
    pack_bytes.extend_from_slice(b"PACK");
    pack_bytes.extend_from_slice(&2u32.to_be_bytes());
    pack_bytes.extend_from_slice(&5u32.to_be_bytes());
    pack_bytes.extend_from_slice(&body);
    pack_bytes.extend_from_slice(&[0u8; 20]);

    let pack = PackFile::parse(PathBuf::from("evict_ref_delta.pack"), pack_bytes).expect("parse");
    // Budget 128 bytes fits one 96-byte blob; inserting evictor_1 evicts base_oid from by_oid.
    let (_, indexed) = pack
        .index_objects_with_cache_budget(&NoBase, 128)
        .expect("evicted intra-pack REF_DELTA chain must resolve via oid_to_offset");
    assert_eq!(indexed.len(), 5);
    assert_eq!(indexed[0].oid, base_oid);
    assert_eq!(indexed[2].oid, delta_1_oid);
    assert_eq!(indexed[4].oid, delta_2_oid);
}

#[test]
fn cached_ref_delta_chain_cannot_bypass_max_chain_depth() {
    use crate::backends::pack_inflate_cache::{with_pack_scratch, MAX_RETAINED_PACK_SCRATCH};

    struct DeepExternalBase {
        expected_oid: Oid,
        external_depth: usize,
    }
    impl DeltaBaseSource for DeepExternalBase {
        fn read_base(&self, _oid: &Oid) -> FractalResult<(ObjectKind, Vec<u8>)> {
            Ok((ObjectKind::Blob, b"hello world\n".to_vec()))
        }

        fn read_base_with_depth(
            &self,
            oid: &Oid,
            remaining_depth: usize,
        ) -> FractalResult<(ObjectKind, Vec<u8>)> {
            if oid != &self.expected_oid {
                return Err(fg_core::error::FractalError::CorruptStore(
                    "unexpected external base oid in test mock".to_owned(),
                ));
            }
            if remaining_depth < self.external_depth {
                return Err(fg_core::error::FractalError::CorruptStore(
                    "external delta chain exceeds depth budget".to_owned(),
                ));
            }
            Ok((ObjectKind::Blob, b"hello world\n".to_vec()))
        }
    }

    const PACK_HEADER: usize = 12;
    let ext_oid = Oid::from_bytes([0x42; 20]);
    let identity_delta: [u8; 5] = [12, 12, 0x91, 0x00, 12];

    let mut body = Vec::new();
    // Object 0 (ref_offset): REF_DELTA referencing ext_oid (external_depth = MAX_CHAIN_DEPTH - 2).
    let ref_offset = PACK_HEADER + body.len();
    header_into(&mut body, 7, identity_delta.len());
    body.extend_from_slice(ext_oid.as_bytes());
    deflate_into(&mut body, &identity_delta);

    // Object 1 (ofs1_offset): OFS_DELTA -> ref_offset (total depth = 1 + 1 + 62 = 64 == MAX_CHAIN_DEPTH).
    let ofs1_offset = PACK_HEADER + body.len();
    let dist1 = ofs1_offset - ref_offset;
    header_into(&mut body, 6, identity_delta.len());
    body.push(dist1 as u8);
    deflate_into(&mut body, &identity_delta);

    // Object 2 (ofs2_offset): OFS_DELTA -> ofs1_offset (total depth = 1 + 1 + 1 + 62 = 65 > MAX_CHAIN_DEPTH).
    let ofs2_offset = PACK_HEADER + body.len();
    let dist2 = ofs2_offset - ofs1_offset;
    header_into(&mut body, 6, identity_delta.len());
    body.push(dist2 as u8);
    deflate_into(&mut body, &identity_delta);

    let mut pack_bytes = Vec::new();
    pack_bytes.extend_from_slice(b"PACK");
    pack_bytes.extend_from_slice(&2u32.to_be_bytes());
    pack_bytes.extend_from_slice(&3u32.to_be_bytes());
    pack_bytes.extend_from_slice(&body);
    pack_bytes.extend_from_slice(&[0u8; 20]);

    let pack = PackFile::parse(PathBuf::from("deep_ref_delta.pack"), pack_bytes).expect("parse");
    let resolver = DeepExternalBase {
        expected_oid: ext_oid,
        external_depth: MAX_CHAIN_DEPTH - 2,
    };

    // First read ofs1_offset (depth 64 <= MAX_CHAIN_DEPTH) — would previously poison delta_cache.
    let ok_obj = pack
        .read_at(ofs1_offset as u64, &resolver)
        .expect("depth 64 must succeed");
    assert_eq!(ok_obj.payload, b"hello world\n");

    // Second read ofs2_offset (depth 65 > MAX_CHAIN_DEPTH) must STILL be rejected!
    assert!(
        pack.read_at(ofs2_offset as u64, &resolver).is_err(),
        "OFS_DELTA -> REF_DELTA chain exceeding MAX_CHAIN_DEPTH must never bypass via delta_cache"
    );

    // Also verify with_pack_scratch shrinks oversized out_buf back within MAX_RETAINED_PACK_SCRATCH.
    with_pack_scratch(|scratch| {
        scratch.out_buf.resize(MAX_RETAINED_PACK_SCRATCH + 1024, 1);
        Ok(())
    })
    .expect("grow scratch");
    with_pack_scratch(|scratch| {
        assert!(scratch.out_buf.is_empty());
        assert!(
            scratch.out_buf.capacity() <= MAX_RETAINED_PACK_SCRATCH,
            "thread-local pack scratch out_buf capacity {} exceeded retention cap",
            scratch.out_buf.capacity()
        );
        Ok(())
    })
    .expect("verify shrunk scratch");
}
