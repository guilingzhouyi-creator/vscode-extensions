use std::path::Path;

use super::{
    append_delta_frame, decode_delta_overlays_from_bytes, delta_log_path, encode_delta_frame,
    is_hot_delta_tag, read_valid_delta_overlays, remove_delta_log_if_exists, DeltaAppendParams,
    TAXD_HEADER_LEN,
};
use crate::SectionTag;

#[test]
fn hot_tag_classification_isolates_cold_indx() {
    assert!(is_hot_delta_tag(SectionTag::Head));
    assert!(is_hot_delta_tag(SectionTag::Refs));
    assert!(is_hot_delta_tag(SectionTag::OpLog));
    assert!(is_hot_delta_tag(SectionTag::Wktr));
    assert!(is_hot_delta_tag(SectionTag::Wkfl));
    assert!(is_hot_delta_tag(SectionTag::Idmp));
    assert!(!is_hot_delta_tag(SectionTag::Indx));
    assert!(!is_hot_delta_tag(SectionTag::Meta));
    assert!(!is_hot_delta_tag(SectionTag::Conf));
    assert!(!is_hot_delta_tag(SectionTag::Prom));
}

#[test]
fn delta_log_path_maps_txc_to_txd() {
    assert_eq!(
        delta_log_path(Path::new("/repo/.taxis/repo.txc")),
        Path::new("/repo/.taxis/repo.txd")
    );
}

#[test]
fn encode_decode_latest_override_wins_and_handles_torn_tail_and_bitflip() {
    let base_crc = 0xCAFE_BABEu32;
    let frame1 = encode_delta_frame(
        base_crc,
        1,
        &[
            (SectionTag::Head, b"head_v1".to_vec()),
            (SectionTag::Refs, b"refs_v1".to_vec()),
        ],
    )
    .expect("frame1");
    let frame2 = encode_delta_frame(base_crc, 2, &[(SectionTag::Refs, b"refs_v2".to_vec())])
        .expect("frame2");

    let mut stream = Vec::new();
    stream.extend_from_slice(&frame1);
    stream.extend_from_slice(&frame2);

    let full = decode_delta_overlays_from_bytes(&stream, base_crc).expect("decode full");
    assert_eq!(full.frame_count, 2);
    assert_eq!(full.last_seq, 2);
    assert_eq!(full.torn_tail_bytes, 0);
    assert_eq!(
        full.section_payload(SectionTag::Head),
        Some(b"head_v1".as_slice())
    );
    assert_eq!(
        full.section_payload(SectionTag::Refs),
        Some(b"refs_v2".as_slice())
    );

    // Wrong base CRC is ignored cleanly as stale sidecar.
    let stale = decode_delta_overlays_from_bytes(&stream, 0x1234_5678).expect("stale base");
    assert!(stale.stale_base_ignored);
    assert!(stale.is_empty());

    // Partial trailing write keeps frame 1 intact.
    let torn =
        decode_delta_overlays_from_bytes(&stream[..stream.len() - 5], base_crc).expect("torn tail");
    assert_eq!(torn.frame_count, 1);
    assert!(torn.torn_tail_bytes > 0);
    assert_eq!(
        torn.section_payload(SectionTag::Refs),
        Some(b"refs_v1".as_slice())
    );

    // Interior bit-flip fails closed.
    let mut bad = stream;
    bad[TAXD_HEADER_LEN + 9] ^= 0x01;
    assert!(decode_delta_overlays_from_bytes(&bad, base_crc).is_err());
}

#[test]
fn append_read_and_remove_delta_file_roundtrip() {
    let dir = std::env::temp_dir().join(format!("fg_taxd_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let txc_path = dir.join("repo.txc");
    let crc = 0x9988_7766u32;

    append_delta_frame(
        DeltaAppendParams {
            txc_path: &txc_path,
            base_txc_crc: crc,
            seq: 1,
        },
        &[(SectionTag::Refs, b"abc".to_vec())],
        Some(0),
    )
    .expect("append 1");
    append_delta_frame(
        DeltaAppendParams {
            txc_path: &txc_path,
            base_txc_crc: crc,
            seq: 2,
        },
        &[(SectionTag::Refs, b"def".to_vec())],
        None,
    )
    .expect("append 2");

    let state = read_valid_delta_overlays(&txc_path, crc).expect("read");
    assert_eq!(state.frame_count, 2);
    assert_eq!(
        state.section_payload(SectionTag::Refs),
        Some(b"def".as_slice())
    );

    remove_delta_log_if_exists(&txc_path).expect("remove");
    let after = read_valid_delta_overlays(&txc_path, crc).expect("read after remove");
    assert!(after.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
