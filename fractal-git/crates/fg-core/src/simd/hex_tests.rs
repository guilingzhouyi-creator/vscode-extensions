use super::{
    decode_hex_into_simd, decode_hex_scalar, encode_hex_20_simd, encode_hex_32_simd,
    encode_hex_scalar, encode_hex_string_simd,
};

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

#[test]
fn simd_hex_decode_matches_scalar_and_rejects_every_non_hex_byte() {
    for len in [0usize, 1, 8, 16, 20, 32, 48, 64] {
        let bytes: Vec<u8> = (0..len).map(|i| ((i * 53 + 7) & 0xFF) as u8).collect();
        let hex_lower = encode_hex_string_simd(&bytes);
        let hex_mixed: String = hex_lower
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i % 3 == 0 {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect();
        let mut out_simd = vec![0u8; len];
        let mut out_scalar = vec![0u8; len];
        assert!(decode_hex_into_simd(hex_mixed.as_bytes(), &mut out_simd));
        assert!(decode_hex_scalar(hex_mixed.as_bytes(), &mut out_scalar));
        assert_eq!(out_simd, bytes);
        assert_eq!(out_scalar, bytes);
    }

    for byte_val in 0u8..=255 {
        let is_hex = byte_val.is_ascii_hexdigit();
        let mut probe = [b'0'; 32];
        probe[17] = byte_val;
        let mut out = [0u8; 16];
        assert_eq!(
            decode_hex_into_simd(&probe, &mut out),
            is_hex,
            "byte {byte_val:#04x} misclassified by AVX2/SSSE3 hex decoder"
        );
    }
}
