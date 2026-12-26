//! Module: fg-native — WKFL Section Unit Tests
//! File Path: crates/fg-native/src/sections/workflow_tests.rs
//! Architecture Role: Verifies round-trips, clear helpers, SHA-1 enforcement, and trailing byte rejection.

use super::*;

fn oid_from(seed: u8) -> Oid {
    Oid::from_bytes([seed; 20])
}

#[test]
fn round_trips_empty_and_populated_workflow_state() {
    let empty = WkflSection::new();
    assert!(empty.is_empty());
    let decoded_empty = WkflSection::decode(&empty.encode().expect("encode")).expect("decode");
    assert_eq!(decoded_empty, empty);

    let mut populated = WkflSection {
        merge_heads: vec![oid_from(0x11), oid_from(0x22)],
        merge_msg: Some("Merge branch 'feat'\n".to_owned()),
        cherry_pick_head: Some(oid_from(0x33)),
        revert_head: Some(oid_from(0x44)),
        rebase_head: Some(oid_from(0x55)),
        rebase_state: Some(br#"{"step":2}"#.to_vec()),
        prev_head: Some("refs/heads/main".to_owned()),
        bisect_state: Some(vec![0, 1, 2, 3]),
    };
    assert!(!populated.is_empty());
    let decoded = WkflSection::decode(&populated.encode().expect("encode")).expect("decode");
    assert_eq!(decoded, populated);

    populated.clear_merge();
    assert!(populated.merge_heads.is_empty());
    assert!(populated.merge_msg.is_none());
    assert!(!populated.is_empty());

    populated.clear_cherry_pick();
    populated.clear_revert();
    populated.clear_rebase();
    populated.clear_bisect();
    populated.prev_head = None;
    assert!(populated.is_empty());
}

#[test]
fn rejects_non_sha1_and_trailing_bytes() {
    let mut wkfl = WkflSection::new();
    wkfl.cherry_pick_head = Some(Oid::from_sha256([0xAA; 32]));
    assert!(matches!(
        wkfl.encode(),
        Err(NativeError::UnsupportedHashAlgorithm {
            algorithm: "sha256"
        })
    ));

    let mut encoded = WkflSection::new().encode().expect("encode");
    encoded.push(0x99);
    assert!(matches!(
        WkflSection::decode(&encoded),
        Err(NativeError::TruncatedRecord {
            tag: "WKFL",
            remaining: 1
        })
    ));
}
