//! Unit & differential parity tests for quasi-succinct Elias-Fano coding and O(1) select_0 queries.

use super::*;

#[test]
fn test_elias_fano_empty() {
    let elias_fano = EliasFano::from_slice(&[]).expect("empty sequence should succeed");
    assert_eq!(elias_fano.len(), 0);
    assert!(elias_fano.is_empty());
    assert_eq!(elias_fano.get(0), None);
    assert_eq!(elias_fano.successor(0), None);
    assert_eq!(elias_fano.predecessor(0), None);
}

#[test]
fn test_elias_fano_singleton() {
    let elias_fano = EliasFano::from_slice(&[42]).expect("singleton should succeed");
    assert_eq!(elias_fano.len(), 1);
    assert!(!elias_fano.is_empty());
    assert_eq!(elias_fano.universe(), 42);
    assert_eq!(elias_fano.get(0), Some(42));
    assert_eq!(elias_fano.get(1), None);
    assert_eq!(elias_fano.successor(40), Some((0, 42)));
    assert_eq!(elias_fano.successor(42), Some((0, 42)));
    assert_eq!(elias_fano.successor(43), None);
    assert_eq!(elias_fano.predecessor(41), None);
    assert_eq!(elias_fano.predecessor(42), Some((0, 42)));
    assert_eq!(elias_fano.predecessor(50), Some((0, 42)));
}

#[test]
fn test_elias_fano_roundtrip_basic() {
    let values = vec![2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47];
    let elias_fano = EliasFano::from_slice(&values).expect("prime sequence should succeed");
    assert_eq!(elias_fano.len(), values.len());
    assert_eq!(elias_fano.universe(), 47);

    for (i, &expected) in values.iter().enumerate() {
        assert_eq!(elias_fano.get(i), Some(expected), "mismatch at index {i}");
    }

    let recovered: Vec<u64> = elias_fano.iter().collect();
    assert_eq!(recovered, values);
}

#[test]
fn test_elias_fano_duplicates_and_flat() {
    let values = vec![5, 5, 5, 5, 8, 8, 12, 12, 12, 12, 12];
    let elias_fano = EliasFano::from_slice(&values).expect("flat sequence should succeed");
    assert_eq!(elias_fano.len(), values.len());

    for (i, &expected) in values.iter().enumerate() {
        assert_eq!(elias_fano.get(i), Some(expected));
    }

    assert_eq!(elias_fano.successor(6), Some((4, 8)));
    assert_eq!(elias_fano.predecessor(7), Some((3, 5)));
}

#[test]
fn test_elias_fano_large_universe_sparse() {
    let mut values = Vec::new();
    let mut current = 1_700_000_000u64;
    for i in 0..1000 {
        current += (i % 7) * 60 + 15;
        values.push(current);
    }

    let elias_fano = EliasFano::from_slice(&values).expect("large sequence should succeed");
    assert_eq!(elias_fano.len(), 1000);

    for (i, &expected) in values.iter().enumerate() {
        assert_eq!(elias_fano.get(i), Some(expected));
    }

    let bits_per_integer = elias_fano.bits_per_int();
    assert!(
        bits_per_integer < 32.0,
        "Bits per integer {bits_per_integer} should be far lower than 64"
    );

    let mid_value = values[500];
    assert_eq!(elias_fano.successor(mid_value), Some((500, mid_value)));
    assert_eq!(elias_fano.predecessor(mid_value), Some((500, mid_value)));
}

#[test]
fn test_elias_fano_dense_ratio() {
    let values: Vec<u64> = (0..2000).map(|i| i * 3 + (i % 2)).collect();
    let elias_fano = EliasFano::from_slice(&values).expect("dense sequence should succeed");
    assert_eq!(elias_fano.len(), 2000);

    for (i, &expected) in values.iter().enumerate() {
        assert_eq!(elias_fano.get(i), Some(expected));
    }

    let bits_per_integer = elias_fano.bits_per_int();
    assert!(
        bits_per_integer <= 5.0,
        "Bits per integer {bits_per_integer} should approach theoretical bound of ~3-4 bits"
    );
}

#[test]
fn test_elias_fano_non_monotonic_rejection() {
    let values = vec![1, 2, 4, 3, 5];
    assert!(EliasFano::from_slice(&values).is_err());
}

#[test]
fn test_elias_fano_serialization_roundtrip_and_tamper() {
    let values = vec![3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047];
    let original = EliasFano::from_slice(&values).expect("from_slice");
    let bytes = original.to_bytes();

    let restored = EliasFano::from_bytes(&bytes).expect("from_bytes");
    assert_eq!(restored.len(), original.len());
    assert_eq!(restored.universe(), original.universe());
    for i in 0..values.len() {
        assert_eq!(restored.get(i), original.get(i));
    }

    let mut corrupted = bytes.clone();
    corrupted[10] ^= 0x55;
    assert!(EliasFano::from_bytes(&corrupted).is_err());
}

