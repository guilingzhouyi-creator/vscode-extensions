use super::{encode_hex_20_simd, encode_hex_32_simd, encode_hex_scalar, encode_hex_string_simd};

#[test]
fn simd_hex_matches_scalar_across_lengths_and_digests() {
    for len in 0..=80usize {
        let input: Vec<u8> = (0..len).map(|idx| ((idx * 37 + 13) & 0xFF) as u8).collect();
        let mut expected = vec![0u8; len * 2];
        encode_hex_scalar(&input, &mut expected);
        let simd_str = encode_hex_string_simd(&input);
        assert_eq!(
            simd_str.as_bytes(),
            expected.as_slice(),
            "mismatch at len={len}"
        );
    }

    let mut sha1_raw = [0u8; 20];
    for (idx, slot) in sha1_raw.iter_mut().enumerate() {
        *slot = ((idx * 17 + 0xA5) & 0xFF) as u8;
    }
    let mut sha1_buf = [0u8; 40];
    let sha1_hex = encode_hex_20_simd(&sha1_raw, &mut sha1_buf);
    assert_eq!(sha1_hex, encode_hex_string_simd(&sha1_raw));

    let mut digest32_raw = [0u8; 32];
    for (idx, slot) in digest32_raw.iter_mut().enumerate() {
        *slot = ((idx * 29 + 0x5A) & 0xFF) as u8;
    }
    let mut digest32_buf = [0u8; 64];
    let digest32_hex = encode_hex_32_simd(&digest32_raw, &mut digest32_buf);
    assert_eq!(digest32_hex, encode_hex_string_simd(&digest32_raw));
}
