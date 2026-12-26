use super::{
    pack_monotonic_u32_into, pack_u32_slice_into, unpack_monotonic_u32_from, unpack_u32_slice_from,
};

#[test]
fn bp128_roundtrips_all_bit_widths_and_lengths() {
    for bits in 0..=32u32 {
        let mask = if bits == 32 {
            u32::MAX
        } else {
            (1u32 << bits).wrapping_sub(1)
        };
        let values: Vec<u32> = (0..301u32)
            .map(|i| (i.wrapping_mul(0x9E37_79B9) ^ (i >> 3)) & mask)
            .collect();
        let mut packed = Vec::new();
        pack_u32_slice_into(&values, &mut packed);
        let mut unpacked = Vec::new();
        let consumed = unpack_u32_slice_from(&packed, &mut unpacked).expect("unpack");
        assert_eq!(consumed, packed.len());
        assert_eq!(unpacked, values, "mismatch for bits={bits}");
    }
}

#[test]
fn bp128_monotonic_compresses_linear_ids_tightly() {
    let mono: Vec<u32> = (0..5000u32).collect();
    let mut packed = Vec::new();
    pack_monotonic_u32_into(&mono, &mut packed);
    assert!(
        packed.len() < mono.len(),
        "expected strong compression: {}",
        packed.len()
    );

    let mut unpacked = Vec::new();
    let consumed = unpack_monotonic_u32_from(&packed, &mut unpacked).expect("unpack mono");
    assert_eq!(consumed, packed.len());
    assert_eq!(unpacked, mono);
}