#[test]
fn test_elias_fano_rejects_invalid_low_bit_width() {
    let original = EliasFano::from_slice(&[1, 2, 3]).expect("from_slice");
    for bad_width in [64u8, 65u8] {
        let mut bytes = original.to_bytes();
        bytes[6] = bad_width;
        let payload_end = bytes.len() - 20;
        let mut hasher = Sha1::new();
        hasher.update(&bytes[..payload_end]);
        let checksum: [u8; 20] = hasher.finalize().into();
        bytes[payload_end..].copy_from_slice(&checksum);

        assert!(
            EliasFano::from_bytes(&bytes).is_err(),
            "low_bit_width={bad_width} must be rejected"
        );
        assert!(
            EliasFanoBuilder::new(3, 100, bad_width).is_err(),
            "builder low_bit_width={bad_width} must be rejected"
        );
    }

    assert!(EliasFanoBuilder::new(1, u64::MAX, 0).is_err());
    assert!(EliasFanoBuilder::new(usize::MAX, 100, 1).is_err());

    let mut tampered_high = original.to_bytes();
    let high_word_offset = 36 + original.low_words.len() * 8;
    tampered_high[high_word_offset..high_word_offset + 8].copy_from_slice(&0u64.to_le_bytes());
    let payload_end = tampered_high.len() - 20;
    let mut hasher = Sha1::new();
    hasher.update(&tampered_high[..payload_end]);
    let checksum: [u8; 20] = hasher.finalize().into();
    tampered_high[payload_end..].copy_from_slice(&checksum);
    assert!(EliasFano::from_bytes(&tampered_high).is_err());
}

#[test]
fn test_elias_fano_serde_json_roundtrip_get_correctness() {
    let values: Vec<u64> = (0..150).map(|i| i * 17 + (i % 5)).collect();
    let original = EliasFano::from_slice(&values).expect("from_slice");
    let json = mini_json::to_string(&original).expect("serialize JSON");
    let restored = mini_json::from_str::<EliasFano>(&json).expect("deserialize JSON");
    assert_eq!(restored, original);
    for (idx, &expected) in values.iter().enumerate() {
        assert_eq!(restored.get(idx), Some(expected), "mismatch at {idx}");
    }

    let empty = EliasFano::from_slice(&[]).expect("empty");
    let empty_json = mini_json::to_string(&empty).expect("serialize empty");
    let empty_restored = mini_json::from_str::<EliasFano>(&empty_json).expect("empty deser");
    assert_eq!(empty_restored, empty);
    assert_eq!(empty_restored.get(0), None);

    let bad_width_json =
        "{\"count\":1,\"universe\":1,\"low_bit_width\":64,\"low_words\":[0],\"high_words\":[1]}";
    assert!(mini_json::from_str::<EliasFano>(bad_width_json).is_err());
}

fn ref_successor(ef: &EliasFano, target: u64) -> Option<(usize, u64)> {
    if ef.is_empty() || target > ef.universe() {
        return None;
    }
    let (mut lo, mut hi) = (0usize, ef.len());
    let mut ans = None;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let v = ef.get(mid).unwrap_or(u64::MAX);
        if v >= target {
            ans = Some((mid, v));
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    ans
}

fn ref_predecessor(ef: &EliasFano, target: u64) -> Option<(usize, u64)> {
    if ef.is_empty() {
        return None;
    }
    if target < ef.get(0).unwrap_or(u64::MAX) {
        return None;
    }
    let (mut lo, mut hi) = (0usize, ef.len());
    let mut ans = None;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let v = ef.get(mid).unwrap_or(0);
        if v <= target {
            ans = Some((mid, v));
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    ans
}

#[test]
fn test_select0_successor_predecessor_parity_across_distributions() {
    let mut sparse = Vec::with_capacity(512);
    let mut cur = 1_000_000_000u64;
    for i in 0..512u64 {
        cur += (i * 131) % 997 + 1;
        sparse.push(cur);
    }
    let huge = vec![
        0u64,
        1,
        1 << 20,
        1 << 40,
        (1u64 << 52) + 7,
        (1u64 << 52) + 7,
        u64::MAX - 10,
        u64::MAX,
    ];
    let sequences: Vec<Vec<u64>> = vec![
        vec![],
        vec![0],
        vec![42],
        vec![0, 0, 0, 0],
        vec![5, 5, 5, 5, 8, 8, 12, 12, 12, 12, 12],
        (0..300u64).map(|i| i * 3 + (i % 2)).collect(),
        (0..200u64).map(|i| (i / 40) * 100).collect(),
        sparse,
        huge,
    ];

    for seq in sequences {
        let ef = EliasFano::from_slice(&seq).expect("valid sequence");
        let restored = EliasFano::from_bytes(&ef.to_bytes()).expect("roundtrip bytes");
        assert_eq!(restored, ef);

        let mut probes = vec![0u64, 1, 2, 4, 5, 6, 7, 100, u64::MAX / 2, u64::MAX];
        for &v in seq.iter().step_by((seq.len() / 24).max(1)) {
            probes.push(v.saturating_sub(1));
            probes.push(v);
            probes.push(v.saturating_add(1));
        }
        for probe in probes {
            assert_eq!(
                restored.successor(probe),
                ref_successor(&restored, probe),
                "successor mismatch for probe={probe} on len={}",
                seq.len()
            );
            assert_eq!(
                restored.predecessor(probe),
                ref_predecessor(&restored, probe),
                "predecessor mismatch for probe={probe} on len={}",
                seq.len()
            );
        }
    }
}

#[path = "succinct_json_test.rs"]
mod mini_json;
