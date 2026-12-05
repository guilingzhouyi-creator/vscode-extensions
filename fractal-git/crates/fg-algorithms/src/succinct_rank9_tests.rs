use super::{PartitionedEliasFano, Rank9BitVector};
use crate::succinct::EliasFano;

#[test]
fn rank9_bitvector_matches_naive_popcount_across_superblock_boundaries() {
    let bit_len = 2048;
    let mut positions = Vec::new();
    for pos in 0..bit_len {
        if (pos * 37 + 11) % 7 < 3 || pos == 0 || pos == 511 || pos == 512 || pos == 2047 {
            positions.push(pos);
        }
    }
    let bv = Rank9BitVector::from_positions(&positions, bit_len);
    assert_eq!(bv.len(), bit_len);
    assert_eq!(bv.count_ones(), positions.len());

    let mut expected = 0usize;
    for pos in 0..=bit_len {
        assert_eq!(
            bv.rank1(pos),
            expected,
            "Rank9 mismatch at bit position {pos}"
        );
        if pos < bit_len && positions.binary_search(&pos).is_ok() {
            expected += 1;
        }
    }
    assert_eq!(bv.rank1(bit_len + 500), positions.len());
}

#[test]
fn partitioned_elias_fano_compresses_skewed_offsets_and_matches_ef() {
    // Two tight clusters separated by a multi-gigabyte jump (typical packfile / large-offset skew).
    let mut values = Vec::with_capacity(9_000);
    for i in 0..4_500u64 {
        values.push(64 + i * 23);
    }
    for i in 0..4_500u64 {
        values.push(8_000_000_000 + i * 19);
    }

    let pef = PartitionedEliasFano::from_slice(&values).expect("build pef");
    let ef = EliasFano::from_slice(&values).expect("build ef");
    assert_eq!(pef.len(), values.len());
    let ef_bytes = ef.bit_size().div_ceil(8);
    assert!(
        pef.size_bytes() < ef_bytes,
        "PEF ({}B) should compress skewed gaps tighter than global EF ({ef_bytes}B)",
        pef.size_bytes()
    );

    for idx in (0..values.len()).step_by(17) {
        assert_eq!(pef.get(idx), Some(values[idx]));
        assert_eq!(pef.lower_bound(values[idx]), Some((idx, values[idx])));
    }
    assert_eq!(pef.lower_bound(5_000_000_000), Some((4_500, 8_000_000_000)));
    assert_eq!(pef.lower_bound(u64::MAX), None);
}
