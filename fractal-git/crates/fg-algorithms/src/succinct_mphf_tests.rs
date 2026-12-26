use super::PtrHashMphf;

#[test]
fn ptrhash_mphf_maps_50k_keys_bijectively_and_roundtrips() {
    let count = 50_000usize;
    let keys: Vec<u64> = (0..count as u64)
        .map(|i| {
            let mut x = i.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x ^= x >> 30;
            x.wrapping_mul(0xBF58_476D_1CE4_E5B9)
        })
        .collect();

    let mphf = PtrHashMphf::build(&keys).expect("MPHF build succeeds");
    assert_eq!(mphf.len(), count);

    let mut seen = vec![false; count];
    let mut out = vec![0usize; count];
    mphf.lookup_batch(&keys, &mut out);
    for &slot in &out {
        assert!(slot < count, "slot out of bounds: {slot}");
        assert!(!seen[slot], "duplicate slot collision at {slot}");
        seen[slot] = true;
    }

    let encoded = mphf.to_bytes();
    let decoded = PtrHashMphf::from_bytes(&encoded).expect("decode TXMP");
    assert_eq!(decoded, mphf);
}
