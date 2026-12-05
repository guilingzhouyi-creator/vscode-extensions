use super::{validate_utf8_no_nul_simd, Utf8NoNulError};

#[test]
fn ascii_all_lengths_0_to_128_validate_cleanly() {
    let mut buf = Vec::with_capacity(128);
    for len in 0..=128 {
        buf.clear();
        for idx in 0..len {
            let ch = b'a' + (idx % 26) as u8;
            buf.push(ch);
        }
        let validated = validate_utf8_no_nul_simd(&buf).expect("clean ascii must pass");
        assert_eq!(validated.as_bytes(), buf.as_slice());
    }
}

#[test]
fn detects_interior_nul_at_every_offset_including_after_non_ascii() {
    for len in [1usize, 7, 15, 16, 17, 31, 32, 33, 64, 97] {
        for nul_pos in [0usize, len / 2, len - 1] {
            let mut bytes = vec![b'x'; len];
            bytes[nul_pos] = 0;
            assert_eq!(
                validate_utf8_no_nul_simd(&bytes),
                Err(Utf8NoNulError::InteriorNul { index: nul_pos }),
                "len={len}, nul_pos={nul_pos}"
            );
        }
    }

    let utf8_with_nul = "src/目录/文件\0后缀.rs".as_bytes();
    let nul_offset = utf8_with_nul.iter().position(|&b| b == 0).unwrap_or(0);
    assert_eq!(
        validate_utf8_no_nul_simd(utf8_with_nul),
        Err(Utf8NoNulError::InteriorNul { index: nul_offset })
    );
}

#[test]
fn validates_multibyte_utf8_and_rejects_invalid_sequences() {
    let valid = "crates/核心模块/🦀_engine/src/main.rs".repeat(3);
    assert_eq!(
        validate_utf8_no_nul_simd(valid.as_bytes()),
        Ok(valid.as_str())
    );

    let mut invalid = "crates/normal/path/".as_bytes().to_vec();
    let bad_offset = invalid.len();
    invalid.extend_from_slice(&[0xFF, 0xFE, b'a']);
    assert_eq!(
        validate_utf8_no_nul_simd(&invalid),
        Err(Utf8NoNulError::InvalidUtf8 {
            valid_up_to: bad_offset
        })
    );
}
